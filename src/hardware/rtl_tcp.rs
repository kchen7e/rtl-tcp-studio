use std::{
    io::{self, BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    process::{Child, ChildStderr, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

const DEFAULT_RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const RTL_TCP_ADDRESS_ENV: &str = "RADAR_RTL_TCP_ADDR";
const RTL_TCP_HEADER_BYTES: usize = 12;
const RTL_TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RTL_TCP_CONNECT_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(250);
const RTL_TCP_CONNECT_POLL_INTERVAL: Duration = Duration::from_millis(100);
const RTL_TCP_START_ATTEMPTS: usize = 2;
const RTL_TCP_RETRY_DELAY: Duration = Duration::from_millis(400);

fn default_rtl_tcp_address() -> SocketAddr {
    DEFAULT_RTL_TCP_ADDRESS
        .parse()
        .expect("default rtl_tcp address must be valid")
}

fn relay_stderr(stderr: ChildStderr) {
    for line in BufReader::new(stderr).lines() {
        let Ok(line) = line else {
            break;
        };
        // rtl_tcp reuses its signal handler for normal client disconnects, so
        // this line is emitted every time a worker switches profile.
        if line.trim() == "Signal caught, exiting!" {
            continue;
        }
        eprintln!("rtl_tcp: {line}");
    }
}

fn spawn_rtl_tcp(address: SocketAddr) -> io::Result<Child> {
    let host = address.ip().to_string();
    let port = address.port().to_string();
    let mut child = Command::new("rtl_tcp")
        .args(["-a", &host, "-p", &port])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(stderr) = child.stderr.take() {
        thread::Builder::new()
            .name("rtl_tcp-stderr".to_owned())
            .spawn(move || relay_stderr(stderr))
            .ok();
    }

    Ok(child)
}

/// Persistently owns an `rtl_tcp` process for the whole application.
struct RtlTcpProcess {
    child: Child,
    pending_stream: Option<TcpStream>,
}

impl RtlTcpProcess {
    fn start(address: SocketAddr) -> io::Result<Self> {
        let mut last_error = None;

        for attempt in 0..RTL_TCP_START_ATTEMPTS {
            let mut child = spawn_rtl_tcp(address)?;
            match connect_while_running(&mut child, address, RTL_TCP_CONNECT_TIMEOUT) {
                Ok(stream) => {
                    return Ok(Self {
                        child,
                        pending_stream: Some(stream),
                    });
                }
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    last_error = Some(error);
                    if attempt + 1 < RTL_TCP_START_ATTEMPTS {
                        thread::sleep(RTL_TCP_RETRY_DELAY);
                    }
                }
            }
        }

        Err(last_error.unwrap_or_else(|| io::Error::other("could not start rtl_tcp")))
    }

    fn take_stream(&mut self) -> Option<TcpStream> {
        self.pending_stream.take()
    }
}

impl Drop for RtlTcpProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn connect_once(address: SocketAddr) -> io::Result<TcpStream> {
    let mut stream = TcpStream::connect_timeout(&address, RTL_TCP_CONNECT_ATTEMPT_TIMEOUT)?;
    let mut header = [0_u8; RTL_TCP_HEADER_BYTES];

    stream.set_read_timeout(Some(RTL_TCP_CONNECT_TIMEOUT))?;
    stream.read_exact(&mut header)?;
    stream.set_read_timeout(None)?;
    Ok(stream)
}

fn connect_with_retry(address: SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    let deadline = Instant::now() + timeout;

    loop {
        match connect_once(address) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "could not open the rtl_tcp stream within {} seconds: {error}",
                            timeout.as_secs()
                        ),
                    ));
                }
                thread::sleep(RTL_TCP_CONNECT_POLL_INTERVAL);
            }
        }
    }
}

fn connect_while_running(
    child: &mut Child,
    address: SocketAddr,
    timeout: Duration,
) -> io::Result<TcpStream> {
    let deadline = Instant::now() + timeout;

    loop {
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!(
                "rtl_tcp exited during startup ({status})"
            )));
        }

        match connect_once(address) {
            Ok(stream) => return Ok(stream),
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "rtl_tcp did not accept a connection on {address} within {} seconds: {error}",
                            timeout.as_secs()
                        ),
                    ));
                }
                thread::sleep(RTL_TCP_CONNECT_POLL_INTERVAL);
            }
        }
    }
}

