use serde::Serialize;

use crate::flight::decoder::{DecodedAdsb, decode_adsb_frame, decode_mode_s_frame};

const ADSB_SAMPLE_RATE_HZ: u32 = 2_000_000;
const PREAMBLE_SAMPLES: usize = 16;
const MESSAGE_SAMPLES: usize = 240;
const SHORT_MESSAGE_SAMPLES: usize = 128;
const CANDIDATE_END_MARGIN: usize = 242;
const PREAMBLE_HIGH_INDICES: [usize; 4] = [0, 2, 7, 9];
const PREAMBLE_LOW_INDICES: [usize; 12] = [1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 15];

/// Envelope samples produced by the tuner, plus the rate they were sampled at.
pub struct Signal<'a> {
    pub envelope: &'a [f32],
    pub sample_rate_hz: u32,
}

/// The decoder side of a tracking format. Each concrete protocol owns the
/// knowledge of how to turn a signal into one or more aircraft updates.
pub trait FormatProtocol: Send + Sync {
    fn decode(&self, signal: &Signal<'_>) -> Vec<DecodedAdsb>;
}

/// The shared 1,090 MHz Mode S decoder. It accepts ADS-B DF17/DF18 extended
/// squitter and standard Mode S DF4/DF5/DF11/DF20/DF21 replies.
pub struct ModeS1090Protocol;

impl FormatProtocol for ModeS1090Protocol {
    fn decode(&self, signal: &Signal<'_>) -> Vec<DecodedAdsb> {
        if signal.sample_rate_hz != ADSB_SAMPLE_RATE_HZ {
            return Vec::new();
        }

        scan_1090_envelope(signal.envelope)
    }
}

static MODE_S_1090_PROTOCOL: ModeS1090Protocol = ModeS1090Protocol;

/// A tracking technology selectable by the receiver, together with its radio
/// tuning and protocol object.
#[derive(Clone, Copy, Serialize)]
pub struct TrackingType {
    pub id: &'static str,
    pub name: &'static str,
    pub formats: &'static str,
    pub how_it_works: &'static str,
    pub sends: &'static str,
    pub frequency_hz: Option<u64>,
    pub sample_rate_hz: Option<u32>,
    pub manual_gain_tenths_db: Option<u16>,
    pub available: bool,
    pub unavailable_reason: Option<&'static str>,
    #[serde(skip)]
    protocol: Option<&'static dyn FormatProtocol>,
}

impl TrackingType {
    pub fn protocol(&self) -> Option<&'static dyn FormatProtocol> {
        self.protocol
    }
}

impl std::fmt::Debug for TrackingType {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TrackingType")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("formats", &self.formats)
            .field("available", &self.available)
            .finish_non_exhaustive()
    }
}

pub static MODE_S_1090: TrackingType = TrackingType {
    id: "mode_s_1090",
    name: "1090 MHz",
    formats: "ADS-B DF17/DF18 · Mode S Standard DF4/DF5/DF11/DF20/DF21",
    how_it_works: "Shared receiver for ADS-B extended squitter and standard Mode S surveillance replies on 1,090 MHz. Standard replies add altitude and squawk but have no position.",
    sends: "ICAO address, callsign, altitude, position, groundspeed, track, squawk",
    frequency_hz: Some(1_090_000_000),
    sample_rate_hz: Some(ADSB_SAMPLE_RATE_HZ),
    manual_gain_tenths_db: Some(496),
    available: true,
    unavailable_reason: None,
    protocol: Some(&MODE_S_1090_PROTOCOL),
};

pub static MODE_S_STANDARD: TrackingType = TrackingType {
    id: "mode_s_standard",
    name: "Mode S (Standard)",
    formats: "DF4, DF5, DF11, DF20, DF21",
    how_it_works: "Replies to radar interrogations with altitude (DF4), squawk (DF5), identity (DF11) and Comm-B flight data (DF20/21). It has no GPS position.",
    sends: "ICAO address, altitude, squawk, Comm-B data",
    frequency_hz: Some(1_090_000_000),
    sample_rate_hz: Some(ADSB_SAMPLE_RATE_HZ),
    manual_gain_tenths_db: Some(496),
    available: true,
    unavailable_reason: None,
    protocol: Some(&MODE_S_1090_PROTOCOL),
};

