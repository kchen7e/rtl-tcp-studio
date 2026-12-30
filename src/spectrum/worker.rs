use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use tracing::debug;

use crate::{
    dsp::{SPECTRUM_BIN_COUNT, SpectrumAnalyser, normalise_iq},
    hardware::rtl_tcp::{RtlTcpSession, SampleReader, SampleStream},
    tuner::ReceiverIssueReporter,
};

use super::{SAMPLE_RATE_HZ, SpectrumState, model::*};

const SPECTRUM_CHUNK_BYTES: usize = 131_072;

pub struct SpectrumWorkerGuard {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    command_tx: Sender<SpectrumUpdate>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy)]
struct SpectrumUpdate {
    config: SpectrumConfig,
    settings: SpectrumSettings,
}

impl SpectrumWorkerGuard {
    pub fn start(
        state: SpectrumState,
        initial_config: SpectrumConfig,
        initial_settings: SpectrumSettings,
        samples: SampleStream,
        rtl_session: RtlTcpSession,
        reporter: ReceiverIssueReporter,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));
        let (command_tx, command_rx) = mpsc::channel();

        let thread_stop = Arc::clone(&stop);
        let thread_alive = Arc::clone(&alive);
        let thread = thread::Builder::new()
            .name("spectrum-worker".to_owned())
            .spawn(move || {
                let reader = samples.into_reader(Arc::clone(&thread_stop));
                if let Err(error) = receive_spectrum_samples(
                    state,
                    &thread_stop,
                    reader,
                    command_rx,
                    initial_config,
                    initial_settings,
                    &rtl_session,
                ) && !thread_stop.load(Ordering::Relaxed)
                {
                    reporter.error("spectrum-worker", error);
                }
                thread_alive.store(false, Ordering::Release);
            })
            .expect("failed to start the spectrum worker thread");

        Self {
            stop,
            alive,
            command_tx,
            thread: Some(thread),
        }
    }

    pub fn is_running(&self) -> bool {
        self.alive.load(Ordering::Acquire)
    }

    pub fn update(&self, config: SpectrumConfig, settings: SpectrumSettings) {
        let _ = self.command_tx.send(SpectrumUpdate { config, settings });
    }

    fn shutdown_worker(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.alive.store(false, Ordering::Release);

        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    pub fn stop(mut self) {
        self.shutdown_worker();
    }
}

impl Drop for SpectrumWorkerGuard {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

fn receive_spectrum_samples(
    state: SpectrumState,
    stop: &AtomicBool,
    mut samples: SampleReader,
    command_rx: Receiver<SpectrumUpdate>,
    initial_config: SpectrumConfig,
    initial_settings: SpectrumSettings,
    rtl_session: &RtlTcpSession,
) -> Result<(), String> {
    debug!(
        target: "rtl_adsb::spectrum",
        "📈 Spectrum receiver active on {:.3} MHz",
        initial_config.frequency_hz as f64 / 1_000_000.0,
    );

    let mut config = initial_config;
    let mut settings = initial_settings;
    let mut analyser = SpectrumAnalyser::new();
    let mut raw = vec![0_u8; SPECTRUM_CHUNK_BYTES];
    let bin_width_hz = SAMPLE_RATE_HZ as f32 / SPECTRUM_BIN_COUNT as f32;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        samples
            .read_exact(&mut raw)
            .map_err(|error| format!("could not read IQ samples: {error}"))?;

        let mut latest_update = None;
        while let Ok(next_update) = command_rx.try_recv() {
            latest_update = Some(next_update);
        }
        if let Some(next_update) = latest_update {
            let next_config = next_update.config;
            let next_settings = next_update.settings;
            debug!(
                target: "rtl_adsb::spectrum",
                frequency_hz = next_config.frequency_hz,
                gain_tenths_db = ?next_settings.gain_tenths_db,
                "applying spectrum update"
            );
            if next_config.frequency_hz != config.frequency_hz {
                rtl_session.set_frequency(next_config.frequency_hz as u32)?;
            }
            if next_settings.gain_tenths_db != settings.gain_tenths_db {
                rtl_session.set_tuner_gain(next_settings.gain_tenths_db)?;
            }
            config = next_config;
            settings = next_settings;
        }

        let iq = normalise_iq(&raw);
        let bins = analyser.analyse_bins(&iq);
        state.publish(SpectrumFrame {
            center_hz: config.frequency_hz,
            sample_rate_hz: SAMPLE_RATE_HZ,
            bin_width_hz,
            bins,
        });
    }

    Ok(())
}
