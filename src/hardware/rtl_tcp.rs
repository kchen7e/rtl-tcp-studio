use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

const RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const RTL_TCP_HEADER_BYTES: usize = 12;
const RTL_TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RTL_TCP_STARTUP_TIMEOUT: Duration = Duration::from_secs(5);
const RTL_TCP_STARTUP_POLL_INTERVAL: Duration = Duration::from_millis(100);
const RTL_TCP_STARTUP_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const RTL_TCP_START_ATTEMPTS: usize = 2;
const RTL_TCP_RETRY_DELAY: Duration = Duration::from_millis(400);

/// Owns the `rtl_tcp` child process for the whole application.
pub struct RtlTcpProcess {
    child: Child,
}

impl RtlTcpProcess {
    pub fn start() -> io::Result<Self> {
        let address: SocketAddr = RTL_TCP_ADDRESS
            .parse()
            .map_err(|error| io::Error::other(format!("invalid rtl_tcp address: {error}")))?;

        let mut last_error = None;
        for attempt in 0..RTL_TCP_START_ATTEMPTS {
            let mut child = Command::new("rtl_tcp")
                .args(["-a", "127.0.0.1", "-p", "1234"])
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()?;

            match wait_until_listening(&mut child, address, RTL_TCP_STARTUP_TIMEOUT) {
                Ok(()) => return Ok(Self { child }),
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
}

impl Drop for RtlTcpProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn wait_until_listening(
    child: &mut Child,
    address: SocketAddr,
    timeout: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + timeout;

    loop {
        if let Some(status) = child.try_wait()? {
            return Err(io::Error::other(format!(
                "rtl_tcp exited during startup ({status})"
            )));
        }

        match TcpStream::connect_timeout(&address, RTL_TCP_STARTUP_CONNECT_TIMEOUT) {
            Ok(stream) => {
                drop(stream);
                return Ok(());
            }
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        error.kind(),
                        format!(
                            "rtl_tcp did not listen on {address} within {} seconds: {error}",
                            timeout.as_secs()
                        ),
                    ));
                }
                thread::sleep(RTL_TCP_STARTUP_POLL_INTERVAL);
            }
        }
    }
}

/// Keeps one `rtl_tcp` process alive across Flight, Maritime and Radio workers.
/// Workers only connect to it; switching profiles must not kill and respawn it.
#[derive(Clone, Default)]
pub struct RtlTcpSupervisor {
    process: Arc<Mutex<Option<RtlTcpProcess>>>,
}

impl RtlTcpSupervisor {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_process(&self) -> MutexGuard<'_, Option<RtlTcpProcess>> {
        self.process
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn ensure_started(&self) -> Result<(), String> {
        let mut process = self.lock_process();

        if let Some(existing) = process.as_mut() {
            match existing.child.try_wait() {
                Ok(None) => return Ok(()),
                Ok(Some(status)) => {
                    eprintln!("rtl_tcp exited ({status}); restarting the hardware bridge");
                }
                Err(error) => {
                    eprintln!("could not check rtl_tcp ({error}); restarting the hardware bridge");
                }
            }
            *process = None;
        }

        let started =
            RtlTcpProcess::start().map_err(|error| format!("could not start rtl_tcp: {error}"))?;
        *process = Some(started);
        Ok(())
    }

    pub fn stop(&self) {
        let _ = self.lock_process().take();
    }
}

/// Opens the rtl_tcp stream and consumes its 12-byte device header.
pub fn connect() -> Result<TcpStream, String> {
    let address: SocketAddr = RTL_TCP_ADDRESS
        .parse()
        .map_err(|error| format!("invalid rtl_tcp address: {error}"))?;
    let mut stream = TcpStream::connect_timeout(&address, RTL_TCP_CONNECT_TIMEOUT)
        .map_err(|error| format!("could not connect to rtl_tcp: {error}"))?;

    let mut header = [0_u8; RTL_TCP_HEADER_BYTES];
    stream
        .set_read_timeout(Some(RTL_TCP_CONNECT_TIMEOUT))
        .map_err(|error| format!("could not configure the rtl_tcp stream: {error}"))?;
    stream
        .read_exact(&mut header)
        .map_err(|error| format!("could not read the rtl_tcp header: {error}"))?;
    stream
        .set_read_timeout(None)
        .map_err(|error| format!("could not configure the rtl_tcp stream: {error}"))?;
    Ok(stream)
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
    fn waits_for_a_listening_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut child = Command::new("sleep").arg("2").spawn().unwrap();

        let result = wait_until_listening(&mut child, address, Duration::from_millis(500));

        let _ = child.kill();
        let _ = child.wait();
        assert!(result.is_ok());
    }

    #[test]
    fn reports_a_child_that_exits_before_listening() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let mut child = Command::new("false").spawn().unwrap();

        let error = wait_until_listening(&mut child, address, Duration::from_millis(500))
            .expect_err("an exited child must fail startup");

        let _ = child.wait();
        assert!(error.to_string().contains("exited during startup"));
    }
}
