use ais::{
    AisFragments, AisParser,
    messages::{
        AisMessage, aid_to_navigation_report::NavaidType, position_report::NavigationStatus,
        static_data_report::MessagePart, types::ShipType,
    },
};
use num_complex::Complex;
use xng_mode_ais::AisChannelDecoder;

use crate::maritime::model::{
    AIS_CHANNEL_A_HZ, AIS_CHANNEL_B_HZ, AIS_CHANNEL_OFFSET_HZ, AIS_SAMPLE_RATE_HZ, ContactKind,
    VesselUpdate,
};

struct ChannelDecoder {
    physical: AisChannelDecoder,
    parser: AisParser,
}

/// Decodes both AIS VHF channels from one wideband IQ stream. Each channel has
/// its own NMEA parser because multi-fragment messages can interleave.
pub struct AisDecoder {
    channels: [ChannelDecoder; 2],
}

impl AisDecoder {
    pub fn new() -> Result<Self, String> {
        let sample_rate = f64::from(AIS_SAMPLE_RATE_HZ);
        let channel_a =
            AisChannelDecoder::new(sample_rate, -AIS_CHANNEL_OFFSET_HZ, AIS_CHANNEL_A_HZ)
                .map_err(|error| format!("could not create the AIS channel A decoder: {error}"))?;
        let channel_b =
            AisChannelDecoder::new(sample_rate, AIS_CHANNEL_OFFSET_HZ, AIS_CHANNEL_B_HZ)
                .map_err(|error| format!("could not create the AIS channel B decoder: {error}"))?;

        Ok(Self {
            channels: [
                ChannelDecoder {
                    physical: channel_a,
                    parser: AisParser::new(),
                },
                ChannelDecoder {
                    physical: channel_b,
                    parser: AisParser::new(),
                },
            ],
        })
    }

    pub fn process(&mut self, iq: &[Complex<f32>]) -> Vec<VesselUpdate> {
        let mut updates = Vec::new();
        for channel in &mut self.channels {
            for (_frame, sentences) in channel.physical.process(iq) {
                for sentence in sentences {
                    if let Some(update) = process_sentence(&mut channel.parser, &sentence) {
                        updates.push(update);
                    }
                }
            }
        }
        updates
    }
}

fn process_sentence(parser: &mut AisParser, sentence: &str) -> Option<VesselUpdate> {
    let sentence = sentence.trim();
    if sentence.is_empty() {
        return None;
    }

    let parsed = parser.parse(sentence.as_bytes(), true).ok()?;
    let AisFragments::Complete(sentence) = parsed else {
        return None;
    };
    sentence.message.and_then(update_from_message)
}