/// Keeps one `rtl_tcp` process alive across Flight, Maritime and Radio workers.
/// Each active worker connects to it and sends tuning commands over TCP.
#[derive(Clone)]
pub struct RtlTcpSupervisor {
    process: Arc<Mutex<Option<RtlTcpProcess>>>,
    address: SocketAddr,
}

impl RtlTcpSupervisor {
    pub fn new() -> Self {
        let address = std::env::var(RTL_TCP_ADDRESS_ENV)
            .ok()
            .and_then(
                |value| match value.parse::<SocketAddr>() {
                    Ok(address) => Some(address),
                    Err(error) => {
                        eprintln!(
                            "invalid {RTL_TCP_ADDRESS_ENV} ({value}): {error}; using {DEFAULT_RTL_TCP_ADDRESS}"
                        );
                        None
                    }
                },
            )
            .unwrap_or_else(default_rtl_tcp_address);

        Self {
            process: Arc::new(Mutex::new(None)),
            address,
        }
    }

    fn lock_process(&self) -> MutexGuard<'_, Option<RtlTcpProcess>> {
        self.process
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Returns a connected worker stream, starting or restarting `rtl_tcp` if
    /// necessary. The readiness handshake is the worker's actual connection;
    /// no throwaway client session is opened.
    pub fn connect(&self) -> Result<TcpStream, String> {
        let mut process = self.lock_process();

        if let Some(existing) = process.as_mut() {
            match existing.child.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    eprintln!("rtl_tcp exited ({status}); restarting the hardware bridge");
                    *process = None;
                }
                Err(error) => {
                    eprintln!("could not check rtl_tcp ({error}); restarting the hardware bridge");
                    *process = None;
                }
            }
        }

        if process.is_none() {
            let started = RtlTcpProcess::start(self.address)
                .map_err(|error| format!("could not start rtl_tcp: {error}"))?;
            *process = Some(started);
        }

        if let Some(stream) = process.as_mut().and_then(RtlTcpProcess::take_stream) {
            return Ok(stream);
        }

        drop(process);
        connect_with_retry(self.address, RTL_TCP_CONNECT_TIMEOUT)
            .map_err(|error| format!("could not connect to rtl_tcp: {error}"))
    }

    pub fn stop(&self) {
        let _ = self.lock_process().take();
    }
}

pub fn send_command(stream: &mut TcpStream, command: u8, value: u32) -> io::Result<()> {
    let mut packet = [0_u8; 5];
    packet[0] = command;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet)
}

pub fn set_sample_rate(stream: &mut TcpStream, sample_rate_hz: u32) -> Result<(), String> {
    send_command(stream, 0x02, sample_rate_hz)
        .map_err(|error| format!("could not set the sample rate: {error}"))
}

pub fn set_frequency(stream: &mut TcpStream, frequency_hz: u32) -> Result<(), String> {
    send_command(stream, 0x01, frequency_hz)
        .map_err(|error| format!("could not set the frequency: {error}"))
}

pub fn set_tuner_gain(stream: &mut TcpStream, gain_tenths_db: Option<u16>) -> Result<(), String> {
    if let Some(gain) = gain_tenths_db {
        send_command(stream, 0x03, 1)
            .map_err(|error| format!("could not select manual gain: {error}"))?;
        send_command(stream, 0x04, u32::from(gain))
            .map_err(|error| format!("could not set the tuner gain: {error}"))?;
    } else {
        send_command(stream, 0x03, 0)
            .map_err(|error| format!("could not select automatic gain: {error}"))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn connects_and_consumes_the_device_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(&[0_u8; RTL_TCP_HEADER_BYTES]).unwrap();
            thread::sleep(Duration::from_millis(100));
        });
        let mut child = Command::new("sleep").arg("2").spawn().unwrap();

        let stream = connect_while_running(&mut child, address, Duration::from_millis(500));

        let _ = child.kill();
        let _ = child.wait();
        server.join().unwrap();
        assert!(stream.is_ok());
    }

    #[test]
    fn reports_a_child_that_exits_before_listening() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let mut child = Command::new("false").spawn().unwrap();

        let error = connect_while_running(&mut child, address, Duration::from_millis(500))
            .expect_err("an exited child must fail startup");

        let _ = child.wait();
        assert!(error.to_string().contains("exited during startup"));
    }
}
