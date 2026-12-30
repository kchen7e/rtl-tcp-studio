use serde::{Deserialize, Serialize};

use crate::radio::{MAX_FREQUENCY_HZ, MIN_FREQUENCY_HZ, TUNER_GAIN_TENTHS_DB};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectrumConfig {
    pub frequency_hz: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectrumSettings {
    #[serde(default)]
    pub gain_tenths_db: Option<u16>,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct SpectrumModuleState {
    pub config: SpectrumConfig,
    pub settings: SpectrumSettings,
}

pub fn validate_spectrum_config(config: &SpectrumConfig) -> Result<(), String> {
    if !(MIN_FREQUENCY_HZ..=MAX_FREQUENCY_HZ).contains(&config.frequency_hz) {
        return Err(format!(
            "frequency must be between {MIN_FREQUENCY_HZ} and {MAX_FREQUENCY_HZ} Hz"
        ));
    }
    Ok(())
}

pub fn validate_spectrum_settings(settings: &SpectrumSettings) -> Result<(), String> {
    if let Some(gain) = settings.gain_tenths_db
        && !TUNER_GAIN_TENTHS_DB.contains(&gain)
    {
        return Err("gain is not one of the supported tuner gain steps".to_owned());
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