pub static MLAT: TrackingType = TrackingType {
    id: "mlat",
    name: "MLAT (Multilateration)",
    formats: "DF4, DF5, DF11 (borrowed Mode S replies)",
    how_it_works: "Uses time-difference-of-arrival across multiple time-synchronised receivers to locate Mode S replies that carry no position.",
    sends: "Position estimate and ICAO address",
    frequency_hz: Some(1_090_000_000),
    sample_rate_hz: None,
    manual_gain_tenths_db: None,
    available: false,
    unavailable_reason: Some(
        "Requires multiple time-synchronised receivers; this single RTL-SDR has no time-difference-of-arrival data.",
    ),
    protocol: None,
};

pub static MODE_AC_LEGACY: TrackingType = TrackingType {
    id: "mode_ac_legacy",
    name: "Mode A/C (Legacy)",
    formats: "Mode A squawk, Mode C altitude (analog pulses)",
    how_it_works: "Legacy analog pulse replies to radar interrogations. Mode A carries a 4-digit squawk; Mode C carries altitude. There is no Mode S address or position.",
    sends: "Squawk (Mode A) and/or altitude (Mode C)",
    frequency_hz: Some(1_090_000_000),
    sample_rate_hz: Some(ADSB_SAMPLE_RATE_HZ),
    manual_gain_tenths_db: Some(496),
    available: false,
    unavailable_reason: Some("Legacy Mode A/C pulse decoding is not implemented yet."),
    protocol: None,
};

pub static UAT_978: TrackingType = TrackingType {
    id: "uat_978",
    name: "UAT (978 MHz)",
    formats: "UAT (Universal Access Transceiver)",
    how_it_works: "A separate ADS-B broadcast protocol on 978 MHz, used mainly by light aircraft in the United States.",
    sends: "ICAO address, callsign, altitude, position, groundspeed, track",
    frequency_hz: Some(978_000_000),
    sample_rate_hz: None,
    manual_gain_tenths_db: None,
    available: false,
    unavailable_reason: Some(
        "Requires a 978 MHz UAT-capable receiver and a separate protocol decoder; not implemented.",
    ),
    protocol: None,
};

pub static ALL_TRACKING_TYPES: [&TrackingType; 5] = [
    &MODE_S_1090,
    &MODE_S_STANDARD,
    &MLAT,
    &MODE_AC_LEGACY,
    &UAT_978,
];

pub fn default_tracking_type() -> &'static TrackingType {
    &MODE_S_1090
}

pub fn decode_signal(protocol: &dyn FormatProtocol, signal: &Signal<'_>) -> Vec<DecodedAdsb> {
    protocol.decode(signal)
}

