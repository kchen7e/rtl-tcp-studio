use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use reqwest::Client;
use serde::Deserialize;

use super::{
    FETCH_RADIUS_METRES,
    model::{GeoError, GeoModule, GeoPointRecord},
};

pub(super) const GEO_SOURCE: &str = "openstreetmap-overpass";
pub(super) const GEO_SOURCE_VERSION: &str = "overpass-v1";
const DEFAULT_OVERPASS_URL: &str = "https://overpass-api.de/api/interpreter";

#[derive(Clone)]
pub(super) struct OverpassClient {
    client: Client,
    endpoint: String,
}

impl OverpassClient {
    pub(super) fn default_endpoint() -> String {
        std::env::var("RADAR_GEODATA_URL").unwrap_or_else(|_| DEFAULT_OVERPASS_URL.to_owned())
    }

    pub(super) fn new(endpoint: String) -> Result<Self, GeoError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(120))
            .user_agent(concat!(
                "RTL-TCP-Studio/",
                env!("CARGO_PKG_VERSION"),
                " (local SDR radar)"
            ))
            .build()
            .map_err(|error| {
                GeoError::Source(format!("could not build geodata client: {error}"))
            })?;
        Ok(Self { client, endpoint })
    }

    pub(super) async fn fetch_references(
        &self,
        module: GeoModule,
        latitude: f64,
        longitude: f64,
    ) -> Result<Vec<GeoPointRecord>, GeoError> {
        let query = overpass_query(module, latitude, longitude);
        let response = self
            .client
            .post(&self.endpoint)
            .form(&[("data", query.as_str())])
            .send()
            .await
            .map_err(|error| GeoError::Source(format!("geodata request failed: {error}")))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(GeoError::Source(format!(
                "geodata service returned HTTP {status}: {}",
                response_snippet(&body)
            )));
        }
        let body = response.text().await.map_err(|error| {
            GeoError::Source(format!("could not read geodata response: {error}"))
        })?;
        let payload: OverpassResponse = serde_json::from_str(&body)
            .map_err(|error| GeoError::Source(format!("invalid geodata response: {error}")))?;
        if let Some(remark) = payload.remark.filter(|remark| !remark.trim().is_empty()) {
            return Err(GeoError::Source(format!(
                "geodata service reported: {}",
                response_snippet(&remark)
            )));
        }
        Ok(parse_overpass_elements(module, payload.elements))
    }
}

fn overpass_query(module: GeoModule, latitude: f64, longitude: f64) -> String {
    let coords = format!("{latitude:.6},{longitude:.6}");
    match module {
        GeoModule::Flight => format!(
            r#"[out:json][timeout:120];
(
  nwr["aeroway"="aerodrome"](around:{radius},{coords});
  nwr["place"~"^(city|town|village|suburb|quarter|neighbourhood)$"](around:{radius},{coords});
);
out center;"#,
            radius = FETCH_RADIUS_METRES,
        ),
        GeoModule::Maritime => format!(
            r#"[out:json][timeout:120];
(
  nwr["harbour"="yes"](around:{radius},{coords});
  nwr["landuse"="port"](around:{radius},{coords});
  nwr["industrial"="port"](around:{radius},{coords});
  nwr["seamark:type"~"^(harbour|marina|port)$"](around:{radius},{coords});
  nwr["place"~"^(city|town)$"](around:{radius},{coords});
);
out center;"#,
            radius = FETCH_RADIUS_METRES,
        ),
    }
}

fn parse_overpass_elements(
    module: GeoModule,
    elements: Vec<OverpassElement>,
) -> Vec<GeoPointRecord> {
    let mut seen = HashSet::new();
    let mut references = Vec::new();

    for element in elements {
        let Some((latitude, longitude)) = element.coordinates() else {
            continue;
        };
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            continue;
        }
        let Some((kind, importance)) = classify(module, &element.tags) else {
            continue;
        };
        let Some(name) = reference_name(&element.tags, kind == "airport") else {
            continue;
        };
        let source_id = format!("osm:{}/{}", element.element_type, element.id);
        if !seen.insert(source_id.clone()) {
            continue;
        }
        references.push(GeoPointRecord {
            source_id,
            name,
            kind: kind.to_owned(),
            latitude,
            longitude,
            importance,
        });
    }

    references
}