fn update_from_message(message: AisMessage) -> Option<VesselUpdate> {
    match message {
        AisMessage::PositionReport(report) => {
            let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
            update.navigation_status = report
                .navigation_status
                .map(navigation_status_label)
                .map(str::to_owned);
            update.speed_over_ground_knots = speed_knots(report.speed_over_ground);
            update.course_over_ground_degrees = course_degrees(report.course_over_ground);
            update.heading_degrees = heading_degrees(report.true_heading);
            let (latitude, longitude) = position(report.latitude, report.longitude);
            update.latitude = latitude;
            update.longitude = longitude;
            Some(update)
        }
        AisMessage::StaticAndVoyageRelatedData(report) => {
            let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
            update.name = clean_text(&report.vessel_name);
            update.callsign = clean_text(&report.callsign);
            update.imo_number = (report.imo_number > 0).then_some(report.imo_number);
            update.destination = clean_text(&report.destination);
            update.ship_type = report.ship_type.map(ship_type_label).map(str::to_owned);
            let (length, beam) = dimensions(
                report.dimension_to_bow,
                report.dimension_to_stern,
                report.dimension_to_port,
                report.dimension_to_starboard,
            );
            update.length_metres = length;
            update.beam_metres = beam;
            Some(update)
        }
        AisMessage::StandardClassBPositionReport(report) => {
            let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
            update.speed_over_ground_knots = speed_knots(report.speed_over_ground);
            update.course_over_ground_degrees = course_degrees(report.course_over_ground);
            update.heading_degrees = heading_degrees(report.true_heading);
            let (latitude, longitude) = position(report.latitude, report.longitude);
            update.latitude = latitude;
            update.longitude = longitude;
            Some(update)
        }
        AisMessage::ExtendedClassBPositionReport(report) => {
            let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
            update.name = clean_text(&report.name);
            update.ship_type = report
                .type_of_ship_and_cargo
                .map(ship_type_label)
                .map(str::to_owned);
            update.speed_over_ground_knots = speed_knots(report.speed_over_ground);
            update.course_over_ground_degrees = course_degrees(report.course_over_ground);
            update.heading_degrees = heading_degrees(report.true_heading);
            let (latitude, longitude) = position(report.latitude, report.longitude);
            update.latitude = latitude;
            update.longitude = longitude;
            let (length, beam) = dimensions(
                report.dimension_to_bow,
                report.dimension_to_stern,
                report.dimension_to_port,
                report.dimension_to_starboard,
            );
            update.length_metres = length;
            update.beam_metres = beam;
            Some(update)
        }
        AisMessage::StaticDataReport(report) => match report.message_part {
            MessagePart::PartA { vessel_name } => {
                let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
                update.name = clean_text(&vessel_name);
                Some(update)
            }
            MessagePart::PartB {
                ship_type,
                callsign,
                dimension_to_bow,
                dimension_to_stern,
                dimension_to_port,
                dimension_to_starboard,
                ..
            } => {
                let mut update = update_for(report.mmsi, ContactKind::Vessel)?;
                update.ship_type = ship_type.map(ship_type_label).map(str::to_owned);
                update.callsign = clean_text(&callsign);
                let (length, beam) = dimensions(
                    dimension_to_bow,
                    dimension_to_stern,
                    dimension_to_port,
                    dimension_to_starboard,
                );
                update.length_metres = length;
                update.beam_metres = beam;
                Some(update)
            }
            MessagePart::Unknown(_) => None,
        },
        AisMessage::AidToNavigationReport(report) => {
            let mut update = update_for(report.mmsi, ContactKind::AidToNavigation)?;
            update.name = clean_text(&report.name);
            update.ship_type = aid_type_label(report.aid_type).map(str::to_owned);
            let (latitude, longitude) = position(report.latitude, report.longitude);
            update.latitude = latitude;
            update.longitude = longitude;
            let (length, beam) = dimensions(
                report.dimension_to_bow,
                report.dimension_to_stern,
                report.dimension_to_port,
                report.dimension_to_starboard,
            );
            update.length_metres = length;
            update.beam_metres = beam;
            Some(update)
        }
        _ => None,
    }
}

fn update_for(mmsi: u32, kind: ContactKind) -> Option<VesselUpdate> {
    (mmsi > 0).then(|| VesselUpdate {
        mmsi,
        kind,
        ..Default::default()
    })
}

fn clean_text(value: &str) -> Option<String> {
    let cleaned = value
        .trim_matches(|character: char| {
            character == '@' || character == '\0' || character.is_whitespace()
        })
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!cleaned.is_empty()).then_some(cleaned)
}

fn position(latitude: Option<f32>, longitude: Option<f32>) -> (Option<f64>, Option<f64>) {
    match (latitude, longitude) {
        (Some(latitude), Some(longitude))
            if latitude.is_finite()
                && longitude.is_finite()
                && (-90.0..=90.0).contains(&latitude)
                && (-180.0..=180.0).contains(&longitude) =>
        {
            (Some(f64::from(latitude)), Some(f64::from(longitude)))
        }
        _ => (None, None),
    }
}

fn speed_knots(value: Option<f32>) -> Option<f32> {
    value.filter(|speed| speed.is_finite() && (0.0..=102.2).contains(speed))
}

fn course_degrees(value: Option<f32>) -> Option<f32> {
    value.filter(|course| course.is_finite() && (0.0..360.0).contains(course))
}

fn heading_degrees(value: Option<u16>) -> Option<u16> {
    value.filter(|heading| *heading < 360)
}

