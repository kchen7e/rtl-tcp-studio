use std::{
    io::Read,
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use crate::hardware::rtl_tcp;

use super::{RadioState, dsp::*, model::*};

const RADIO_CHUNK_BYTES: usize = 131_072;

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
        rtl_supervisor: rtl_tcp::RtlTcpSupervisor,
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
                    rtl_supervisor,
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
    rtl_supervisor: rtl_tcp::RtlTcpSupervisor,
) -> Result<(), String> {
    (|| {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        rtl_supervisor.ensure_started()?;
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
    })()
}

fn receive_radio_samples(
    state: RadioState,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
    command_rx: Receiver<RadioUpdate>,
    initial_config: RadioConfig,
    initial_settings: RadioSettings,
) -> Result<(), String> {
    let mut stream = rtl_tcp::connect()?;
    rtl_tcp::set_sample_rate(&mut stream, RADIO_SAMPLE_RATE)?;
    rtl_tcp::set_tuner_gain(&mut stream, initial_settings.gain_tenths_db)?;
    rtl_tcp::set_frequency(&mut stream, initial_config.frequency_hz as u32)?;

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
                rtl_tcp::set_frequency(&mut stream, next_config.frequency_hz as u32)?;
            }
            if next_settings.gain_tenths_db != settings.gain_tenths_db {
                rtl_tcp::set_tuner_gain(&mut stream, next_settings.gain_tenths_db)?;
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
