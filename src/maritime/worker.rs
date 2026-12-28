use std::{
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use num_complex::Complex;
use tracing::debug;

use crate::{
    hardware::rtl_tcp::{SampleReader, SampleStream},
    maritime::{
        decoder::AisDecoder,
        tracker::{VesselTracker, unix_seconds},
    },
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
        tracker: VesselTracker,
        samples: SampleStream,
        reporter: ReceiverIssueReporter,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));

        let thread_stop = Arc::clone(&stop);
        let thread_alive = Arc::clone(&alive);
        let thread = thread::Builder::new()
            .name("maritime-worker".to_owned())
            .spawn(move || {
                let reader = samples.into_reader(Arc::clone(&thread_stop));
                if let Err(error) = run_maritime_worker(&tracker, &thread_stop, reader)
                    && !thread_stop.load(Ordering::Relaxed)
                {
                    reporter.error("maritime-worker", error);
                }
                thread_alive.store(false, Ordering::Release);
            })
            .expect("failed to start the maritime worker thread");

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

fn run_maritime_worker(
    tracker: &VesselTracker,
    stop: &AtomicBool,
    mut samples: SampleReader,
) -> Result<(), String> {
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }

    let mut decoder = AisDecoder::new()?;
    debug!(
        target: "rtl_adsb::maritime",
        "⚓ Maritime AIS receiver active at 162.000 MHz (channels A and B)"
    );

    let mut raw = vec![0_u8; READ_CHUNK_BYTES];
    let mut iq = Vec::with_capacity(SAMPLE_COUNT);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        samples
            .read_exact(&mut raw)
            .map_err(|error| format!("could not read IQ samples: {error}"))?;

        convert_iq(&raw, &mut iq);
        let updates = decoder.process(&iq);
        let now = unix_seconds();
        for update in updates {
            tracker.record(update, now);
        }
        tracker.prune_old_vessels();
    }

    Ok(())
}

fn convert_iq(raw: &[u8], out: &mut Vec<Complex<f32>>) {
    out.clear();
    out.reserve(SAMPLE_COUNT);

    let (pairs, _) = raw.as_chunks::<2>();
    for pair in pairs {
        let in_phase = (f32::from(pair[0]) - 127.5) / 127.5;
        let quadrature = (f32::from(pair[1]) - 127.5) / 127.5;
        out.push(Complex::new(in_phase, quadrature));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_interleaved_unsigned_iq_into_complex_samples() {
        let raw = [127_u8, 127, 255, 127, 0, 127, 127, 255];
        let mut samples = Vec::new();
        convert_iq(&raw, &mut samples);

        assert_eq!(samples.len(), 4);
        assert!(samples[0].re.abs() < 0.01 && samples[0].im.abs() < 0.01);
        assert!((samples[1].re - 1.0).abs() < 0.01);
        assert!((samples[2].re + 1.0).abs() < 0.01);
        assert!((samples[3].im - 1.0).abs() < 0.01);
    }
}
