//! Shared IQ normalisation and FFT analysis utilities.

use std::{f32::consts::TAU, sync::Arc};

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

pub(crate) const FFT_SIZE: usize = 4_096;
pub(crate) const SPECTRUM_BIN_COUNT: usize = 1_024;

pub(crate) fn normalise_iq(raw: &[u8]) -> Vec<Complex32> {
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

pub(crate) struct SpectrumAnalyser {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    window_sum: f32,
    buffer: Vec<Complex32>,
}

impl SpectrumAnalyser {
    pub(crate) fn new() -> Self {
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

    pub(crate) fn analyse_bins(&mut self, iq: &[Complex32]) -> Vec<f32> {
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

        bins
    }
}
