//! RF spectrum feature: configuration, state, FFT worker and spectrum frames.

mod model;
mod state;
mod worker;

pub use model::*;
pub use state::SpectrumState;
pub use worker::SpectrumWorkerGuard;

pub const SAMPLE_RATE_HZ: u32 = 1_200_000;
pub const DEFAULT_CONFIG: SpectrumConfig = SpectrumConfig {
    frequency_hz: 433_920_000,
};
pub const DEFAULT_SETTINGS: SpectrumSettings = SpectrumSettings {
    gain_tenths_db: None,
};

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use rustfft::num_complex::Complex32;

    use crate::dsp::{FFT_SIZE, SPECTRUM_BIN_COUNT, SpectrumAnalyser};

    use super::*;

    #[test]
    fn spectrum_finds_a_tone_in_the_expected_bin() {
        let tone_hz = 100_000.0_f32;
        let iq: Vec<Complex32> = (0..FFT_SIZE)
            .map(|index| {
                let phase = TAU * tone_hz * index as f32 / SAMPLE_RATE_HZ as f32;
                Complex32::new(phase.cos() * 0.5, phase.sin() * 0.5)
            })
            .collect();

        let mut analyser = SpectrumAnalyser::new();
        let bins = analyser.analyse_bins(&iq);
        let peak = bins
            .iter()
            .enumerate()
            .max_by(|(_, left), (_, right)| left.total_cmp(right))
            .map(|(index, _)| index)
            .unwrap();

        let expected = (((tone_hz / SAMPLE_RATE_HZ as f32) * FFT_SIZE as f32).round() as usize)
            .saturating_add(FFT_SIZE / 2)
            / (FFT_SIZE / SPECTRUM_BIN_COUNT);
        assert!(peak.abs_diff(expected) <= 1);
        assert_eq!(bins.len(), SPECTRUM_BIN_COUNT);
    }

    #[test]
    fn validates_spectrum_tuning_and_gain() {
        assert!(
            validate_spectrum_config(&SpectrumConfig {
                frequency_hz: 433_920_000,
            })
            .is_ok()
        );
        assert!(validate_spectrum_config(&SpectrumConfig { frequency_hz: 10 }).is_err());
        assert!(
            validate_spectrum_settings(&SpectrumSettings {
                gain_tenths_db: Some(496),
            })
            .is_ok()
        );
        assert!(
            validate_spectrum_settings(&SpectrumSettings {
                gain_tenths_db: Some(10),
            })
            .is_err()
        );
    }
}
