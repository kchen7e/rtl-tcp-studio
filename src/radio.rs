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

use nnnoiseless::DenoiseState;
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
    pub fn label(self) -> &'static str {
        match self {
            Self::Wfm => "WFM",
            Self::Nfm => "NFM",
            Self::Am => "AM",
            Self::Usb => "USB",
            Self::Lsb => "LSB",
            Self::Cw => "CW",
            Self::Pm => "PM",
        }
    }

    fn cutoff_hz(self) -> f32 {
        match self {
            Self::Wfm => 15_000.0,
            Self::Nfm | Self::Pm => 7_000.0,
            Self::Am => 5_000.0,
            Self::Usb | Self::Lsb => 3_000.0,
            Self::Cw => 650.0,
        }
    }

    fn rf_bandwidth_hz(self) -> f32 {
        match self {
            Self::Wfm => 180_000.0,
            Self::Nfm | Self::Pm => 12_500.0,
            Self::Am => 10_000.0,
            Self::Usb | Self::Lsb => 4_000.0,
            Self::Cw => 1_000.0,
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

pub const TUNER_GAIN_TENTHS_DB: [u16; 29] = [
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372,
    386, 402, 421, 434, 439, 445, 480, 496,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioSettings {
    #[serde(default)]
    pub gain_tenths_db: Option<u16>,
    #[serde(default)]
    pub squelch_db: Option<u8>,
    #[serde(default)]
    pub bandwidth_hz: Option<u32>,
    #[serde(default)]
    pub deemphasis_us: Option<u16>,
    #[serde(default)]
    pub noise_suppression: bool,
}

impl Default for RadioSettings {
    fn default() -> Self {
        Self {
            gain_tenths_db: None,
            squelch_db: None,
            bandwidth_hz: None,
            deemphasis_us: Some(50),
            noise_suppression: false,
        }
    }
}

pub fn validate_radio_settings(
    settings: &RadioSettings,
    modulation: Modulation,
) -> Result<(), String> {
    if let Some(gain) = settings.gain_tenths_db
        && !TUNER_GAIN_TENTHS_DB.contains(&gain)
    {
        return Err("gain is not one of the supported tuner gain steps".to_owned());
    }
    if let Some(squelch) = settings.squelch_db
        && squelch > 30
    {
        return Err("squelch threshold must be between 0 and 30 dB".to_owned());
    }
    if let Some(bandwidth) = settings.bandwidth_hz {
        let maximum = modulation.cutoff_hz() as u32;
        if !(200..=maximum).contains(&bandwidth) {
            return Err(format!(
                "bandwidth for {} must be between 200 and {maximum} Hz",
                modulation.label()
            ));
        }
    }
    if let Some(deemphasis) = settings.deemphasis_us
        && !matches!(deemphasis, 50 | 75)
    {
        return Err("de-emphasis must be 50 or 75 microseconds".to_owned());
    }
    if settings.noise_suppression && modulation == Modulation::Wfm {
        return Err("voice noise suppression is not available for WFM".to_owned());
    }
    Ok(())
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
    settings: Arc<Mutex<RadioSettings>>,
    spectrum_tx: broadcast::Sender<Arc<SpectrumFrame>>,
    audio_tx: broadcast::Sender<Arc<Vec<u8>>>,
}

impl RadioState {
    pub fn new(config: RadioConfig) -> Self {
        let (spectrum_tx, _) = broadcast::channel(16);
        let (audio_tx, _) = broadcast::channel(64);
        Self {
            config: Arc::new(Mutex::new(config)),
            settings: Arc::new(Mutex::new(RadioSettings::default())),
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

    pub fn settings(&self) -> RadioSettings {
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn set_settings(&self, settings: RadioSettings) {
        *self
            .settings
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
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
    command_tx: Sender<RadioUpdate>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy)]
struct RadioUpdate {
    config: RadioConfig,
    settings: RadioSettings,
}

impl RadioWorkerGuard {
    pub fn start(
        state: RadioState,
        initial_config: RadioConfig,
        initial_settings: RadioSettings,
    ) -> Self {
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
                    initial_settings,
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

    pub fn update(&self, config: RadioConfig, settings: RadioSettings) {
        let _ = self.command_tx.send(RadioUpdate { config, settings });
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
    command_rx: Receiver<RadioUpdate>,
    initial_config: RadioConfig,
    initial_settings: RadioSettings,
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
        receive_radio_samples(
            state,
            &stop,
            &connection,
            command_rx,
            initial_config,
            initial_settings,
        )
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
    command_rx: Receiver<RadioUpdate>,
    initial_config: RadioConfig,
    initial_settings: RadioSettings,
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
    set_tuner_gain(&mut stream, initial_settings.gain_tenths_db)?;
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
    let mut settings = initial_settings;
    let mut demodulator = Demodulator::new(config.modulation);
    let mut bandwidth_hz = settings
        .bandwidth_hz
        .unwrap_or(config.modulation.cutoff_hz() as u32);
    let mut decimator = Decimator::new(bandwidth_hz as f32);
    let mut deemphasis = Deemphasis::new(config.modulation, settings.deemphasis_us);
    let mut voice_denoiser = (initial_settings.noise_suppression
        && initial_config.modulation != Modulation::Wfm)
        .then(VoiceDenoiser::new);
    let mut squelch_open = settings.squelch_db.is_none();
    let mut squelch_hold = 0_u8;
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

        let mut latest_update = None;
        while let Ok(next_update) = command_rx.try_recv() {
            latest_update = Some(next_update);
        }
        if let Some(next_update) = latest_update {
            let next_config = next_update.config;
            let next_settings = next_update.settings;
            if next_config.frequency_hz != config.frequency_hz {
                send_command(&mut stream, 0x01, next_config.frequency_hz as u32)
                    .map_err(|error| format!("could not set the frequency: {error}"))?;
            }
            if next_settings.gain_tenths_db != settings.gain_tenths_db {
                set_tuner_gain(&mut stream, next_settings.gain_tenths_db)?;
            }
            if next_config.modulation != config.modulation {
                demodulator = Demodulator::new(next_config.modulation);
            }
            let next_bandwidth_hz = next_settings
                .bandwidth_hz
                .unwrap_or(next_config.modulation.cutoff_hz() as u32);
            if next_bandwidth_hz != bandwidth_hz {
                decimator = Decimator::new(next_bandwidth_hz as f32);
                bandwidth_hz = next_bandwidth_hz;
            }
            if next_config.modulation != config.modulation
                || next_settings.deemphasis_us != settings.deemphasis_us
            {
                deemphasis = Deemphasis::new(next_config.modulation, next_settings.deemphasis_us);
            }
            let denoise_next =
                next_settings.noise_suppression && next_config.modulation != Modulation::Wfm;
            if denoise_next != voice_denoiser.is_some() {
                voice_denoiser = denoise_next.then(VoiceDenoiser::new);
            }
            if next_settings.squelch_db != settings.squelch_db {
                squelch_hold = 0;
                squelch_open = next_settings.squelch_db.is_none();
            }
            config = next_config;
            settings = next_settings;
        }

        let iq = normalise_iq(&raw);
        let frame = spectrum.analyse(&iq, config.frequency_hz);
        let snr_db = channel_snr_db(&frame, config.modulation);
        let _ = state.spectrum_tx.send(Arc::new(frame));

        demodulated.clear();
        demodulator.demodulate(&iq, &mut demodulated);
        audio.clear();
        decimator.process(&demodulated, &mut audio);
        if let Some(filter) = deemphasis.as_mut() {
            filter.process(&mut audio);
        }
        if let Some(denoiser) = voice_denoiser.as_mut() {
            audio = denoiser.process(&audio);
        }
        let mut pcm = pcm16_le(&audio);
        if let Some(threshold_db) = settings.squelch_db {
            if snr_db >= f32::from(threshold_db) {
                squelch_open = true;
                squelch_hold = 6;
            } else if squelch_hold > 0 {
                squelch_hold -= 1;
            } else {
                squelch_open = false;
            }
            if !squelch_open {
                pcm.fill(0);
            }
        }
        if !pcm.is_empty() {
            let _ = state.audio_tx.send(Arc::new(pcm));
        }
    }

    Ok(())
}

fn set_tuner_gain(stream: &mut TcpStream, gain_tenths_db: Option<u16>) -> Result<(), String> {
    if let Some(gain) = gain_tenths_db {
        send_command(stream, 0x03, 1)
            .map_err(|error| format!("could not enable manual gain: {error}"))?;
        send_command(stream, 0x04, u32::from(gain))
            .map_err(|error| format!("could not set tuner gain: {error}"))?;
    } else {
        send_command(stream, 0x03, 0)
            .map_err(|error| format!("could not enable automatic gain: {error}"))?;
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

struct Deemphasis {
    alpha: f32,
    state: f32,
}

impl Deemphasis {
    fn new(modulation: Modulation, microseconds: Option<u16>) -> Option<Self> {
        if modulation != Modulation::Wfm {
            return None;
        }
        let time_constant = f32::from(microseconds?);
        let time_constant_seconds = time_constant * 1e-6;
        let sample_period = 1.0 / AUDIO_SAMPLE_RATE as f32;
        Some(Self {
            alpha: sample_period / (time_constant_seconds + sample_period),
            state: 0.0,
        })
    }

    fn process(&mut self, samples: &mut [f32]) {
        for sample in samples {
            self.state += self.alpha * (*sample - self.state);
            *sample = self.state;
        }
    }
}

struct VoiceDenoiser {
    state: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    drop_first_frame: bool,
}

impl VoiceDenoiser {
    fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            pending: Vec::new(),
            drop_first_frame: true,
        }
    }

    fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        const FRAME_SIZE: usize = DenoiseState::FRAME_SIZE;
        self.pending.extend(
            samples
                .iter()
                .map(|sample| sample.clamp(-1.0, 1.0) * 32768.0),
        );
        let data = std::mem::take(&mut self.pending);
        let complete = data.len() / FRAME_SIZE * FRAME_SIZE;
        let mut processed = Vec::with_capacity(complete);
        let mut input_frame = [0.0_f32; FRAME_SIZE];
        let mut output_frame = [0.0_f32; FRAME_SIZE];

        for chunk in data[..complete].as_chunks::<FRAME_SIZE>().0 {
            input_frame.copy_from_slice(chunk);
            self.state.process_frame(&mut output_frame, &input_frame);
            if self.drop_first_frame {
                self.drop_first_frame = false;
                continue;
            }
            processed.extend(
                output_frame
                    .iter()
                    .map(|sample| (sample / 32768.0).clamp(-1.0, 1.0)),
            );
        }
        self.pending.extend_from_slice(&data[complete..]);
        processed
    }
}

fn channel_snr_db(frame: &SpectrumFrame, modulation: Modulation) -> f32 {
    if frame.bins.is_empty() || frame.bin_width_hz <= 0.0 {
        return 0.0;
    }
    let centre = frame.bins.len() / 2;
    let half_bins =
        (((modulation.rf_bandwidth_hz() / 2.0) / frame.bin_width_hz).ceil() as usize).max(1);
    let start = centre.saturating_sub(half_bins);
    let end = (centre + half_bins + 1).min(frame.bins.len());
    if start >= end {
        return 0.0;
    }
    let powers = frame
        .bins
        .iter()
        .map(|decibels| 10.0_f32.powf(decibels / 10.0))
        .collect::<Vec<_>>();
    let signal_mean = powers[start..end].iter().sum::<f32>() / powers[start..end].len() as f32;
    let mut sorted = powers;
    sorted.sort_by(f32::total_cmp);
    let noise_floor = sorted[sorted.len() / 2].max(1e-12);
    10.0 * (signal_mean / noise_floor).max(1e-12).log10()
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
    fn validates_reception_settings_for_the_active_mode() {
        let settings = RadioSettings {
            gain_tenths_db: Some(496),
            squelch_db: Some(12),
            bandwidth_hz: Some(3_000),
            deemphasis_us: Some(75),
            noise_suppression: false,
        };
        assert!(validate_radio_settings(&settings, Modulation::Am).is_ok());
        assert!(validate_radio_settings(&settings, Modulation::Wfm).is_ok());

        let invalid_gain = RadioSettings {
            gain_tenths_db: Some(10),
            ..RadioSettings::default()
        };
        assert!(validate_radio_settings(&invalid_gain, Modulation::Wfm).is_err());

        let too_wide = RadioSettings {
            bandwidth_hz: Some(6_000),
            ..RadioSettings::default()
        };
        assert!(validate_radio_settings(&too_wide, Modulation::Am).is_err());

        let invalid_deemphasis = RadioSettings {
            deemphasis_us: Some(60),
            ..RadioSettings::default()
        };
        assert!(validate_radio_settings(&invalid_deemphasis, Modulation::Wfm).is_err());

        let voice_denoise = RadioSettings {
            noise_suppression: true,
            ..RadioSettings::default()
        };
        assert!(validate_radio_settings(&voice_denoise, Modulation::Am).is_ok());
        assert!(validate_radio_settings(&voice_denoise, Modulation::Wfm).is_err());
    }

    #[test]
    fn channel_snr_moves_above_the_noise_floor_for_a_centre_signal() {
        let mut flat = vec![-100.0_f32; SPECTRUM_BIN_COUNT];
        let frame = SpectrumFrame {
            center_hz: 100_000_000,
            sample_rate_hz: RADIO_SAMPLE_RATE,
            bin_width_hz: RADIO_SAMPLE_RATE as f32 / SPECTRUM_BIN_COUNT as f32,
            bins: flat.clone(),
        };
        assert!(channel_snr_db(&frame, Modulation::Nfm).abs() < 0.01);

        let centre = flat.len() / 2;
        for bin in &mut flat[centre - 4..=centre + 4] {
            *bin = -60.0;
        }
        let signal_frame = SpectrumFrame {
            bins: flat,
            ..frame
        };
        assert!(channel_snr_db(&signal_frame, Modulation::Nfm) > 30.0);
    }

    #[test]
    fn deemphasis_only_applies_to_wfm() {
        assert!(Deemphasis::new(Modulation::Am, Some(50)).is_none());
        let mut filter = Deemphasis::new(Modulation::Wfm, Some(50)).unwrap();
        let mut samples = vec![1.0_f32; 2_000];
        filter.process(&mut samples);
        assert!(samples[0] < 1.0);
        assert!(samples[1_999] > 0.9);
    }

    #[test]
    fn voice_denoiser_skips_its_fade_in_frame() {
        let mut denoiser = VoiceDenoiser::new();
        let output = denoiser.process(&vec![0.01_f32; DenoiseState::FRAME_SIZE * 3]);
        assert_eq!(output.len(), DenoiseState::FRAME_SIZE * 2);
        assert!(output.iter().all(|sample| sample.is_finite()));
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
