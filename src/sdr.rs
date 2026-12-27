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

use crate::{decoder, radar::RadarState};

const RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const READ_CHUNK_BYTES: usize = 262_144;
const SAMPLE_COUNT: usize = READ_CHUNK_BYTES / 2;
const PREAMBLE_SAMPLES: usize = 16;
const MESSAGE_SAMPLES: usize = 240;
const CANDIDATE_END_MARGIN: usize = 242;

const PREAMBLE_HIGH_INDICES: [usize; 4] = [0, 2, 7, 9];
const PREAMBLE_LOW_INDICES: [usize; 12] = [1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 15];

pub struct WorkerGuard {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerGuard {
    pub fn start(radar: RadarState) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let connection = Arc::new(Mutex::new(None));

        let thread_stop = Arc::clone(&stop);
        let thread_connection = Arc::clone(&connection);
        let thread = thread::Builder::new()
            .name("sdr-worker".to_owned())
            .spawn(move || {
                if let Err(error) = run_sdr(&radar, &thread_stop, &thread_connection)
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
        receive_samples(radar, stop, connection)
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
) -> Result<(), String> {
    let address: SocketAddr = RTL_TCP_ADDRESS
        .parse()
        .map_err(|error| format!("invalid rtl_tcp address: {error}"))?;
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))
        .map_err(|error| format!("could not connect to rtl_tcp: {error}"))?;

    let mut header = [0_u8; 12];
    stream
        .read_exact(&mut header)
        .map_err(|error| format!("could not read the rtl_tcp header: {error}"))?;

    send_command(&mut stream, 0x02, 2_000_000)
        .map_err(|error| format!("could not set the sample rate: {error}"))?;
    send_command(&mut stream, 0x03, 1)
        .map_err(|error| format!("could not select manual gain: {error}"))?;
    send_command(&mut stream, 0x04, 496)
        .map_err(|error| format!("could not set the gain: {error}"))?;
    send_command(&mut stream, 0x01, 1_090_000_000)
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

    println!("📡 High-sensitivity 1090 MHz decoder active -> http://127.0.0.1:8000");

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
        process_samples(&magnitudes, radar);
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

fn process_samples(magnitudes: &[f32], radar: &RadarState) {
    if magnitudes.is_empty() {
        return;
    }

    let noise = median(magnitudes);
    let threshold = noise * 1.85;
    let candidate_end = magnitudes.len().saturating_sub(CANDIDATE_END_MARGIN);
    let mut sample_index = 1;

    while sample_index < candidate_end {
        if magnitudes[sample_index] <= threshold {
            sample_index += 1;
            continue;
        }

        let base_index = sample_index + 1;
        let mut decoded_any = false;

        for offset in [0_isize, -1, 1] {
            let position = base_index as isize + offset;
            let Ok(position) = usize::try_from(position) else {
                continue;
            };
            let Some(window) = magnitudes.get(position..position + PREAMBLE_SAMPLES) else {
                continue;
            };

            let high = PREAMBLE_HIGH_INDICES
                .iter()
                .map(|index| window[*index])
                .sum::<f32>()
                / PREAMBLE_HIGH_INDICES.len() as f32;
            let low = PREAMBLE_LOW_INDICES
                .iter()
                .map(|index| window[*index])
                .sum::<f32>()
                / PREAMBLE_LOW_INDICES.len() as f32;

            if high <= low * 1.35 {
                continue;
            }

            let Some(message_samples) =
                magnitudes.get(position + PREAMBLE_SAMPLES..position + MESSAGE_SAMPLES)
            else {
                continue;
            };

            let mut frame_bits = 0_u128;
            let (pairs, _) = message_samples.as_chunks::<2>();
            for pair in pairs {
                frame_bits = (frame_bits << 1) | u128::from(pair[0] > pair[1]);
            }

            if let Some(decoded) = decoder::decode_adsb_frame(frame_bits) {
                radar.record(decoded, crate::radar::unix_seconds());
                decoded_any = true;
                break;
            }
        }

        sample_index += if decoded_any { MESSAGE_SAMPLES } else { 1 };
    }
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    let middle = sorted.len() / 2;
    sorted.select_nth_unstable_by(middle, f32::total_cmp);

    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        let upper = sorted[middle];
        let lower = sorted[..middle]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        (lower + upper) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_median_for_odd_and_even_lengths() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
    }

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

    #[test]
    fn detects_and_records_a_message_from_samples() {
        let mut magnitudes = vec![0.01_f32; SAMPLE_COUNT];
        let message_start = 1000;
        let message: u128 = u128::from_str_radix("8D4840D6202CC371C32CE0576098", 16).unwrap();

        for index in PREAMBLE_HIGH_INDICES {
            magnitudes[message_start + index] = 1.0;
        }
        for index in PREAMBLE_LOW_INDICES {
            magnitudes[message_start + index] = 0.1;
        }

        for bit_index in 0..112 {
            let bit_set = (message >> (111 - bit_index)) & 1 == 1;
            let sample_start = message_start + PREAMBLE_SAMPLES + bit_index * 2;
            magnitudes[sample_start] = if bit_set { 1.0 } else { 0.1 };
            magnitudes[sample_start + 1] = if bit_set { 0.1 } else { 1.0 };
        }

        let radar = RadarState::new();
        process_samples(&magnitudes, &radar);
        process_samples(&magnitudes, &radar);

        let snapshot = radar.snapshot();
        assert_eq!(snapshot.count, 1);
        assert_eq!(snapshot.planes[0].icao, "4840D6");
        assert_eq!(snapshot.planes[0].callsign.as_deref(), Some("KLM1023"));
        assert_eq!(snapshot.planes[0].msgs, 2);
    }
}
