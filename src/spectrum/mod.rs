//! RF spectrum feature: its own receiver preset.
//!
//! Spectrum uses the shared radio receiver pipeline for IQ and FFT processing,
//! but owns the initial frequency and modulation it starts with.

use crate::radio::{Modulation, RadioConfig};

pub const DEFAULT_CONFIG: RadioConfig = RadioConfig {
    frequency_hz: 433_920_000,
    modulation: Modulation::Am,
};