fn dimensions(bow: u16, stern: u16, port: u16, starboard: u16) -> (Option<u16>, Option<u16>) {
    let length = bow + stern;
    let beam = port + starboard;
    ((length > 0).then_some(length), (beam > 0).then_some(beam))
}

fn navigation_status_label(status: NavigationStatus) -> &'static str {
    match status {
        NavigationStatus::UnderWayUsingEngine => "Under way using engine",
        NavigationStatus::AtAnchor => "At anchor",
        NavigationStatus::NotUnderCommand => "Not under command",
        NavigationStatus::RestrictedManouverability => "Restricted manoeuvrability",
        NavigationStatus::ConstrainedByDraught => "Constrained by draught",
        NavigationStatus::Moored => "Moored",
        NavigationStatus::Aground => "Aground",
        NavigationStatus::EngagedInFishing => "Engaged in fishing",
        NavigationStatus::UnderWaySailing => "Under way sailing",
        NavigationStatus::ReservedForHSC => "Reserved for high-speed craft",
        NavigationStatus::ReservedForWIG => "Reserved for wing-in-ground craft",
        NavigationStatus::Reserved01
        | NavigationStatus::Reserved02
        | NavigationStatus::Reserved03 => "Reserved",
        NavigationStatus::AisSartIsActive => "AIS search and rescue transmitter active",
        NavigationStatus::Unknown(_) => "Unknown",
    }
}

fn ship_type_label(ship_type: ShipType) -> &'static str {
    match u8::from(ship_type) {
        20..=29 => "Wing in ground",
        30 => "Fishing",
        31 => "Towing",
        32 => "Towing (large)",
        33 => "Dredging",
        34 => "Diving operations",
        35 => "Military operations",
        36 => "Sailing",
        37 => "Pleasure craft",
        40..=49 => "High-speed craft",
        50 => "Pilot vessel",
        51 => "Search and rescue",
        52 => "Tug",
        53 => "Port tender",
        54 => "Anti-pollution equipment",
        55 => "Law enforcement",
        56..=57 => "Local vessel",
        58 => "Medical transport",
        59 => "Non-combatant ship",
        60..=69 => "Passenger",
        70..=79 => "Cargo",
        80..=89 => "Tanker",
        90..=99 => "Other",
        1..=19 | 38..=39 => "Reserved",
        _ => "Unspecified",
    }
}

