use std::{
    collections::VecDeque,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, ChildStderr, Command, Stdio},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use tracing::{debug, warn};

const DEFAULT_RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const RTL_TCP_ADDRESS_ENV: &str = "RADAR_RTL_TCP_ADDR";
const RTL_TCP_BINARY_ENV: &str = "RADAR_RTL_TCP_BIN";
const RTL_TCP_HEADER_BYTES: usize = 12;
const RTL_TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RTL_TCP_CONNECT_ATTEMPT_TIMEOUT: Duration = Duration::from_millis(250);
const RTL_TCP_CONNECT_POLL_INTERVAL: Duration = Duration::from_millis(100);
const RTL_TCP_START_ATTEMPTS: usize = 2;
const RTL_TCP_RETRY_DELAY: Duration = Duration::from_millis(400);
const STDERR_HISTORY_LINES: usize = 6;

const SAMPLE_CHUNK_BYTES: usize = 131_072;
const SAMPLE_QUEUE_CHUNKS: usize = 8;
const RETUNE_DISCARD_CHUNKS: usize = 8;
const SAMPLE_READ_POLL_INTERVAL: Duration = Duration::from_millis(100);

fn default_rtl_tcp_address() -> SocketAddr {
    DEFAULT_RTL_TCP_ADDRESS
        .parse()
        .expect("default rtl_tcp address must be valid")
}

type StderrCapture = Arc<Mutex<VecDeque<String>>>;

fn push_stderr_line(capture: &StderrCapture, line: &str) {
    let mut lines = capture
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if lines.len() == STDERR_HISTORY_LINES {
        lines.pop_front();
    }
    lines.push_back(line.to_owned());
}

fn stderr_summary(capture: &StderrCapture) -> Option<String> {
    let lines = capture
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if lines.is_empty() {
        None
    } else {
        Some(lines.iter().cloned().collect::<Vec<_>>().join(" | "))
    }
}

fn startup_error_with_diagnostics(error: io::Error, capture: &StderrCapture) -> io::Error {
    match stderr_summary(capture) {
        Some(summary) => io::Error::new(error.kind(), format!("{error}: {summary}")),
        None => error,
    }
}

fn relay_stderr(stderr: ChildStderr, capture: StderrCapture) {
    for line in BufReader::new(stderr).lines() {
        let Ok(line) = line else {
            break;
        };
        // rtl_tcp reuses its signal handler for normal client disconnects.
        if line.trim() == "Signal caught, exiting!" {
            continue;
        }
        push_stderr_line(&capture, &line);
        let lower = line.to_ascii_lowercase();
        if lower.contains("failed")
            || lower.contains("error")
            || lower.contains("no supported devices")
            || lower.contains("no such")
        {
            warn!(target: "rtl_adsb::rtl_tcp", line = %line, "rtl_tcp diagnostic");
        } else {
            debug!(target: "rtl_adsb::rtl_tcp", line = %line, "rtl_tcp diagnostic");
        }
    }
}

fn rtl_tcp_launch_candidates() -> Vec<PathBuf> {
    if let Some(binary) = std::env::var_os(RTL_TCP_BINARY_ENV) {
        return vec![PathBuf::from(binary)];
    }

    let mut candidates = vec![PathBuf::from("rtl_tcp")];
    let known_paths: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/opt/homebrew/bin/rtl_tcp",
            "/usr/local/bin/rtl_tcp",
            "/opt/local/bin/rtl_tcp",
        ]
    } else if cfg!(target_os = "linux") {
        &["/usr/bin/rtl_tcp", "/usr/local/bin/rtl_tcp"]
    } else {
        &[]
    };
    for path in known_paths {
        let path = PathBuf::from(path);
        if !candidates.contains(&path) {
            candidates.push(path);
        }
    }
    candidates
}

