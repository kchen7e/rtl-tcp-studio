use std::{f32::consts::TAU, sync::Arc};

use nnnoiseless::DenoiseState;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::model::{AUDIO_SAMPLE_RATE, Modulation, RADIO_SAMPLE_RATE, SpectrumFrame};

pub(super) const DECIMATION: usize = (RADIO_SAMPLE_RATE / AUDIO_SAMPLE_RATE) as usize;
pub(super) const FFT_SIZE: usize = 4_096;
pub(super) const SPECTRUM_BIN_COUNT: usize = 1_024;
pub(super) const FILTER_TAPS: usize = 513;

pub(super) fn normalise_iq(raw: &[u8]) -> Vec<Complex32> {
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

pub(super) struct Deemphasis {
    alpha: f32,
    state: f32,
}

impl Deemphasis {
    pub(super) fn new(modulation: Modulation, microseconds: Option<u16>) -> Option<Self> {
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

    pub(super) fn process(&mut self, samples: &mut [f32]) {
        for sample in samples {
            self.state += self.alpha * (*sample - self.state);
            *sample = self.state;
        }
    }
}

pub(super) struct VoiceDenoiser {
    state: Box<DenoiseState<'static>>,
    pending: Vec<f32>,
    drop_first_frame: bool,
}

impl VoiceDenoiser {
    pub(super) fn new() -> Self {
        Self {
            state: DenoiseState::new(),
            pending: Vec::new(),
            drop_first_frame: true,
        }
    }

    pub(super) fn process(&mut self, samples: &[f32]) -> Vec<f32> {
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

pub(super) fn channel_snr_db(frame: &SpectrumFrame, modulation: Modulation) -> f32 {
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

pub(super) struct Demodulator {
    mode: Modulation,
    previous: Complex32,
    phase: f32,
    am_dc: f32,
    pm_integrator: f32,
    pm_dc: f32,
}

impl Demodulator {
    pub(super) fn new(mode: Modulation) -> Self {
        Self {
            mode,
            previous: Complex32::default(),
            phase: 0.0,
            am_dc: 0.0,
            pm_integrator: 0.0,
            pm_dc: 0.0,
        }
    }

    pub(super) fn demodulate(&mut self, iq: &[Complex32], out: &mut Vec<f32>) {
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

pub(super) struct Decimator {
    taps: Vec<f32>,
    history: Vec<f32>,
    cursor: usize,
    phase: usize,
}

impl Decimator {
    pub(super) fn new(cutoff_hz: f32) -> Self {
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

    pub(super) fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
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

pub(super) struct SpectrumAnalyser {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    window_sum: f32,
    buffer: Vec<Complex32>,
}

impl SpectrumAnalyser {
    pub(super) fn new() -> Self {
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

    pub(super) fn analyse(&mut self, iq: &[Complex32], centre_hz: u64) -> SpectrumFrame {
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

pub(super) fn pcm16_le(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let value = sample.clamp(-1.0, 1.0);
        let encoded = (value * f32::from(i16::MAX)).round() as i16;
        bytes.extend_from_slice(&encoded.to_le_bytes());
    }
    bytes
}
