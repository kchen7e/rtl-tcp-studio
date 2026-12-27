use std::{
    io::Read,
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use num_complex::Complex;

use crate::{
    hardware::rtl_tcp,
    maritime::{
        decoder::AisDecoder,
        model::{AIS_CENTRE_FREQUENCY_HZ, AIS_SAMPLE_RATE_HZ},
        tracker::{VesselTracker, unix_seconds},
    },
};

const READ_CHUNK_BYTES: usize = 262_144;
const SAMPLE_COUNT: usize = READ_CHUNK_BYTES / 2;

pub struct WorkerGuard {
    stop: Arc<AtomicBool>,
    connection: Arc<Mutex<Option<TcpStream>>>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerGuard {
    pub fn start(tracker: VesselTracker, rtl_supervisor: rtl_tcp::RtlTcpSupervisor) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let connection = Arc::new(Mutex::new(None));

        let thread_stop = Arc::clone(&stop);
        let thread_connection = Arc::clone(&connection);
        let thread = thread::Builder::new()
            .name("maritime-worker".to_owned())
            .spawn(move || {
                if let Err(error) =
                    run_maritime_worker(&tracker, &thread_stop, &thread_connection, &rtl_supervisor)
                    && !thread_stop.load(Ordering::Relaxed)
                {
                    eprintln!("Maritime worker stopped: {error}");
                }
            })
            .expect("failed to start the maritime worker thread");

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

fn run_maritime_worker(
    tracker: &VesselTracker,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
    rtl_supervisor: &rtl_tcp::RtlTcpSupervisor,
) -> Result<(), String> {
    (|| {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        rtl_supervisor.ensure_started()?;
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        receive_samples(tracker, stop, connection)
    })()
}

fn receive_samples(
    tracker: &VesselTracker,
    stop: &AtomicBool,
    connection: &Mutex<Option<TcpStream>>,
) -> Result<(), String> {
    let mut stream = rtl_tcp::connect()?;
    rtl_tcp::set_sample_rate(&mut stream, AIS_SAMPLE_RATE_HZ)?;
    rtl_tcp::set_tuner_gain(&mut stream, None)?;
    rtl_tcp::set_frequency(&mut stream, AIS_CENTRE_FREQUENCY_HZ as u32)?;

    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }

    let shared_stream = stream
        .try_clone()
        .map_err(|error| format!("could not clone the rtl_tcp stream: {error}"))?;
    *connection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(shared_stream);

    let mut decoder = AisDecoder::new()?;
    println!("⚓ Maritime AIS receiver active at 162.000 MHz (channels A and B)");

    let mut raw = vec![0_u8; READ_CHUNK_BYTES];
    let mut iq = Vec::with_capacity(SAMPLE_COUNT);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        stream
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
