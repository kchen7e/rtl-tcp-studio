use std::{collections::HashMap, sync::OnceLock};

use rs1090::decode::{
    ControlFieldType, DF, InterrogatorIdentifier, Message,
    adsb::ME,
    bds::{bds09::AirborneVelocitySubType, bds20::AircraftIdentification},
    cpr::airborne_position_with_reference,
    crc::modes_checksum,
};

use crate::flight::model::{REFERENCE_LAT, REFERENCE_LON};

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedAdsb {
    pub icao: String,
    pub callsign: Option<String>,
    pub altitude: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub groundspeed: Option<i32>,
    pub track: Option<f64>,
    pub squawk: Option<String>,
    /// Whether the ICAO address was protected by a real CRC. Mode S address/
    /// parity replies (DF4/5/20/21) only derive a candidate address from CRC
    /// and must not create a new aircraft by themselves.
    pub address_verified: bool,
}

impl DecodedAdsb {
    fn new(icao: String) -> Self {
        Self {
            icao,
            callsign: None,
            altitude: None,
            latitude: None,
            longitude: None,
            groundspeed: None,
            track: None,
            squawk: None,
            address_verified: false,
        }
    }
}

/// Decodes a 112-bit DF17/DF18 Extended Squitter frame, first repairing a
/// single-bit CRC error if possible.
pub fn decode_adsb_frame(frame_bits: u128) -> Option<DecodedAdsb> {
    let repaired = repair_frame(frame_bits)?;
    let frame = frame_bytes(repaired);

    let message = Message::try_from(frame.as_slice()).ok()?;
    let (icao, message_element) = match &message.df {
        DF::ExtendedSquitterADSB(adsb) => (adsb.icao24.0, &adsb.message),
        DF::ExtendedSquitterTisB { cf, .. } => {
            if cf.imf == Some(true) || matches!(cf.field_type, ControlFieldType::TISB_COARSE) {
                return None;
            }
            (cf.aa.0, &cf.me)
        }
        _ => return None,
    };

    let mut decoded = DecodedAdsb::new(format!("{icao:06X}"));
    decoded.address_verified = true;

    match message_element {
        ME::BDS05 { inner, .. } => {
            decoded.altitude = inner.alt;
            if let Some(position) =
                airborne_position_with_reference(inner, REFERENCE_LAT, REFERENCE_LON)
            {
                decoded.latitude = Some(position.latitude);
                decoded.longitude = Some(position.longitude);
            }
        }
        ME::BDS06 { inner, .. } => {
            decoded.groundspeed = inner.groundspeed.map(round_speed);
            decoded.track = inner.track.map(round_one_decimal);
        }
        ME::BDS08 { inner, .. } => {
            let callsign = inner.callsign.trim();
            if !callsign.is_empty()
                && callsign
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == ' ')
            {
                decoded.callsign = Some(callsign.to_owned());
            }
        }
        ME::BDS09(velocity) => {
            if let AirborneVelocitySubType::GroundSpeedDecoding(ground_speed) = &velocity.velocity {
                decoded.groundspeed = ground_speed.groundspeed.map(round_speed);
                decoded.track = ground_speed.track.map(round_one_decimal);
            }
        }
        _ => {}
    }

    Some(decoded)
}

/// Decodes the standard Mode S replies: DF4/DF5 (short) and DF20/DF21 (long).
/// These contain no position, but can add altitude, squawk and Comm-B
/// identification to an aircraft already tracked by ADS-B.
pub fn decode_mode_s_frame(frame_bits: u128, bit_len: usize) -> Option<DecodedAdsb> {
    if !matches!(bit_len, 56 | 112) {
        return None;
    }
    let bytes = frame_bits.to_be_bytes();
    let frame = &bytes[16 - bit_len / 8..];
    let message = Message::try_from(frame).ok()?;

    let decoded = match &message.df {
        DF::SurveillanceAltitudeReply { ac, ap, .. } => {
            let mut decoded = DecodedAdsb::new(format!("{:06X}", ap.0));
            decoded.altitude = ac.0;
            decoded
        }
        DF::SurveillanceIdentityReply { id, ap, .. } => {
            let mut decoded = DecodedAdsb::new(format!("{:06X}", ap.0));
            decoded.squawk = Some(id.to_string());
            decoded
        }
        DF::AllCallReply {
            icao, interrogator, ..
        } => {
            if matches!(
                interrogator,
                Some(InterrogatorIdentifier::Invalid(_) | InterrogatorIdentifier::InvalidSI0)
            ) {
                return None;
            }
            let mut decoded = DecodedAdsb::new(format!("{:06X}", icao.0));
            decoded.address_verified = true;
            decoded
        }
        DF::CommBAltitudeReply { ac, ap, bds, .. } => {
            let mut decoded = DecodedAdsb::new(format!("{:06X}", ap.0));
            decoded.altitude = ac.0;
            apply_comm_b_callsign(&mut decoded, bds.bds20.as_ref());
            decoded
        }
        DF::CommBIdentityReply { id, ap, bds, .. } => {
            let mut decoded = DecodedAdsb::new(format!("{:06X}", ap.0));
            decoded.squawk = Some(id.to_string());
            apply_comm_b_callsign(&mut decoded, bds.bds20.as_ref());
            decoded
        }
        _ => return None,
    };

    if decoded.icao == "000000" {
        return None;
    }
    Some(decoded)
}