fn aid_type_label(aid_type: Option<NavaidType>) -> Option<&'static str> {
    Some(match aid_type? {
        NavaidType::ReferencePoint => "Reference point",
        NavaidType::Racon => "Racon",
        NavaidType::FixedStructureOffShore => "Offshore structure",
        NavaidType::LightWithoutSectors
        | NavaidType::LightWithSectors
        | NavaidType::LeadingLightFront
        | NavaidType::LeadingLightRear
        | NavaidType::LightVesselOrLanbyOrRigs => "Light",
        NavaidType::BeaconCardinalN
        | NavaidType::BeaconCardinalE
        | NavaidType::BeaconCardinalS
        | NavaidType::BeaconCardinalW
        | NavaidType::BeaconPortHand
        | NavaidType::BeaconStarboardHand
        | NavaidType::BeaconIsolatedDanger
        | NavaidType::BeaconSafeWater
        | NavaidType::BeaconSpecialMark => "Beacon",
        NavaidType::BeaconPreferredChannelPortHand
        | NavaidType::BeaconPreferredChannelStarboardHand
        | NavaidType::PreferredChannelPortHand
        | NavaidType::PreferredChannelStarboardHand => "Preferred channel mark",
        NavaidType::CardinalMarkN
        | NavaidType::CardinalMarkE
        | NavaidType::CardinalMarkS
        | NavaidType::CardinalMarkW => "Cardinal mark",
        NavaidType::PortHandMark | NavaidType::StarboardHandMark => "Lateral mark",
        NavaidType::IsolatedDanger => "Isolated danger mark",
        NavaidType::SafeWater => "Safe water mark",
        NavaidType::SpecialMark => "Special mark",
        NavaidType::Spare | NavaidType::Unknown(_) => "Aid to navigation",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maritime::model::{AIS_CENTRE_FREQUENCY_HZ, VesselUpdate};
    use xng_mode_ais::{modulate::burst_iq_gmsk, nmea::payload_to_bits};

    const KNOWN_PAYLOAD: &str = "177KQJ5000G?tO`K>RA1wUbN0TKH";
    const KNOWN_SENTENCE: &str = "!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C";

    fn parse_one(parser: &mut AisParser, line: &str) -> Option<VesselUpdate> {
        process_sentence(parser, line)
    }

    #[test]
    fn decodes_a_position_report_into_vessel_fields() {
        let mut parser = AisParser::new();
        let update = parse_one(&mut parser, KNOWN_SENTENCE).expect("sentence should decode");

        assert_eq!(update.mmsi, 477_553_000);
        assert_eq!(update.kind, ContactKind::Vessel);
        assert_eq!(update.navigation_status.as_deref(), Some("Moored"));
        assert_eq!(update.speed_over_ground_knots, Some(0.0));
        assert_eq!(update.course_over_ground_degrees, Some(51.0));
        assert_eq!(update.heading_degrees, Some(181));
        assert!((update.latitude.unwrap() - 47.582_833).abs() < 1e-4);
        assert!((update.longitude.unwrap() - -122.345_833).abs() < 1e-4);
    }

    #[test]
    fn reassembles_a_multipart_static_voyage_report() {
        let mut parser = AisParser::new();
        let first =
            "!AIVDM,2,1,1,B,53`soB8000010KSOW<0P4eDp4l6000000000000U0p<24t@P05H3S833CDP00000,0*78";
        let second = "!AIVDM,2,2,1,B,0000000,2*26";

        assert!(parse_one(&mut parser, first).is_none());
        let update = parse_one(&mut parser, second).expect("second fragment should complete");

        assert_eq!(update.mmsi, 244_250_440);
        assert_eq!(update.callsign.as_deref(), Some("PF8793"));
        assert_eq!(update.ship_type.as_deref(), Some("Pleasure craft"));
        assert_eq!(update.destination.as_deref(), Some("NL LMMR"));
        assert_eq!(update.name.as_deref(), Some("HAKUNAMA"));
    }

    struct Noise(u64);

    impl Noise {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 as f32 / u64::MAX as f32) * 2.0 - 1.0
        }
    }

    #[test]
    fn decodes_both_channels_from_a_wideband_capture() {
        let sample_rate = f64::from(AIS_SAMPLE_RATE_HZ);
        let message_a = payload_to_bits(KNOWN_PAYLOAD);
        let mut message_b = message_a.clone();
        message_b[10] ^= 1;
        message_b[20] ^= 1;

        let burst_a = burst_iq_gmsk(&message_a, sample_rate, -AIS_CHANNEL_OFFSET_HZ, 0.4);
        let burst_b = burst_iq_gmsk(&message_b, sample_rate, AIS_CHANNEL_OFFSET_HZ + 700.0, 0.4);

        let b_delay = 40_000;
        let total = burst_a.len().max(burst_b.len() + b_delay) + 20_000;
        let mut iq = vec![Complex::new(0.0_f32, 0.0_f32); total];
        for (index, sample) in burst_a.iter().enumerate() {
            iq[index + 5_000] += sample;
        }
        for (index, sample) in burst_b.iter().enumerate() {
            iq[index + b_delay] += sample;
        }
        let mut noise = Noise(0xfeed_beef_cafe_f00d);
        for sample in &mut iq {
            *sample += Complex::new(noise.next() * 0.01, noise.next() * 0.01);
        }

        let mut decoder = AisDecoder::new().expect("decoder should construct");
        let mut updates = Vec::new();
        for chunk in iq.chunks(65_536) {
            updates.extend(decoder.process(chunk));
        }

        assert_eq!(updates.len(), 2, "one frame on each AIS channel");
        assert!(updates.iter().any(|update| update.mmsi == 477_553_000));
        assert!(
            updates.iter().any(|update| update.mmsi != 477_553_000),
            "channel B should carry a different MMSI"
        );
        assert!(
            updates
                .iter()
                .all(|update| update.kind == ContactKind::Vessel)
        );
        assert_eq!(AIS_CENTRE_FREQUENCY_HZ, 162_000_000);
    }
}
