//! Analog radio feature: configuration, state, DSP and worker.

mod dsp;
pub mod model;
mod state;
mod worker;

pub use model::*;
pub use state::RadioState;
pub use worker::RadioWorkerGuard;

pub const DEFAULT_CONFIG: RadioConfig = RadioConfig {
    frequency_hz: 90_900_000,
    modulation: Modulation::Wfm,
};

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use rustfft::num_complex::Complex32;

    use super::dsp::*;
    use super::*;
    use nnnoiseless::DenoiseState;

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
