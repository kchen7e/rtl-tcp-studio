use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GeoModule {
    Flight,
    Maritime,
}

impl GeoModule {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flight => "flight",
            Self::Maritime => "maritime",
        }
    }

    pub fn table_name(self) -> &'static str {
        match self {
            Self::Flight => "geo_flight_places",
            Self::Maritime => "geo_maritime_places",
        }
    }
}

#[derive(Clone, Debug)]
pub struct GeoPointRecord {
    pub source_id: String,
    pub name: String,
    pub kind: String,
    pub latitude: f64,
    pub longitude: f64,
    pub importance: i32,
}

#[derive(Debug, Deserialize)]
pub struct RadarReferencesRequest {
    pub module: GeoModule,
    pub latitude: f64,
    pub longitude: f64,
    pub range_km: f64,
}

#[derive(Debug, Serialize)]
pub struct RadarReference {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub kind: String,
}

#[derive(Debug, Serialize)]
pub struct RadarReferencesResponse {
    pub references: Vec<RadarReference>,
    pub updated: bool,
    pub fetch_radius_km: f64,
}

#[derive(Debug)]
pub enum GeoError {
    InvalidRequest(String),
    Source(String),
    Database(String),
}

impl fmt::Display for GeoError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRequest(message) | Self::Source(message) | Self::Database(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for GeoError {}