fn spawn_rtl_tcp_at(binary: &Path, address: SocketAddr) -> io::Result<RtlTcpProcess> {
    debug!(
        target: "rtl_adsb::rtl_tcp",
        binary = %binary.display(),
        %address,
        "spawning rtl_tcp"
    );
    let host = address.ip().to_string();
    let port = address.port().to_string();
    let mut child = Command::new(binary)
        .args(["-a", &host, "-p", &port])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let diagnostics = Arc::new(Mutex::new(VecDeque::new()));
    let thread_diagnostics = Arc::clone(&diagnostics);
    let stderr_thread = match child.stderr.take() {
        Some(stderr) => match thread::Builder::new()
            .name("rtl_tcp-stderr".to_owned())
            .spawn(move || relay_stderr(stderr, thread_diagnostics))
        {
            Ok(thread) => Some(thread),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::Error::other(format!(
                    "could not start the rtl_tcp stderr reader: {error}"
                )));
            }
        },
        None => None,
    };
    debug!(
        target: "rtl_adsb::rtl_tcp",
        binary = %binary.display(),
        pid = child.id(),
        %address,
        "rtl_tcp process started"
    );

    Ok(RtlTcpProcess {
        child,
        diagnostics,
        stderr_thread,
    })
}

fn spawn_rtl_tcp(address: SocketAddr) -> io::Result<RtlTcpProcess> {
    let explicit_binary = std::env::var_os(RTL_TCP_BINARY_ENV);
    let candidates = rtl_tcp_launch_candidates();
    let mut failures = Vec::new();

    for candidate in &candidates {
        match spawn_rtl_tcp_at(candidate, address) {
            Ok(process) => return Ok(process),
            Err(error) => {
                debug!(
                    target: "rtl_adsb::rtl_tcp",
                    binary = %candidate.display(),
                    error = %error,
                    "rtl_tcp launch failed"
                );
                failures.push((candidate.clone(), error));
            }
        }
    }

    let all_not_found = failures
        .iter()
        .all(|(_, error)| error.kind() == io::ErrorKind::NotFound);
    if explicit_binary.is_some() {
        let (candidate, error) = &failures[0];
        return Err(io::Error::new(
            error.kind(),
            format!("{}: {error}", candidate.display()),
        ));
    }
    if all_not_found {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "rtl_tcp was not found in PATH or common install locations; install rtl-sdr or set RADAR_RTL_TCP_BIN",
        ));
    }

    let details = failures
        .iter()
        .map(|(candidate, error)| format!("{}: {error}", candidate.display()))
        .collect::<Vec<_>>()
        .join("; ");
    Err(io::Error::other(format!(
        "could not launch rtl_tcp ({details})"
    )))
}

/// Owns the one `rtl_tcp` process for the lifetime of the backend.
struct RtlTcpProcess {
    child: Child,
    diagnostics: StderrCapture,
    stderr_thread: Option<JoinHandle<()>>,
}

impl RtlTcpProcess {
    fn start(address: SocketAddr) -> io::Result<(Self, TcpStream)> {
        let mut last_error = None;

        for attempt in 0..RTL_TCP_START_ATTEMPTS {
            let mut process = spawn_rtl_tcp(address)?;
            match connect_while_running(&mut process.child, address, RTL_TCP_CONNECT_TIMEOUT) {
                Ok(stream) => return Ok((process, stream)),
                Err(error) => {
                    let error = process.stop_and_collect_error(error);
                    debug!(
                        target: "rtl_adsb::rtl_tcp",
                        attempt = attempt + 1,
                        error = %error,
                        "rtl_tcp startup attempt failed"
                    );
                    last_error = Some(error);
                    if attempt + 1 < RTL_TCP_START_ATTEMPTS {
                        thread::sleep(RTL_TCP_RETRY_DELAY);
                    }
                }
            }
        }

        Err(last_error.unwrap_or_else(|| io::Error::other("could not start rtl_tcp")))
    }

    fn stop_and_collect_error(&mut self, error: io::Error) -> io::Error {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(thread) = self.stderr_thread.take() {
            let _ = thread.join();
        }

        startup_error_with_diagnostics(error, &self.diagnostics)
    }
}

impl Drop for RtlTcpProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(thread) = self.stderr_thread.take() {
            let _ = thread.join();
        }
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

/// A receiver of raw IQ chunks for one active worker. The underlying TCP
/// connection belongs to `RtlTcpSession` and survives worker replacement.
pub struct SampleStream {
    receiver: Receiver<Vec<u8>>,
}

impl SampleStream {
    pub fn into_reader(self, stop: Arc<AtomicBool>) -> SampleReader {
        SampleReader {
            receiver: self.receiver,
            stop,
            buffered: Vec::new(),
            offset: 0,
        }
    }
}

