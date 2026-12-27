use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use crate::flight::{
    tracker::RadarState,
    tracking::{self, Signal, TrackingType},
};

const RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const READ_CHUNK_BYTES: usize = 262_144;
const SAMPLE_COUNT: usize = READ_CHUNK_BYTES / 2;

pub struct WorkerGuard {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerGuard {
    pub fn start(radar: RadarState, tracking_type: &'static TrackingType) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let connection = Arc::new(Mutex::new(None));

        let thread_stop = Arc::clone(&stop);
        let thread_connection = Arc::clone(&connection);
        let thread = thread::Builder::new()
            .name("sdr-worker".to_owned())
            .spawn(move || {
                if let Err(error) = run_sdr(&radar, &thread_stop, &thread_connection, tracking_type)
                    && !thread_stop.load(Ordering::Relaxed)
                {
                    eprintln!("SDR worker stopped: {error}");
                }
            })
            .expect("failed to start the SDR worker thread");

        Self {
            stop,
            connection,
            thread: Some(thread),
        }
    }

    fn shutdown_worker(&mut self) {
        self.stop.store(true, Ordering::Relaxed);

        if let Ok(mut connection) = self.connection.lock()
            && let Some(stream) = connection.take()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }

        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn stop(mut self) {
        self.shutdown_worker();
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

fn run_sdr(
    radar: &RadarState,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
    tracking_type: &'static TrackingType,
) -> Result<(), String> {
    let _ = Command::new("killall")
        .args(["-9", "rtl_tcp"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    let mut process =
        start_rtl_tcp().map_err(|error| format!("could not start rtl_tcp: {error}"))?;
    thread::sleep(Duration::from_secs(1));

    let result = (|| {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        receive_samples(radar, stop, connection, tracking_type)
    })();

    stop_rtl_tcp(&mut process);
    result
}

fn start_rtl_tcp() -> io::Result<Child> {
    Command::new("rtl_tcp")
        .args(["-a", "127.0.0.1", "-p", "1234"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn stop_rtl_tcp(process: &mut Child) {
    let _ = process.kill();
    let _ = process.wait();
}

fn receive_samples(
    radar: &RadarState,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
    tracking_type: &'static TrackingType,
) -> Result<(), String> {
    let sample_rate_hz = tracking_type
        .sample_rate_hz
        .ok_or_else(|| format!("{} has no sample rate configured", tracking_type.name))?;
    let frequency_hz = tracking_type
        .frequency_hz
        .ok_or_else(|| format!("{} has no frequency configured", tracking_type.name))?;
    let protocol = tracking_type
        .protocol()
        .ok_or_else(|| format!("{} is not available", tracking_type.name))?;

    let address: SocketAddr = RTL_TCP_ADDRESS
        .parse()
        .map_err(|error| format!("invalid rtl_tcp address: {error}"))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|error| format!("could not connect to rtl_tcp: {error}"))?;

    let mut header = [0_u8; 12];
    stream
        .read_exact(&mut header)
        .map_err(|error| format!("could not read the rtl_tcp header: {error}"))?;

    send_command(&mut stream, 0x02, sample_rate_hz)
        .map_err(|error| format!("could not set the sample rate: {error}"))?;
    if let Some(gain_tenths_db) = tracking_type.manual_gain_tenths_db {
        send_command(&mut stream, 0x03, 1)
            .map_err(|error| format!("could not select manual gain: {error}"))?;
        send_command(&mut stream, 0x04, u32::from(gain_tenths_db))
            .map_err(|error| format!("could not set the gain: {error}"))?;
    } else {
        send_command(&mut stream, 0x03, 0)
            .map_err(|error| format!("could not select automatic gain: {error}"))?;
    }
    send_command(&mut stream, 0x01, frequency_hz as u32)
        .map_err(|error| format!("could not set the frequency: {error}"))?;

    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }

    let shared_stream = stream
        .try_clone()
        .map_err(|error| format!("could not clone the rtl_tcp stream: {error}"))?;
    *connection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(shared_stream);

    println!(
        "📡 {} receiver active at {:.3} MHz -> http://127.0.0.1:8000",
        tracking_type.name,
        frequency_hz as f64 / 1_000_000.0
    );

    let mut raw = vec![0_u8; READ_CHUNK_BYTES];
    let mut magnitudes = Vec::with_capacity(SAMPLE_COUNT);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        stream
            .read_exact(&mut raw)
            .map_err(|error| format!("could not read IQ samples: {error}"))?;

        calculate_magnitudes(&raw, &mut magnitudes);
        let signal = Signal {
            envelope: &magnitudes,
            sample_rate_hz,
        };
        let messages = tracking::decode_signal(protocol, &signal);
        let now = crate::flight::tracker::unix_seconds();
        for message in messages {
            radar.record(message, now);
        }
        radar.prune_old_planes();
    }

    Ok(())
}

fn send_command(stream: &mut TcpStream, command: u8, value: u32) -> io::Result<()> {
    let mut packet = [0_u8; 5];
    packet[0] = command;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet)
}

fn calculate_magnitudes(raw: &[u8], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(SAMPLE_COUNT);

    let (pairs, _) = raw.as_chunks::<2>();
    for pair in pairs {
        let in_phase = (f32::from(pair[0]) - 127.5) / 127.5;
        let quadrature = (f32::from(pair[1]) - 127.5) / 127.5;
        out.push(in_phase.hypot(quadrature));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_iq_pairs_to_magnitudes() {
        let raw = [127_u8, 127, 255, 127, 0, 127, 127, 255];
        let mut magnitudes = Vec::new();
        calculate_magnitudes(&raw, &mut magnitudes);

        assert_eq!(magnitudes.len(), 4);
        assert!(magnitudes[0] < 0.01);
        assert!(magnitudes[1] > 0.99);
        assert!(magnitudes[2] > 0.99);
        assert!(magnitudes[3] > 0.99);
    }
}