fn classify(module: GeoModule, tags: &HashMap<String, String>) -> Option<(&'static str, i32)> {
    match module {
        GeoModule::Flight => {
            if tags
                .get("aeroway")
                .is_some_and(|value| value == "aerodrome")
            {
                let importance = if tags.contains_key("iata") {
                    100
                } else if tags.contains_key("icao") {
                    90
                } else {
                    80
                };
                return Some(("airport", importance));
            }
            let place = tags.get("place")?;
            let (kind, importance) = match place.as_str() {
                "city" => ("city", 75),
                "town" => ("town", 60),
                "village" => ("village", 40),
                "suburb" => ("suburb", 35),
                "quarter" => ("quarter", 30),
                "neighbourhood" => ("neighbourhood", 25),
                _ => return None,
            };
            Some((kind, importance))
        }
        GeoModule::Maritime => {
            if tags.get("harbour").is_some_and(|value| value == "yes") {
                return Some(("harbour", 80));
            }
            if tags.get("landuse").is_some_and(|value| value == "port")
                || tags.get("industrial").is_some_and(|value| value == "port")
            {
                return Some(("port", 85));
            }
            if let Some(seamark) = tags.get("seamark:type") {
                match seamark.as_str() {
                    "harbour" => return Some(("harbour", 75)),
                    "marina" => return Some(("marina", 60)),
                    "port" => return Some(("port", 80)),
                    _ => {}
                }
            }
            let place = tags.get("place")?;
            match place.as_str() {
                "city" => Some(("city", 95)),
                "town" => Some(("town", 80)),
                _ => None,
            }
        }
    }
}

fn reference_name(tags: &HashMap<String, String>, is_airport: bool) -> Option<String> {
    if let Some(name) = tags
        .get("name")
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
    {
        return Some(name.to_owned());
    }
    if is_airport {
        for key in ["iata", "icao", "ref"] {
            if let Some(name) = tags
                .get(key)
                .map(|name| name.trim())
                .filter(|name| !name.is_empty())
            {
                return Some(name.to_owned());
            }
        }
    }
    None
}

fn response_snippet(text: &str) -> String {
    let trimmed = text.trim();
    let snippet: String = trimmed.chars().take(240).collect();
    if snippet.len() < trimmed.len() {
        format!("{snippet}…")
    } else {
        snippet
    }
}

#[derive(Deserialize)]
struct OverpassResponse {
    #[serde(default)]
    elements: Vec<OverpassElement>,
    remark: Option<String>,
}

#[derive(Deserialize)]
struct OverpassElement {
    #[serde(rename = "type")]
    element_type: String,
    id: u64,
    lat: Option<f64>,
    lon: Option<f64>,
    center: Option<OverpassCenter>,
    #[serde(default)]
    tags: HashMap<String, String>,
}

impl OverpassElement {
    fn coordinates(&self) -> Option<(f64, f64)> {
        match (self.lat, self.lon) {
            (Some(latitude), Some(longitude)) => Some((latitude, longitude)),
            _ => self.center.as_ref().map(|center| (center.lat, center.lon)),
        }
    }
}

#[derive(Deserialize)]
struct OverpassCenter {
    lat: f64,
    lon: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flight_query_uses_the_buffered_radius_and_requested_coordinates() {
        let query = overpass_query(GeoModule::Flight, -27.86, 153.31);
        assert!(query.contains("around:200500,-27.860000,153.310000"));
        assert!(query.contains("aeroway"));
        assert!(query.contains("suburb"));
    }

    #[test]
    fn parses_flight_airports_and_places_from_overpass() {
        let elements: Vec<OverpassElement> = serde_json::from_str(
            r#"[
                {"type":"node","id":1,"lat":-27.3842,"lon":153.1175,"tags":{"aeroway":"aerodrome","name":"Brisbane Airport","iata":"BNE"}},
                {"type":"way","id":2,"center":{"lat":-28.0027,"lon":153.43},"tags":{"place":"suburb","name":"Surfers Paradise"}},
                {"type":"node","id":3,"lat":-27.0,"lon":153.0,"tags":{"place":"suburb"}}
            ]"#,
        )
        .unwrap();
        let references = parse_overpass_elements(GeoModule::Flight, elements);
        assert_eq!(references.len(), 2);
        assert_eq!(references[0].kind, "airport");
        assert_eq!(references[0].importance, 100);
        assert_eq!(references[1].name, "Surfers Paradise");
        assert_eq!(references[1].kind, "suburb");
    }

    #[test]
    fn parses_maritime_ports_and_coastal_places() {
        let elements: Vec<OverpassElement> = serde_json::from_str(
            r#"[
                {"type":"node","id":1,"lat":-27.9,"lon":153.4,"tags":{"harbour":"yes","name":"Hope Harbour"}},
                {"type":"way","id":2,"center":{"lat":-27.8,"lon":153.2},"tags":{"landuse":"port","name":"Port of Brisbane"}},
                {"type":"node","id":3,"lat":-27.5,"lon":153.0,"tags":{"place":"city","name":"Brisbane"}}
            ]"#,
        )
        .unwrap();
        let references = parse_overpass_elements(GeoModule::Maritime, elements);
        assert_eq!(references.len(), 3);
        assert_eq!(references[0].kind, "harbour");
        assert_eq!(references[1].kind, "port");
        assert_eq!(references[2].kind, "city");
    }
}