pub struct SampleReader {
    receiver: Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    buffered: Vec<u8>,
    offset: usize,
}

impl Read for SampleReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }

        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "sample reader stopped",
                ));
            }

            if self.offset < self.buffered.len() {
                let count = out
                    .len()
                    .min(self.buffered.len().saturating_sub(self.offset));
                out[..count].copy_from_slice(&self.buffered[self.offset..self.offset + count]);
                self.offset += count;
                if self.offset == self.buffered.len() {
                    self.buffered.clear();
                    self.offset = 0;
                }
                return Ok(count);
            }

            match self.receiver.recv_timeout(SAMPLE_READ_POLL_INTERVAL) {
                Ok(chunk) => {
                    self.buffered = chunk;
                    self.offset = 0;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(0),
            }
        }
    }
}

struct RunningSession {
    process: RtlTcpProcess,
    writer: Arc<Mutex<TcpStream>>,
    shutdown_stream: TcpStream,
    reader_thread: Option<JoinHandle<()>>,
    subscription: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    discard_remaining: Arc<AtomicUsize>,
    reader_alive: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
}

impl RunningSession {
    fn shutdown(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
        let _ = self.shutdown_stream.shutdown(Shutdown::Both);
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for RunningSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn sample_reader_loop(
    mut stream: TcpStream,
    subscription: Arc<Mutex<Option<SyncSender<Vec<u8>>>>>,
    discard_remaining: Arc<AtomicUsize>,
    reader_alive: Arc<AtomicBool>,
    closing: Arc<AtomicBool>,
) {
    loop {
        let mut chunk = vec![0_u8; SAMPLE_CHUNK_BYTES];
        if let Err(error) = stream.read_exact(&mut chunk) {
            reader_alive.store(false, Ordering::Release);
            let mut subscription = subscription
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            *subscription = None;
            if !closing.load(Ordering::Relaxed) {
                warn!(
                    target: "rtl_adsb::rtl_tcp",
                    error = %error,
                    "rtl_tcp sample stream stopped"
                );
            }
            return;
        }

        let remaining = discard_remaining.load(Ordering::Acquire);
        if remaining > 0 {
            let _ = discard_remaining.compare_exchange(
                remaining,
                remaining - 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            continue;
        }

        let sender = {
            let subscription = subscription
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            subscription.clone()
        };
        if let Some(sender) = sender {
            let _ = sender.try_send(chunk);
        }
    }
}

fn write_command(stream: &mut TcpStream, command: u8, value: u32) -> io::Result<()> {
    let mut packet = [0_u8; 5];
    packet[0] = command;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet)
}

fn write_sample_rate(stream: &mut TcpStream, sample_rate_hz: u32) -> Result<(), String> {
    write_command(stream, 0x02, sample_rate_hz)
        .map_err(|error| format!("could not set the sample rate: {error}"))
}

fn write_frequency(stream: &mut TcpStream, frequency_hz: u32) -> Result<(), String> {
    write_command(stream, 0x01, frequency_hz)
        .map_err(|error| format!("could not set the frequency: {error}"))
}

fn write_tuner_gain(stream: &mut TcpStream, gain_tenths_db: Option<u16>) -> Result<(), String> {
    if let Some(gain) = gain_tenths_db {
        write_command(stream, 0x03, 1)
            .map_err(|error| format!("could not select manual gain: {error}"))?;
        write_command(stream, 0x04, u32::from(gain))
            .map_err(|error| format!("could not set the tuner gain: {error}"))?;
    } else {
        write_command(stream, 0x03, 0)
            .map_err(|error| format!("could not select automatic gain: {error}"))?;
    }
    Ok(())
}

/// One application-owned TCP connection to `rtl_tcp`, created once when SDR
/// hardware is first needed. Profile switches only retune this session and
/// hand a new sample subscription to the active worker.
#[derive(Clone)]
pub struct RtlTcpSession {
    state: Arc<Mutex<Option<RunningSession>>>,
    address: SocketAddr,
}

impl RtlTcpSession {
    pub fn new() -> Self {
        let address = std::env::var(RTL_TCP_ADDRESS_ENV)
            .ok()
            .and_then(|value| match value.parse::<SocketAddr>() {
                Ok(address) => Some(address),
                Err(error) => {
                    warn!(
                        target: "rtl_adsb::rtl_tcp",
                        value = %value,
                        error = %error,
                        default = DEFAULT_RTL_TCP_ADDRESS,
                        "invalid rtl_tcp address override; using the default"
                    );
                    None
                }
            })
            .unwrap_or_else(default_rtl_tcp_address);

        Self {
            state: Arc::new(Mutex::new(None)),
            address,
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, Option<RunningSession>> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn running_session_healthy(running: &mut RunningSession) -> bool {
        let child_running = matches!(running.process.child.try_wait(), Ok(None));
        let reader_running = running.reader_alive.load(Ordering::Acquire);
        child_running && reader_running
    }

    pub fn is_healthy(&self) -> bool {
        let mut state = self.lock_state();
        state.as_mut().is_some_and(Self::running_session_healthy)
    }

    pub fn ensure_started(&self) -> Result<(), String> {
        let mut state = self.lock_state();

        let healthy = state.as_mut().is_some_and(Self::running_session_healthy);
        if healthy {
            return Ok(());
        }

        if let Some(mut ended) = state.take() {
            warn!(
                target: "rtl_adsb::rtl_tcp",
                "rtl_tcp session ended; restarting the hardware bridge"
            );
            ended.shutdown();
        }

        debug!(target: "rtl_adsb::rtl_tcp", address = %self.address, "starting rtl_tcp session");
        let (process, stream) = RtlTcpProcess::start(self.address)
            .map_err(|error| format!("could not start rtl_tcp: {error}"))?;

        let reader_stream = stream
            .try_clone()
            .map_err(|error| format!("could not clone the rtl_tcp stream: {error}"))?;
        let shutdown_stream = stream
            .try_clone()
            .map_err(|error| format!("could not clone the rtl_tcp stream: {error}"))?;
        let writer = Arc::new(Mutex::new(stream));
        let subscription = Arc::new(Mutex::new(None));
        let discard_remaining = Arc::new(AtomicUsize::new(0));
        let reader_alive = Arc::new(AtomicBool::new(true));
        let closing = Arc::new(AtomicBool::new(false));

        let thread_subscription = Arc::clone(&subscription);
        let thread_discard = Arc::clone(&discard_remaining);
        let thread_alive = Arc::clone(&reader_alive);
        let thread_closing = Arc::clone(&closing);
        let reader_thread = thread::Builder::new()
            .name("rtl_tcp-reader".to_owned())
            .spawn(move || {
                sample_reader_loop(
                    reader_stream,
                    thread_subscription,
                    thread_discard,
                    thread_alive,
                    thread_closing,
                )
            })
            .map_err(|error| format!("could not start the rtl_tcp reader: {error}"))?;

        *state = Some(RunningSession {
            process,
            writer,
            shutdown_stream,
            reader_thread: Some(reader_thread),
            subscription,
            discard_remaining,
            reader_alive,
            closing,
        });
        debug!(target: "rtl_adsb::rtl_tcp", address = %self.address, "rtl_tcp session ready");
        Ok(())
    }

    fn writer_handle(&self) -> Result<Arc<Mutex<TcpStream>>, String> {
        let state = self.lock_state();
        let Some(running) = state.as_ref() else {
            return Err("rtl_tcp is not connected".to_owned());
        };
        if !running.reader_alive.load(Ordering::Acquire) {
            return Err("rtl_tcp sample stream is not running".to_owned());
        }
        Ok(Arc::clone(&running.writer))
    }

    fn with_writer<T>(
        &self,
        operation: impl FnOnce(&mut TcpStream) -> Result<T, String>,
    ) -> Result<T, String> {
        let writer = self.writer_handle()?;
        let mut stream = writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        operation(&mut stream)
    }

    /// Applies new tuning and skips the samples already in flight while the
    /// hardware and socket pipeline settle.
    pub fn configure(
        &self,
        sample_rate_hz: u32,
        gain_tenths_db: Option<u16>,
        frequency_hz: u32,
    ) -> Result<(), String> {
        debug!(
            target: "rtl_adsb::rtl_tcp",
            sample_rate_hz,
            gain_tenths_db = ?gain_tenths_db,
            frequency_hz,
            "sending tune commands to rtl_tcp"
        );
        self.with_writer(|stream| {
            write_sample_rate(stream, sample_rate_hz)?;
            write_tuner_gain(stream, gain_tenths_db)?;
            write_frequency(stream, frequency_hz)?;
            Ok(())
        })?;
        self.discard_samples(RETUNE_DISCARD_CHUNKS);
        Ok(())
    }

    pub fn set_frequency(&self, frequency_hz: u32) -> Result<(), String> {
        debug!(target: "rtl_adsb::rtl_tcp", frequency_hz, "sending frequency command");
        self.with_writer(|stream| write_frequency(stream, frequency_hz))
    }

    pub fn set_tuner_gain(&self, gain_tenths_db: Option<u16>) -> Result<(), String> {
        debug!(
            target: "rtl_adsb::rtl_tcp",
            gain_tenths_db = ?gain_tenths_db,
            "sending gain command"
        );
        self.with_writer(|stream| write_tuner_gain(stream, gain_tenths_db))
    }

    fn discard_samples(&self, count: usize) {
        let state = self.lock_state();
        if let Some(running) = state.as_ref() {
            running.discard_remaining.store(count, Ordering::Release);
        }
    }

    pub fn subscribe(&self) -> Result<SampleStream, String> {
        let (sender, receiver) = mpsc::sync_channel(SAMPLE_QUEUE_CHUNKS);
        let state = self.lock_state();
        let Some(running) = state.as_ref() else {
            return Err("rtl_tcp is not connected".to_owned());
        };
        if !running.reader_alive.load(Ordering::Acquire) {
            return Err("rtl_tcp sample stream is not running".to_owned());
        }
        *running
            .subscription
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(sender);
        debug!(target: "rtl_adsb::rtl_tcp", "sample subscription attached");
        Ok(SampleStream { receiver })
    }

    pub fn unsubscribe(&self) {
        let state = self.lock_state();
        if let Some(running) = state.as_ref() {
            let _ = running
                .subscription
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            debug!(target: "rtl_adsb::rtl_tcp", "sample subscription detached");
        }
    }

    pub fn stop(&self) {
        debug!(target: "rtl_adsb::rtl_tcp", "stopping rtl_tcp session");
        let running = self.lock_state().take();
        drop(running);
    }
}

impl Default for RtlTcpSession {
    fn default() -> Self {
        Self::new()
    }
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

    #[test]
    fn startup_errors_include_recent_stderr_lines() {
        let capture: StderrCapture = Arc::new(Mutex::new(VecDeque::new()));
        for index in 0..STDERR_HISTORY_LINES + 2 {
            push_stderr_line(&capture, &format!("diagnostic {index}"));
        }

        let error = startup_error_with_diagnostics(
            io::Error::other("rtl_tcp exited during startup"),
            &capture,
        );
        let message = error.to_string();

        assert!(message.contains("rtl_tcp exited during startup"));
        assert!(message.contains("diagnostic 7"));
        assert!(!message.contains("diagnostic 0"));
    }

    #[test]
    fn sample_reader_reassembles_chunks_and_observes_disconnect() {
        let (sender, receiver) = mpsc::sync_channel(2);
        sender.send(vec![1_u8, 2, 3]).unwrap();
        sender.send(vec![4_u8, 5]).unwrap();
        let mut reader = SampleStream { receiver }.into_reader(Arc::new(AtomicBool::new(false)));

        let mut first = [0_u8; 5];
        reader.read_exact(&mut first).unwrap();
        assert_eq!(first, [1, 2, 3, 4, 5]);

        drop(sender);
        let mut extra = [0_u8; 1];
        assert_eq!(reader.read(&mut extra).unwrap(), 0);
    }

    #[test]
    fn cancellation_breaks_read_exact_instead_of_spinning() {
        let (_sender, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(true));
        let mut reader = SampleStream { receiver }.into_reader(stop);

        let mut buffer = [0_u8; 8];
        let error = reader
            .read_exact(&mut buffer)
            .expect_err("a stopped reader must not retry forever");

        assert_eq!(error.kind(), io::ErrorKind::ConnectionAborted);
    }
}