fn scan_1090_envelope(magnitudes: &[f32]) -> Vec<DecodedAdsb> {
    let mut messages = Vec::new();
    if magnitudes.is_empty() {
        return messages;
    }

    let noise = median(magnitudes);
    let threshold = noise * 1.85;
    let candidate_end = magnitudes.len().saturating_sub(CANDIDATE_END_MARGIN);
    let mut sample_index = 1;

    while sample_index < candidate_end {
        if magnitudes[sample_index] <= threshold {
            sample_index += 1;
            continue;
        }

        let base_index = sample_index + 1;
        let mut decoded_step = None;

        for offset in [0_isize, -1, 1] {
            let position = base_index as isize + offset;
            let Ok(position) = usize::try_from(position) else {
                continue;
            };
            let Some(window) = magnitudes.get(position..position + PREAMBLE_SAMPLES) else {
                continue;
            };

            let high = PREAMBLE_HIGH_INDICES
                .iter()
                .map(|index| window[*index])
                .sum::<f32>()
                / PREAMBLE_HIGH_INDICES.len() as f32;
            let low = PREAMBLE_LOW_INDICES
                .iter()
                .map(|index| window[*index])
                .sum::<f32>()
                / PREAMBLE_LOW_INDICES.len() as f32;

            if high <= low * 1.35 {
                continue;
            }

            let Some(message_samples) =
                magnitudes.get(position + PREAMBLE_SAMPLES..position + MESSAGE_SAMPLES)
            else {
                continue;
            };

            let mut frame_bits = 0_u128;
            let (pairs, _) = message_samples.as_chunks::<2>();
            for pair in pairs {
                frame_bits = (frame_bits << 1) | u128::from(pair[0] > pair[1]);
            }

            let df = (frame_bits >> 107) as u8;
            let is_long = df & 0x10 != 0;
            let decoded = if is_long {
                decode_adsb_frame(frame_bits).or_else(|| decode_mode_s_frame(frame_bits, 112))
            } else {
                decode_mode_s_frame(frame_bits >> 56, 56)
            };

            if let Some(decoded) = decoded {
                messages.push(decoded);
                decoded_step = Some(if is_long {
                    MESSAGE_SAMPLES
                } else {
                    SHORT_MESSAGE_SAMPLES
                });
                break;
            }
        }

        sample_index += decoded_step.unwrap_or(1);
    }

    messages
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    let middle = sorted.len() / 2;
    sorted.select_nth_unstable_by(middle, f32::total_cmp);

    if sorted.len() % 2 == 1 {
        sorted[middle]
    } else {
        let upper = sorted[middle];
        let lower = sorted[..middle]
            .iter()
            .copied()
            .fold(f32::NEG_INFINITY, f32::max);
        (lower + upper) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_median_for_odd_and_even_lengths() {
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
    }

    #[test]
    fn registry_marks_the_implemented_1090_protocols_as_available() {
        assert_eq!(ALL_TRACKING_TYPES.len(), 5);
        assert_eq!(
            ALL_TRACKING_TYPES
                .iter()
                .filter(|tracking| tracking.available)
                .count(),
            2
        );
        assert!(MODE_S_1090.protocol().is_some());
        assert!(MODE_S_STANDARD.protocol().is_some());
        assert_eq!(MODE_S_1090.frequency_hz, Some(1_090_000_000));
        assert!(MODE_AC_LEGACY.protocol().is_none());
    }

    #[test]
    fn protocol_decodes_a_message_through_the_injected_signal() {
        let magnitudes = envelope_for_frame(
            u128::from_str_radix("8D4840D6202CC371C32CE0576098", 16).unwrap(),
            112,
        );

        let signal = Signal {
            envelope: &magnitudes,
            sample_rate_hz: ADSB_SAMPLE_RATE_HZ,
        };
        let messages = decode_signal(MODE_S_1090.protocol().unwrap(), &signal);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].icao, "4840D6");
        assert_eq!(messages[0].callsign.as_deref(), Some("KLM1023"));
    }

    #[test]
    fn protocol_decodes_a_short_mode_s_identity_reply() {
        let magnitudes =
            envelope_for_frame(u128::from_str_radix("2A00516D492B80", 16).unwrap(), 56);
        let signal = Signal {
            envelope: &magnitudes,
            sample_rate_hz: ADSB_SAMPLE_RATE_HZ,
        };
        let messages = decode_signal(MODE_S_1090.protocol().unwrap(), &signal);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].icao, "510AF9");
        assert_eq!(messages[0].squawk.as_deref(), Some("0356"));
    }

    #[test]
    fn protocol_decodes_a_long_mode_s_comm_b_reply() {
        let magnitudes = envelope_for_frame(
            u128::from_str_radix("A0001838201584F23468207CDFA5", 16).unwrap(),
            112,
        );
        let signal = Signal {
            envelope: &magnitudes,
            sample_rate_hz: ADSB_SAMPLE_RATE_HZ,
        };
        let messages = decode_signal(MODE_S_1090.protocol().unwrap(), &signal);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].icao, "40655A");
        assert_eq!(messages[0].altitude, Some(38000));
        assert_eq!(messages[0].callsign.as_deref(), Some("EXS2MF"));
    }

    fn envelope_for_frame(message: u128, bit_len: usize) -> Vec<f32> {
        let mut magnitudes = vec![0.01_f32; 4096];
        let message_start = 1000;
        for index in PREAMBLE_HIGH_INDICES {
            magnitudes[message_start + index] = 1.0;
        }
        for index in PREAMBLE_LOW_INDICES {
            magnitudes[message_start + index] = 0.1;
        }
        for bit_index in 0..bit_len {
            let bit_set = (message >> (bit_len - 1 - bit_index)) & 1 == 1;
            let sample_start = message_start + PREAMBLE_SAMPLES + bit_index * 2;
            magnitudes[sample_start] = if bit_set { 1.0 } else { 0.1 };
            magnitudes[sample_start + 1] = if bit_set { 0.1 } else { 1.0 };
        }
        magnitudes
    }
}
