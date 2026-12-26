use std::{
    f32::consts::TAU,
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub const RADIO_SAMPLE_RATE: u32 = 1_200_000;
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const MIN_FREQUENCY_HZ: u64 = 500_000;
pub const MAX_FREQUENCY_HZ: u64 = 1_766_000_000;

const RTL_TCP_ADDRESS: &str = "127.0.0.1:1234";
const RADIO_CHUNK_BYTES: usize = 131_072;
const DECIMATION: usize = (RADIO_SAMPLE_RATE / AUDIO_SAMPLE_RATE) as usize;
const FFT_SIZE: usize = 4_096;
const SPECTRUM_BIN_COUNT: usize = 1_024;
const FILTER_TAPS: usize = 513;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modulation {
    Wfm,
    Nfm,
    Am,
    Usb,
    Lsb,
    Cw,
    Pm,
}

impl Modulation {
    fn cutoff_hz(self) -> f32 {
        match self {
            Self::Wfm => 15_000.0,
            Self::Nfm | Self::Pm => 7_000.0,
            Self::Am => 5_000.0,
            Self::Usb | Self::Lsb => 3_000.0,
            Self::Cw => 650.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioConfig {
    pub frequency_hz: u64,
    pub modulation: Modulation,
}

impl Default for RadioConfig {
    fn default() -> Self {
        Self {
            frequency_hz: 90_900_000,
            modulation: Modulation::Wfm,
        }
    }
}

pub fn validate_radio_config(config: &RadioConfig) -> Result<(), String> {
    if !(MIN_FREQUENCY_HZ..=MAX_FREQUENCY_HZ).contains(&config.frequency_hz) {
        return Err(format!(
            "frequency must be between {MIN_FREQUENCY_HZ} and {MAX_FREQUENCY_HZ} Hz"
        ));
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct SpectrumFrame {
    pub center_hz: u64,
    pub sample_rate_hz: u32,
    pub bin_width_hz: f32,
    pub bins: Vec<f32>,
}

#[derive(Clone)]
pub struct RadioState {
    config: Arc<Mutex<RadioConfig>>,
    spectrum_tx: broadcast::Sender<Arc<SpectrumFrame>>,
    audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
}

impl RadioState {
    pub fn new(config: RadioConfig) -> Self {
        let (spectrum_tx, _) = broadcast::channel(16);
        let (audio_tx, _) = broadcast::channel(64);
        Self {
            config: Arc::new(Mutex::new(config)),
            spectrum_tx,
            audio_tx,
        }
    }

    pub fn config(&self) -> RadioConfig {
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_config(&self, config: RadioConfig) {
        *self
            .config
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = config;
    }

    pub fn subscribe_spectrum(&self) -> broadcast::Receiver<Arc<SpectrumFrame>> {
        self.spectrum_tx.subscribe()
    }

    pub fn subscribe_audio(&self) -> broadcast::Receiver<Arc<Vec<u8>>> {
        self.audio_tx.subscribe()
    }
}

pub struct RadioWorkerGuard {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
    command_tx: Sender<RadioConfig>,
    thread: Option<JoinHandle<()>>,
}

impl RadioWorkerGuard {
    pub fn start(state: RadioState, initial_config: RadioConfig) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let connection = Arc::new(Mutex::new(None));
        let (command_tx, command_rx) = mpsc::channel();

        let thread_stop = Arc::clone(&stop);
        let thread_connection = Arc::clone(&connection);
        let thread_state = state.clone();
        let thread = thread::Builder::new()
            .name("radio-worker".to_owned())
            .spawn(move || {
                if let Err(error) = run_radio_worker(
                    thread_state,
                    thread_stop.clone(),
                    thread_connection,
                    command_rx,
                    initial_config,
                ) && !thread_stop.load(Ordering::Relaxed)
                {
                    eprintln!("Radio worker stopped: {error}");
                }
            })
            .expect("failed to start the radio worker thread");

        Self {
            stop,
            connection,
            command_tx,
            thread: Some(thread),
        }
    }

    pub fn retune(&self, config: RadioConfig) {
        let _ = self.command_tx.send(config);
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

impl Drop for RadioWorkerGuard {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

fn run_radio_worker(
    state: RadioState,
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
    command_rx: Receiver<RadioConfig>,
    initial_config: RadioConfig,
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
        receive_radio_samples(state, &stop, &connection, command_rx, initial_config)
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

fn receive_radio_samples(
    state: RadioState,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
    command_rx: Receiver<RadioConfig>,
    initial_config: RadioConfig,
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

    send_command(&mut stream, 0x02, RADIO_SAMPLE_RATE)
        .map_err(|error| format!("could not set the sample rate: {error}"))?;
    send_command(&mut stream, 0x03, 0)
        .map_err(|error| format!("could not enable automatic gain: {error}"))?;
    send_command(&mut stream, 0x01, initial_config.frequency_hz as u32)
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
        "📻 Radio receiver active on {:.3} MHz ({:?})",
        initial_config.frequency_hz as f64 / 1_000_000.0,
        initial_config.modulation
    );

    let mut config = initial_config;
    let mut demodulator = Demodulator::new(config.modulation);
    let mut decimator = Decimator::new(config.modulation.cutoff_hz());
    let mut spectrum = SpectrumAnalyser::new();
    let mut raw = vec![0_u8; RADIO_CHUNK_BYTES];
    let mut demodulated = Vec::with_capacity(65_536);
    let mut audio = Vec::with_capacity(2_622);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        stream
            .read_exact(&mut raw)
            .map_err(|error| format!("could not read IQ samples: {error}"))?;

        let mut latest_config = None;
        while let Ok(next_config) = command_rx.try_recv() {
            latest_config = Some(next_config);
        }
        if let Some(next_config) = latest_config {
            if next_config.frequency_hz != config.frequency_hz {
                send_command(&mut stream, 0x01, next_config.frequency_hz as u32)
                    .map_err(|error| format!("could not set the frequency: {error}"))?;
            }
            if next_config.modulation != config.modulation {
                demodulator = Demodulator::new(next_config.modulation);
                decimator = Decimator::new(next_config.modulation.cutoff_hz());
            }
            config = next_config;
        }

        let iq = normalise_iq(&raw);
        let frame = spectrum.analyse(&iq, config.frequency_hz);
        let _ = state.spectrum_tx.send(Arc::new(frame));

        demodulated.clear();
        demodulator.demodulate(&iq, &mut demodulated);
        audio.clear();
        decimator.process(&demodulated, &mut audio);
        let pcm = pcm16_le(&audio);
        let _ = state.audio_tx.send(Arc::new(pcm));
    }

    Ok(())
}

fn send_command(stream: &mut TcpStream, command: u8, value: u32) -> io::Result<()> {
    let mut packet = [0_u8; 5];
    packet[0] = command;
    packet[1..].copy_from_slice(&value.to_be_bytes());
    stream.write_all(&packet)
}

fn normalise_iq(raw: &[u8]) -> Vec<Complex32> {
    let (pairs, _) = raw.as_chunks::<2>();
    let mut sum_i = 0.0_f32;
    let mut sum_q = 0.0_f32;

    for pair in pairs {
        sum_i += (f32::from(pair[0]) - 127.5) / 127.5;
        sum_q += (f32::from(pair[1]) - 127.5) / 127.5;
    }

    let count = pairs.len().max(1) as f32;
    let mean_i = sum_i / count;
    let mean_q = sum_q / count;

    pairs
        .iter()
        .map(|pair| {
            Complex32::new(
                (f32::from(pair[0]) - 127.5) / 127.5 - mean_i,
                (f32::from(pair[1]) - 127.5) / 127.5 - mean_q,
            )
        })
        .collect()
}

struct Demodulator {
    mode: Modulation,
    previous: Complex32,
    phase: f32,
    am_dc: f32,
    pm_integrator: f32,
    pm_dc: f32,
}

impl Demodulator {
    fn new(mode: Modulation) -> Self {
        Self {
            mode,
            previous: Complex32::default(),
            phase: 0.0,
            am_dc: 0.0,
            pm_integrator: 0.0,
            pm_dc: 0.0,
        }
    }

    fn demodulate(&mut self, iq: &[Complex32], out: &mut Vec<f32>) {
        match self.mode {
            Modulation::Wfm | Modulation::Nfm => {
                let gain = if self.mode == Modulation::Wfm {
                    1.4
                } else {
                    16.0
                };
                for &sample in iq {
                    let angle = (sample * self.previous.conj()).arg();
                    self.previous = sample;
                    out.push(angle * gain);
                }
            }
            Modulation::Am => {
                for &sample in iq {
                    let magnitude = sample.norm();
                    self.am_dc += 0.0002 * (magnitude - self.am_dc);
                    out.push((magnitude - self.am_dc) * 2.0);
                }
            }
            Modulation::Pm => {
                for &sample in iq {
                    let angle = (sample * self.previous.conj()).arg();
                    self.previous = sample;
                    self.pm_integrator = self.pm_integrator * 0.998 + angle;
                    self.pm_dc += 0.0005 * (self.pm_integrator - self.pm_dc);
                    out.push((self.pm_integrator - self.pm_dc) * 0.6);
                }
            }
            Modulation::Usb | Modulation::Lsb | Modulation::Cw => {
                let shift_hz = match self.mode {
                    Modulation::Usb => 1_500.0,
                    Modulation::Lsb => -1_500.0,
                    Modulation::Cw => 700.0,
                    _ => 0.0,
                };
                let increment = TAU * shift_hz / RADIO_SAMPLE_RATE as f32;

                for &sample in iq {
                    let (sin, cos) = self.phase.sin_cos();
                    let real = sample.re * cos + sample.im * sin;
                    self.phase = (self.phase + increment) % TAU;
                    out.push(real * 2.0);
                }
            }
        }
    }
}

struct Decimator {
    taps: Vec<f32>,
    history: Vec<f32>,
    cursor: usize,
    phase: usize,
}

impl Decimator {
    fn new(cutoff_hz: f32) -> Self {
        let centre = (FILTER_TAPS / 2) as f32;
        let normalised_cutoff = (cutoff_hz / RADIO_SAMPLE_RATE as f32).clamp(0.001, 0.45);
        let mut taps: Vec<f32> = (0..FILTER_TAPS)
            .map(|index| {
                let offset = index as f32 - centre;
                let sinc = if offset.abs() < 1e-6 {
                    2.0 * normalised_cutoff
                } else {
                    (TAU * normalised_cutoff * offset).sin() / (std::f32::consts::PI * offset)
                };
                let window = 0.5 - 0.5 * (TAU * index as f32 / (FILTER_TAPS - 1) as f32).cos();
                sinc * window
            })
            .collect();
        let total: f32 = taps.iter().sum();
        for tap in &mut taps {
            *tap /= total;
        }

        Self {
            taps,
            history: vec![0.0; FILTER_TAPS],
            cursor: 0,
            phase: 0,
        }
    }

    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for &sample in input {
            self.history[self.cursor] = sample;
            self.cursor = (self.cursor + 1) % FILTER_TAPS;
            self.phase += 1;

            if self.phase == DECIMATION {
                self.phase = 0;
                let mut total = 0.0;
                let mut index = self.cursor;

                for &tap in &self.taps {
                    index = if index == 0 {
                        FILTER_TAPS - 1
                    } else {
                        index - 1
                    };
                    total += self.history[index] * tap;
                }
                out.push(total);
            }
        }
    }
}

struct SpectrumAnalyser {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    window_sum: f32,
    buffer: Vec<Complex32>,
}

impl SpectrumAnalyser {
    fn new() -> Self {
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|index| 0.5 - 0.5 * (TAU * index as f32 / (FFT_SIZE - 1) as f32).cos())
            .collect();
        let window_sum: f32 = window.iter().sum();

        Self {
            fft,
            window,
            window_sum,
            buffer: vec![Complex32::default(); FFT_SIZE],
        }
    }

    fn analyse(&mut self, iq: &[Complex32], centre_hz: u64) -> SpectrumFrame {
        for index in 0..FFT_SIZE {
            self.buffer[index] = iq[index] * self.window[index];
        }
        self.fft.process(&mut self.buffer);

        let group_size = FFT_SIZE / SPECTRUM_BIN_COUNT;
        let scale = 1.0 / (self.window_sum * self.window_sum);
        let mut bins = Vec::with_capacity(SPECTRUM_BIN_COUNT);

        for band in 0..SPECTRUM_BIN_COUNT {
            let mut total = 0.0_f32;
            for offset in 0..group_size {
                let shifted_index = band * group_size + offset;
                let natural_index = (shifted_index + FFT_SIZE / 2) % FFT_SIZE;
                total += self.buffer[natural_index].norm_sqr();
            }
            let mean_power = total * scale / group_size as f32;
            bins.push((10.0 * (mean_power + 1e-12).log10()).max(-120.0));
        }

        SpectrumFrame {
            center_hz: centre_hz,
            sample_rate_hz: RADIO_SAMPLE_RATE,
            bin_width_hz: RADIO_SAMPLE_RATE as f32 / SPECTRUM_BIN_COUNT as f32,
            bins,
        }
    }
}

fn pcm16_le(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let value = sample.clamp(-1.0, 1.0);
        let encoded = (value * f32::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&encoded.to_le_bytes());
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_finds_a_tone_in_the_expected_bin() {
        let tone_hz = 100_000.0_f32;
        let iq: Vec<Complex32> = (0..FFT_SIZE)
            .map(|index| {
                let phase = TAU * tone_hz * index as f32 / RADIO_SAMPLE_RATE as f32;
                Complex32::new(phase.cos() * 0.5, phase.sin() * 0.5)
            })
            .collect();

        let mut analyser = SpectrumAnalyser::new();
        let frame = analyser.analyse(&iq, 100_000_000);
        let peak = frame
            .bins
            .iter()
            .enumerate()
            .max_by(|(_, left), (_, right)| left.total_cmp(right))
            .map(|(index, _)| index)
            .unwrap();

        let expected = (((tone_hz / RADIO_SAMPLE_RATE as f32) * FFT_SIZE as f32).round() as usize)
            .saturating_add(FFT_SIZE / 2)
            / (FFT_SIZE / SPECTRUM_BIN_COUNT);
        assert!(peak.abs_diff(expected) <= 1);
        assert_eq!(frame.bins.len(), SPECTRUM_BIN_COUNT);
    }

    #[test]
    fn decimator_reduces_the_sample_rate() {
        let mut decimator = Decimator::new(7_000.0);
        let input = vec![1.0_f32; 65_536];
        let mut output = Vec::new();
        decimator.process(&input, &mut output);

        assert_eq!(output.len(), 2_621);
        assert!((output.last().copied().unwrap() - 1.0).abs() < 0.01);
    }

    #[test]
    fn validates_the_tuning_range() {
        assert!(
            validate_radio_config(&RadioConfig {
                frequency_hz: 90_900_000,
                modulation: Modulation::Wfm,
            })
            .is_ok()
        );
        assert!(
            validate_radio_config(&RadioConfig {
                frequency_hz: 10,
                modulation: Modulation::Am,
            })
            .is_err()
        );
    }

    #[test]
    fn amplitude_demodulation_produces_audio() {
        let tone_hz = 1_000.0_f32;
        let iq: Vec<Complex32> = (0..65_536)
            .map(|index| {
                let envelope =
                    0.5 + 0.35 * (TAU * tone_hz * index as f32 / RADIO_SAMPLE_RATE as f32).sin();
                Complex32::new(envelope, 0.0)
            })
            .collect();

        let mut demodulator = Demodulator::new(Modulation::Am);
        let mut demodulated = Vec::new();
        demodulator.demodulate(&iq, &mut demodulated);
        let mut decimator = Decimator::new(Modulation::Am.cutoff_hz());
        let mut audio = Vec::new();
        decimator.process(&demodulated, &mut audio);

        let rms =
            (audio.iter().map(|sample| sample * sample).sum::<f32>() / audio.len() as f32).sqrt();
        assert!(rms > 0.01);
        assert!(audio.iter().all(|sample| sample.is_finite()));
    }
}
