use serde::{Deserialize, Serialize};

pub const RADIO_SAMPLE_RATE: u32 = 1_200_000;
pub const AUDIO_SAMPLE_RATE: u32 = 48_000;
pub const MIN_FREQUENCY_HZ: u64 = 500_000;
pub const MAX_FREQUENCY_HZ: u64 = 1_766_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Modulation {
    Wfm,
    Nfm,
    Am,
    Usb,
    Lsb,
    Cw,
    Pm,
}

impl Modulation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Wfm => "WFM",
            Self::Nfm => "NFM",
            Self::Am => "AM",
            Self::Usb => "USB",
            Self::Lsb => "LSB",
            Self::Cw => "CW",
            Self::Pm => "PM",
        }
    }

    pub(super) fn cutoff_hz(self) -> f32 {
        match self {
            Self::Wfm => 15_000.0,
            Self::Nfm | Self::Pm => 7_000.0,
            Self::Am => 5_000.0,
            Self::Usb | Self::Lsb => 3_000.0,
            Self::Cw => 650.0,
        }
    }

    pub(super) fn rf_bandwidth_hz(self) -> f32 {
        match self {
            Self::Wfm => 180_000.0,
            Self::Nfm | Self::Pm => 12_500.0,
            Self::Am => 10_000.0,
            Self::Usb | Self::Lsb => 4_000.0,
            Self::Cw => 1_000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioConfig {
    pub frequency_hz: u64,
    pub modulation: Modulation,
}

impl Default for RadioConfig {
    fn default() -> Self {
        Self {
            frequency_hz: 90_900_000,
            modulation: Modulation::Wfm,
        }
    }
}

impl RadioConfig {
    pub fn spectrum_default() -> Self {
        Self {
            frequency_hz: 433_920_000,
            modulation: Modulation::Am,
        }
    }
}

pub const TUNER_GAIN_TENTHS_DB: [u16; 29] = [
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372,
    386, 402, 421, 434, 439, 445, 480, 496,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadioSettings {
    #[serde(default)]
    pub gain_tenths_db: Option<u16>,
    #[serde(default)]
    pub squelch_db: Option<u8>,
    #[serde(default)]
    pub bandwidth_hz: Option<u32>,
    #[serde(default)]
    pub deemphasis_us: Option<u16>,
    #[serde(default)]
    pub noise_suppression: bool,
}

impl Default for RadioSettings {
    fn default() -> Self {
        Self {
            gain_tenths_db: None,
            squelch_db: None,
            bandwidth_hz: None,
            deemphasis_us: Some(50),
            noise_suppression: false,
        }
    }
}

pub fn validate_radio_settings(
    settings: &RadioSettings,
    modulation: Modulation,
) -> Result<(), String> {
    if let Some(gain) = settings.gain_tenths_db
        && !TUNER_GAIN_TENTHS_DB.contains(&gain)
    {
        return Err("gain is not one of the supported tuner gain steps".to_owned());
    }
    if let Some(squelch) = settings.squelch_db
        && squelch > 30
    {
        return Err("squelch threshold must be between 0 and 30 dB".to_owned());
    }
    if let Some(bandwidth) = settings.bandwidth_hz {
        let maximum = modulation.cutoff_hz() as u32;
        if !(200..=maximum).contains(&bandwidth) {
            return Err(format!(
                "bandwidth for {} must be between 200 and {maximum} Hz",
                modulation.label()
            ));
        }
    }
    if let Some(deemphasis) = settings.deemphasis_us
        && !matches!(deemphasis, 50 | 75)
    {
        return Err("de-emphasis must be 50 or 75 microseconds".to_owned());
    }
    if settings.noise_suppression && modulation == Modulation::Wfm {
        return Err("voice noise suppression is not available for WFM".to_owned());
    }
    Ok(())
}

pub fn validate_radio_config(config: &RadioConfig) -> Result<(), String> {
    if !(MIN_FREQUENCY_HZ..=MAX_FREQUENCY_HZ).contains(&config.frequency_hz) {
        return Err(format!(
            "frequency must be between {MIN_FREQUENCY_HZ} and {MAX_FREQUENCY_HZ} Hz"
        ));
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
