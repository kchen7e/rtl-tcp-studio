use serde::Serialize;

pub const AIS_CHANNEL_A_HZ: u64 = 161_975_000;
pub const AIS_CHANNEL_B_HZ: u64 = 162_025_000;
pub const AIS_CENTRE_FREQUENCY_HZ: u64 = 162_000_000;
pub const AIS_SAMPLE_RATE_HZ: u32 = 2_400_000;
pub const AIS_CHANNEL_OFFSET_HZ: f64 = 25_000.0;

/// AIS reports are much less frequent than ADS-B, particularly for anchored
/// or moored vessels, so contacts live for minutes rather than seconds.
pub const ACTIVE_SECONDS: f64 = 5.0 * 60.0;
pub const VISIBLE_SECONDS: f64 = 30.0 * 60.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactKind {
    #[default]
    Vessel,
    AidToNavigation,
}

#[derive(Debug, Clone)]
pub struct StoredVessel {
    pub mmsi: u32,
    pub kind: ContactKind,
    pub name: Option<String>,
    pub callsign: Option<String>,
    pub imo_number: Option<u32>,
    pub destination: Option<String>,
    pub ship_type: Option<String>,
    pub navigation_status: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub speed_over_ground_knots: Option<f32>,
    pub course_over_ground_degrees: Option<f32>,
    pub heading_degrees: Option<u16>,
    pub length_metres: Option<u16>,
    pub beam_metres: Option<u16>,
    pub msgs: u64,
    pub first_seen: f64,
    pub last_seen: f64,
}

impl StoredVessel {
    pub fn new(mmsi: u32, kind: ContactKind, now: f64) -> Self {
        Self {
            mmsi,
            kind,
            name: None,
            callsign: None,
            imo_number: None,
            destination: None,
            ship_type: None,
            navigation_status: None,
            latitude: None,
            longitude: None,
            speed_over_ground_knots: None,
            course_over_ground_degrees: None,
            heading_degrees: None,
            length_metres: None,
            beam_metres: None,
            msgs: 0,
            first_seen: now,
            last_seen: now,
        }
    }

    pub fn apply(&mut self, update: VesselUpdate, now: f64) {
        self.kind = update.kind;
        self.last_seen = now;
        self.msgs += 1;

        if let Some(value) = update.name {
            self.name = Some(value);
        }
        if let Some(value) = update.callsign {
            self.callsign = Some(value);
        }
        if let Some(value) = update.imo_number {
            self.imo_number = Some(value);
        }
        if let Some(value) = update.destination {
            self.destination = Some(value);
        }
        if let Some(value) = update.ship_type {
            self.ship_type = Some(value);
        }
        if let Some(value) = update.navigation_status {
            self.navigation_status = Some(value);
        }
        if let (Some(latitude), Some(longitude)) = (update.latitude, update.longitude) {
            self.latitude = Some(latitude);
            self.longitude = Some(longitude);
        }
        if let Some(value) = update.speed_over_ground_knots {
            self.speed_over_ground_knots = Some(value);
        }
        if let Some(value) = update.course_over_ground_degrees {
            self.course_over_ground_degrees = Some(value);
        }
        if let Some(value) = update.heading_degrees {
            self.heading_degrees = Some(value);
        }
        if let Some(value) = update.length_metres {
            self.length_metres = Some(value);
        }
        if let Some(value) = update.beam_metres {
            self.beam_metres = Some(value);
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct VesselUpdate {
    pub mmsi: u32,
    pub kind: ContactKind,
    pub name: Option<String>,
    pub callsign: Option<String>,
    pub imo_number: Option<u32>,
    pub destination: Option<String>,
    pub ship_type: Option<String>,
    pub navigation_status: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub speed_over_ground_knots: Option<f32>,
    pub course_over_ground_degrees: Option<f32>,
    pub heading_degrees: Option<u16>,
    pub length_metres: Option<u16>,
    pub beam_metres: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Vessel {
    pub mmsi: u32,
    pub kind: ContactKind,
    pub name: Option<String>,
    pub callsign: Option<String>,
    pub imo_number: Option<u32>,
    pub destination: Option<String>,
    pub ship_type: Option<String>,
    pub navigation_status: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub speed_over_ground_knots: Option<f32>,
    pub course_over_ground_degrees: Option<f32>,
    pub heading_degrees: Option<u16>,
    pub length_metres: Option<u16>,
    pub beam_metres: Option<u16>,
    pub msgs: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    pub age_sec: u64,
    pub stale: bool,
}

impl Vessel {
    pub fn from_stored(vessel: &StoredVessel, now: f64) -> Self {
        Self {
            mmsi: vessel.mmsi,
            kind: vessel.kind,
            name: vessel.name.clone(),
            callsign: vessel.callsign.clone(),
            imo_number: vessel.imo_number,
            destination: vessel.destination.clone(),
            ship_type: vessel.ship_type.clone(),
            navigation_status: vessel.navigation_status.clone(),
            latitude: vessel.latitude,
            longitude: vessel.longitude,
            speed_over_ground_knots: vessel.speed_over_ground_knots,
            course_over_ground_degrees: vessel.course_over_ground_degrees,
            heading_degrees: vessel.heading_degrees,
            length_metres: vessel.length_metres,
            beam_metres: vessel.beam_metres,
            msgs: vessel.msgs,
            first_seen: vessel.first_seen,
            last_seen: vessel.last_seen,
            age_sec: (now - vessel.last_seen).max(0.0).round() as u64,
            stale: now - vessel.last_seen > ACTIVE_SECONDS,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct VesselsResponse {
    pub count: usize,
    pub active_secs: u64,
    pub expiry_secs: u64,
    pub vessels: Vec<Vessel>,
}