fn apply_comm_b_callsign(
    decoded: &mut DecodedAdsb,
    identification: Option<&AircraftIdentification>,
) {
    let Some(callsign) =
        identification.and_then(|identification| identification.callsign.as_deref())
    else {
        return;
    };
    let callsign = callsign.trim();
    if !callsign.is_empty()
        && callsign
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == ' ')
    {
        decoded.callsign = Some(callsign.to_owned());
    }
}

pub fn repair_frame(frame_bits: u128) -> Option<u128> {
    let frame = frame_bytes(frame_bits);
    let remainder = modes_checksum(&frame, 112).ok()?;

    if remainder == 0 {
        return Some(frame_bits);
    }

    let bit_position = *single_bit_syndromes().get(&remainder)?;
    Some(frame_bits ^ (1_u128 << (111 - bit_position)))
}

fn frame_bytes(frame_bits: u128) -> [u8; 14] {
    let bytes = frame_bits.to_be_bytes();
    let mut frame = [0_u8; 14];
    frame.copy_from_slice(&bytes[2..]);
    frame
}

fn single_bit_syndromes() -> &'static HashMap<u32, usize> {
    static SYNDROMES: OnceLock<HashMap<u32, usize>> = OnceLock::new();

    SYNDROMES.get_or_init(|| {
        let mut table = HashMap::with_capacity(112);
        for bit_position in 0..112 {
            let test_frame = 1_u128 << (111 - bit_position);
            let frame = frame_bytes(test_frame);
            if let Ok(syndrome) = modes_checksum(&frame, 112) {
                table.insert(syndrome, bit_position);
            }
        }
        table
    })
}

fn round_speed(speed: f64) -> i32 {
    speed.round() as i32
}

fn round_one_decimal(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(hex: &str) -> u128 {
        u128::from_str_radix(hex, 16).expect("test frame should be valid hex")
    }

    #[test]
    fn decodes_identification_message() {
        let decoded = decode_adsb_frame(bits("8D4840D6202CC371C32CE0576098"))
            .expect("identification message should decode");

        assert_eq!(decoded.icao, "4840D6");
        assert_eq!(decoded.callsign.as_deref(), Some("KLM1023"));
        assert_eq!(decoded.altitude, None);
    }

    #[test]
    fn decodes_airborne_position_with_reference() {
        let decoded = decode_adsb_frame(bits("8D40621D58C382D690C8AC2863A7"))
            .expect("position message should decode");

        assert_eq!(decoded.icao, "40621D");
        assert_eq!(decoded.altitude, Some(38000));
        assert!((decoded.latitude.unwrap() - -25.7427978515625).abs() < 1e-9);
        assert!((decoded.longitude.unwrap() - 155.94624837239584).abs() < 1e-9);
    }

    #[test]
    fn decodes_ground_speed_and_track() {
        let decoded = decode_adsb_frame(bits("8D485020994409940838175B284F"))
            .expect("velocity message should decode");

        assert_eq!(decoded.icao, "485020");
        assert_eq!(decoded.groundspeed, Some(159));
        assert_eq!(decoded.track, Some(182.9));
    }

    #[test]
    fn decodes_a_df18_non_transponder_identification_message() {
        let decoded = decode_adsb_frame(bits("9038a080120d3060d2082022a465"))
            .expect("DF18 identification message should decode");

        assert_eq!(decoded.icao, "38A080");
        assert_eq!(decoded.callsign.as_deref(), Some("CSA4"));
        assert_eq!(decoded.altitude, None);
    }

    #[test]
    fn decodes_mode_s_altitude_and_identity_replies() {
        let altitude = decode_mode_s_frame(bits("2000171806A983"), 56)
            .expect("DF4 altitude reply should decode");
        assert_eq!(altitude.icao, "4CA7E8");
        assert_eq!(altitude.altitude, Some(36000));
        assert!(!altitude.address_verified);

        let identity = decode_mode_s_frame(bits("2A00516D492B80"), 56)
            .expect("DF5 identity reply should decode");
        assert_eq!(identity.icao, "510AF9");
        assert_eq!(identity.squawk.as_deref(), Some("0356"));
    }

    #[test]
    fn decodes_mode_s_all_call_and_comm_b_identification() {
        let all_call = decode_mode_s_frame(bits("5D48AE83EB46B7"), 56)
            .expect("DF11 all-call reply should decode");
        assert_eq!(all_call.icao, "48AE83");
        assert_eq!(all_call.callsign, None);
        assert!(all_call.address_verified);

        let comm_b = decode_mode_s_frame(bits("A0001838201584F23468207CDFA5"), 112)
            .expect("DF20 Comm-B altitude reply should decode");
        assert_eq!(comm_b.icao, "40655A");
        assert_eq!(comm_b.altitude, Some(38000));
        assert_eq!(comm_b.callsign.as_deref(), Some("EXS2MF"));
    }

    #[test]
    fn repairs_every_single_bit_error() {
        let original = bits("8D4840D6202CC371C32CE0576098");

        for bit_position in 0..112 {
            let corrupted = original ^ (1_u128 << (111 - bit_position));
            assert_eq!(
                repair_frame(corrupted),
                Some(original),
                "bit {bit_position} should be repairable"
            );
        }
    }

    #[test]
    fn rejects_an_unrepairable_frame() {
        let corrupted = bits("8D4840D6202CC371C32CE0576098") ^ (1_u128 << 80) ^ (1_u128 << 40);
        assert_eq!(repair_frame(corrupted), None);
    }
}
