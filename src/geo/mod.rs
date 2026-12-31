//! Observer-relative radar reference data backed by the local SQLite database.

mod model;
mod service;
mod source;

pub use model::*;
pub use service::GeoState;

pub const MAX_RADAR_RANGE_KM: f64 = 200.0;
pub const FETCH_MOVEMENT_TOLERANCE_KM: f64 = 0.5;
pub const FETCH_RADIUS_KM: f64 = MAX_RADAR_RANGE_KM + FETCH_MOVEMENT_TOLERANCE_KM;
pub const FETCH_RADIUS_METRES: u32 = 200_500;
