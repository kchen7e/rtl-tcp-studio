use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use tracing::debug;

use crate::{
    flight::{
        tracker::FlightTracker,
        tracking::{self, Signal, TrackingType},
    },
    hardware::rtl_tcp::{SampleReader, SampleStream},
    tuner::ReceiverIssueReporter,
};

const READ_CHUNK_BYTES: usize = 262_144;
const SAMPLE_COUNT: usize = READ_CHUNK_BYTES / 2;

pub struct WorkerGuard {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerGuard {
    pub fn start(
        radar: FlightTracker,
        tracking_type: &'static TrackingType,
        samples: SampleStream,
        reporter: ReceiverIssueReporter,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));

        let thread_stop = Arc::clone(&stop);
        let thread_alive = Arc::clone(&alive);
        let thread = thread::Builder::new()
            .name("sdr-worker".to_owned())
            .spawn(move || {
                let reader = samples.into_reader(Arc::clone(&thread_stop));
                if let Err(error) = run_sdr(&radar, &thread_stop, tracking_type, reader)
                    && !thread_stop.load(Ordering::Relaxed)
                {
                    reporter.error("flight-worker", error);
                }
                thread_alive.store(false, Ordering::Release);
            })
            .expect("failed to start the SDR worker thread");

        Self {
            stop,
            alive,
            thread: Some(thread),
        }
    }

    pub fn is_running(&self) -> bool {
        self.alive.load(Ordering::Acquire)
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

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

fn run_sdr(
    radar: &FlightTracker,
    stop: &AtomicBool,
    tracking_type: &'static TrackingType,
    mut samples: SampleReader,
) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    let sample_rate_hz = tracking_type
        .sample_rate_hz
        .ok_or_else(|| format!("{} has no sample rate configured", tracking_type.name))?;
    let frequency_hz = tracking_type
        .frequency_hz
        .ok_or_else(|| format!("{} has no frequency configured", tracking_type.name))?;
    let protocol = tracking_type
        .protocol()
        .ok_or_else(|| format!("{} is not available", tracking_type.name))?;

    debug!(
        target: "rtl_adsb::flight",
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

        samples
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
