use serde::Serialize;

pub const REFERENCE_LAT: f64 = -27.86; // Coomera, QLD
pub const REFERENCE_LON: f64 = 153.31;
pub const ACTIVE_SECONDS: f64 = 8.0;
pub const VISIBLE_SECONDS: f64 = 60.0;
pub const IDENTITY_CACHE_SECONDS: f64 = 5.0 * 60.0;
pub const MIN_VISIBLE_MESSAGES: u64 = 2;

pub const POSITION_RADIUS_DEGREES: f64 = 4.5;
pub const POSITION_TRAIL_EPSILON: f64 = 0.0002;

#[derive(Debug, Clone)]
pub struct StoredPlane {
    pub icao: String,
    pub callsign: Option<String>,
    pub altitude: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub groundspeed: Option<i32>,
    pub track: Option<f64>,
    pub squawk: Option<String>,
    pub msgs: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    pub trail: Vec<(f64, f64, f64)>,
}

impl StoredPlane {
    pub fn new(icao: String, now: f64) -> Self {
        Self {
            icao,
            callsign: None,
            altitude: None,
            latitude: None,
            longitude: None,
            groundspeed: None,
            track: None,
            squawk: None,
            msgs: 0,
            first_seen: now,
            last_seen: now,
            trail: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Plane {
    pub icao: String,
    pub callsign: Option<String>,
    pub altitude: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub groundspeed: Option<i32>,
    pub track: Option<f64>,
    pub squawk: Option<String>,
    pub msgs: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    pub trail: Vec<(f64, f64, f64)>,
    pub age_sec: u64,
    pub stale: bool,
}

impl Plane {
    pub fn from_stored(plane: &StoredPlane, now: f64) -> Self {
        Self {
            icao: plane.icao.clone(),
            callsign: plane.callsign.clone(),
            altitude: plane.altitude,
            latitude: plane.latitude,
            longitude: plane.longitude,
            groundspeed: plane.groundspeed,
            track: plane.track,
            squawk: plane.squawk.clone(),
            msgs: plane.msgs,
            first_seen: plane.first_seen,
            last_seen: plane.last_seen,
            trail: plane.trail.clone(),
            age_sec: (now - plane.last_seen).max(0.0).round() as u64,
            stale: now - plane.last_seen > ACTIVE_SECONDS,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlanesResponse {
    pub count: usize,
    pub active_secs: u64,
    pub expiry_secs: u64,
    pub identity_cache_secs: u64,
    pub planes: Vec<Plane>,
}
