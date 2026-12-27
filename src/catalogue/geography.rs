use std::collections::HashMap;

use serde_json::Value;

pub(super) struct CountryBoundary {
    pub(super) country: String,
    pub(super) country_code: String,
    pub(super) subdivision: Option<String>,
    pub(super) region: &'static str,
    pub(super) region_label: &'static str,
    pub(super) parts: Vec<BoundaryPart>,
}

pub(super) struct BoundaryPart {
    pub(super) outer: Vec<(f64, f64)>,
    pub(super) holes: Vec<Vec<(f64, f64)>>,
    pub(super) min_lon: f64,
    pub(super) max_lon: f64,
    pub(super) min_lat: f64,
    pub(super) max_lat: f64,
}

pub(super) fn continent_name_region(name: &str) -> (&'static str, &'static str) {
    match name {
        "Africa" => continent_region("AF"),
        "Asia" => continent_region("AS"),
        "Europe" => continent_region("EU"),
        "North America" => continent_region("NA"),
        "South America" => continent_region("SA"),
        "Oceania" => continent_region("OC"),
        "Antarctica" => continent_region("AN"),
        _ => ("other", "Other"),
    }
}

pub(super) fn boundary_ring(value: &Value) -> Option<Vec<(f64, f64)>> {
    let coordinates = value.as_array()?;
    let mut ring = Vec::with_capacity(coordinates.len());
    for coordinate in coordinates {
        let pair = coordinate.as_array()?;
        let longitude = pair.first()?.as_f64()?;
        let latitude = pair.get(1)?.as_f64()?;
        ring.push((longitude, latitude));
    }
    (ring.len() >= 4).then_some(ring)
}

pub(super) fn boundary_part(value: &Value) -> Option<BoundaryPart> {
    let rings = value.as_array()?;
    let outer = boundary_ring(rings.first()?)?;
    let holes = rings
        .iter()
        .skip(1)
        .filter_map(boundary_ring)
        .collect::<Vec<_>>();
    let (mut min_lon, mut max_lon, mut min_lat, mut max_lat) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for &(longitude, latitude) in &outer {
        min_lon = min_lon.min(longitude);
        max_lon = max_lon.max(longitude);
        min_lat = min_lat.min(latitude);
        max_lat = max_lat.max(latitude);
    }
    Some(BoundaryPart {
        outer,
        holes,
        min_lon,
        max_lon,
        min_lat,
        max_lat,
    })
}

pub(super) fn parse_country_boundaries(
    text: &str,
    country_names: &HashMap<String, String>,
) -> Result<Vec<CountryBoundary>, String> {
    let document: Value = serde_json::from_str(text)
        .map_err(|error| format!("could not decode country boundaries: {error}"))?;
    let features = document
        .get("features")
        .and_then(Value::as_array)
        .ok_or_else(|| "country boundary file had no features".to_owned())?;
    let mut boundaries = Vec::new();

    for feature in features {
        let properties = feature
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| "country boundary feature had no properties".to_owned())?;
        let name = properties
            .get("ADMIN")
            .and_then(Value::as_str)
            .unwrap_or("");
        let code = properties
            .get("ISO_A2_EH")
            .or_else(|| properties.get("ISO_A2"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if name.is_empty() {
            continue;
        }
        let country_name = country_names
            .get(&code.to_ascii_uppercase())
            .map(String::as_str)
            .unwrap_or(name);
        let (country, country_code, subdivision) = normalise_place(code, country_name);
        let continent = properties
            .get("CONTINENT")
            .and_then(Value::as_str)
            .unwrap_or("");
        let (region, region_label) = continent_name_region(continent);

        let Some(geometry) = feature.get("geometry") else {
            continue;
        };
        let geometry_type = geometry.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(coordinates) = geometry.get("coordinates") else {
            continue;
        };
        let parts = match geometry_type {
            "Polygon" => boundary_part(coordinates).into_iter().collect::<Vec<_>>(),
            "MultiPolygon" => coordinates
                .as_array()
                .map(|polygons| polygons.iter().filter_map(boundary_part).collect())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if parts.is_empty() {
            continue;
        }
        boundaries.push(CountryBoundary {
            country,
            country_code,
            subdivision,
            region,
            region_label,
            parts,
        });
    }
    if boundaries.is_empty() {
        return Err("country boundary file contained no polygons".to_owned());
    }
    Ok(boundaries)
}

pub(super) fn point_in_ring(longitude: f64, latitude: f64, ring: &[(f64, f64)]) -> bool {
    let mut inside = false;
    let mut previous = ring[ring.len() - 1];
    for &current in ring {
        let crosses_latitude = (current.1 > latitude) != (previous.1 > latitude);
        if crosses_latitude {
            let intersection = (previous.0 - current.0) * (latitude - current.1)
                / (previous.1 - current.1)
                + current.0;
            if longitude < intersection {
                inside = !inside;
            }
        }
        previous = current;
    }
    inside
}

pub(super) fn point_in_boundary(longitude: f64, latitude: f64, boundary: &CountryBoundary) -> bool {
    boundary.parts.iter().any(|part| {
        longitude >= part.min_lon
            && longitude <= part.max_lon
            && latitude >= part.min_lat
            && latitude <= part.max_lat
            && point_in_ring(longitude, latitude, &part.outer)
            && !part
                .holes
                .iter()
                .any(|hole| point_in_ring(longitude, latitude, hole))
    })
}

pub(super) fn lookup_country(
    boundaries: &[CountryBoundary],
    longitude: f64,
    latitude: f64,
) -> Option<&CountryBoundary> {
    boundaries
        .iter()
        .find(|boundary| point_in_boundary(longitude, latitude, boundary))
}

pub(super) fn lookup_country_from_text<'a>(
    boundaries: &'a [CountryBoundary],
    text: &str,
) -> Option<&'a CountryBoundary> {
    if text.trim().is_empty() {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let normalized = lower
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                ' '
            }
        })
        .collect::<String>();
    let padded = format!(
        " {} ",
        normalized.split_whitespace().collect::<Vec<_>>().join(" ")
    );

    let by_name = boundaries
        .iter()
        .filter(|boundary| {
            let name = boundary.country.to_ascii_lowercase();
            name.len() >= 4 && padded.contains(&format!(" {name} "))
        })
        .max_by_key(|boundary| boundary.country.len());
    if let Some(boundary) = by_name {
        return Some(boundary);
    }

    let tokens = normalized
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect::<Vec<_>>();
    let us_abbreviations = [
        "AL", "AK", "AZ", "AR", "CA", "CO", "CT", "DE", "FL", "GA", "HI", "ID", "IL", "IN", "IA",
        "KS", "KY", "LA", "ME", "MD", "MA", "MI", "MN", "MS", "MO", "MT", "NE", "NV", "NH", "NJ",
        "NM", "NY", "NC", "ND", "OH", "OK", "OR", "PA", "RI", "SC", "SD", "TN", "TX", "UT", "VT",
        "VA", "WA", "WV", "WI", "WY", "DC", "PR", "GU", "VI", "AS", "MP",
    ];
    let ca_abbreviations = [
        "AB", "BC", "MB", "NB", "NL", "NS", "NT", "NU", "ON", "PE", "QC", "SK", "YT",
    ];
    let us_names = [
        "alabama",
        "alaska",
        "arizona",
        "arkansas",
        "california",
        "colorado",
        "connecticut",
        "delaware",
        "florida",
        "georgia",
        "hawaii",
        "idaho",
        "illinois",
        "indiana",
        "iowa",
        "kansas",
        "kentucky",
        "louisiana",
        "maine",
        "maryland",
        "massachusetts",
        "michigan",
        "minnesota",
        "mississippi",
        "missouri",
        "montana",
        "nebraska",
        "nevada",
        "new hampshire",
        "new jersey",
        "new mexico",
        "new york",
        "north carolina",
        "north dakota",
        "ohio",
        "oklahoma",
        "oregon",
        "pennsylvania",
        "rhode island",
        "south carolina",
        "south dakota",
        "tennessee",
        "texas",
        "utah",
        "vermont",
        "virginia",
        "washington",
        "west virginia",
        "wisconsin",
        "wyoming",
        "district of columbia",
    ];
    let ca_names = [
        "alberta",
        "british columbia",
        "manitoba",
        "new brunswick",
        "newfoundland and labrador",
        "nova scotia",
        "northwest territories",
        "nunavut",
        "ontario",
        "prince edward island",
        "quebec",
        "saskatchewan",
        "yukon",
    ];
    let likely_country = if tokens.iter().any(|token| token == "USA" || token == "US") {
        Some("US")
    } else if tokens.iter().any(|token| {
        matches!(
            token.as_str(),
            "UK" | "GB" | "ENGLAND" | "SCOTLAND" | "WALES"
        )
    }) || padded.contains(" northern ireland ")
    {
        Some("GB")
    } else if tokens.iter().any(|token| token == "NZ") {
        Some("NZ")
    } else if tokens
        .iter()
        .any(|token| us_abbreviations.contains(&token.as_str()))
        || us_names
            .iter()
            .any(|name| padded.contains(&format!(" {name} ")))
    {
        Some("US")
    } else if tokens
        .iter()
        .any(|token| ca_abbreviations.contains(&token.as_str()))
        || ca_names
            .iter()
            .any(|name| padded.contains(&format!(" {name} ")))
    {
        Some("CA")
    } else {
        None
    };

    likely_country.and_then(|code| {
        boundaries
            .iter()
            .find(|boundary| boundary.country_code.eq_ignore_ascii_case(code))
    })
}

pub(super) fn continent_region(continent: &str) -> (&'static str, &'static str) {
    match continent {
        "AF" => ("africa", "Africa"),
        "AS" => ("asia", "Asia"),
        "EU" => ("europe", "Europe"),
        "NA" => ("north-america", "North America"),
        "SA" => ("south-america", "South America"),
        "OC" => ("oceania", "Oceania"),
        "AN" => ("antarctica", "Antarctica"),
        _ => ("other", "Other"),
    }
}

pub(super) fn target_region(target: &str) -> (&'static str, &'static str) {
    if target.is_empty() || target.eq_ignore_ascii_case("glo") {
        return ("global", "Global");
    }
    match target {
        "FE" | "SEA" | "ME" | "SAs" | "CAs" => ("asia", "Asia"),
        "Eu" | "EEu" | "WEu" | "NEu" | "SEu" | "CEu" | "SEE" | "CIS" => ("europe", "Europe"),
        "NAm" | "CAm" | "Car" => ("north-america", "North America"),
        "SAm" | "LAm" => ("south-america", "South America"),
        "Oc" | "WOc" | "NOc" | "SOc" | "EOc" => ("oceania", "Oceania"),
        "NAf" | "EAf" | "WAf" | "CAf" | "SAf" | "Af" => ("africa", "Africa"),
        _ => country_region(target).unwrap_or(("other", "Other")),
    }
}

pub(super) fn target_label(target: &str) -> String {
    if target.is_empty() || target.eq_ignore_ascii_case("glo") {
        return "Global".to_owned();
    }
    let regional = match target {
        "FE" => Some("East Asia"),
        "SEA" => Some("Southeast Asia"),
        "ME" => Some("Middle East"),
        "SAs" => Some("South Asia"),
        "CAs" => Some("Central Asia"),
        "Eu" | "WEu" | "CEu" => Some("Europe"),
        "EEu" => Some("Eastern Europe"),
        "NEu" => Some("Northern Europe"),
        "SEu" => Some("Southern Europe"),
        "SEE" => Some("Southeast Europe"),
        "CIS" => Some("Commonwealth of Independent States"),
        "NAm" | "WNA" | "ENA" | "NAO" => Some("North America"),
        "CAm" => Some("Central America"),
        "Car" => Some("Caribbean"),
        "SAm" | "LAm" => Some("South America"),
        "Oc" | "WOc" | "NOc" | "SOc" | "EOc" => Some("Oceania"),
        "NAf" => Some("North Africa"),
        "EAf" => Some("East Africa"),
        "WAf" => Some("West Africa"),
        "CAf" => Some("Central Africa"),
        "SAf" => Some("Southern Africa"),
        "Af" => Some("Africa"),
        _ => None,
    };
    regional
        .map(str::to_owned)
        .or_else(|| itu_country(target).map(str::to_owned))
        .unwrap_or_else(|| target.to_owned())
}

pub(super) fn itu_country_label(code: &str) -> String {
    itu_country(code)
        .map(str::to_owned)
        .unwrap_or_else(|| code.to_owned())
}

pub(super) fn normalised_dependency(
    code: &str,
) -> Option<(&'static str, &'static str, &'static str)> {
    match code.trim().to_ascii_uppercase().as_str() {
        "AZR" => Some(("Portugal", "PT", "Azores")),
        "CNR" => Some(("Spain", "ES", "Canary Islands")),
        "HWA" => Some(("United States", "US", "Hawaii")),
        "ALS" => Some(("United States", "US", "Alaska")),
        _ => None,
    }
}

pub(super) fn normalise_place(
    country_code: &str,
    country_label: &str,
) -> (String, String, Option<String>) {
    let code = country_code.trim().to_ascii_uppercase();
    let label = country_label.trim();
    if let Some((country, country_code, subdivision)) = normalised_dependency(&code) {
        return (
            country.to_owned(),
            country_code.to_owned(),
            Some(subdivision.to_owned()),
        );
    }
    let subdivision = match code.as_str() {
        "CN" | "CHN" => Some(None),
        "HK" | "HKG" => Some(Some("Hong Kong SAR")),
        "MO" | "MAC" | "MACAO" | "MACAU" => Some(Some("Macao SAR")),
        "TW" | "TWN" => Some(Some("Taiwan Province")),
        _ => match label.to_ascii_lowercase().as_str() {
            "china" => Some(None),
            "hong kong" | "hong kong sar" => Some(Some("Hong Kong SAR")),
            "macao" | "macau" | "macao sar" | "macau sar" => Some(Some("Macao SAR")),
            "taiwan" | "taiwan province" | "taiwan province of china" => {
                Some(Some("Taiwan Province"))
            }
            _ => None,
        },
    };

    if let Some(subdivision) = subdivision {
        return (
            "China".to_owned(),
            "CN".to_owned(),
            subdivision.map(str::to_owned),
        );
    }

    (
        if label.is_empty() {
            country_code.to_owned()
        } else {
            label.to_owned()
        },
        country_code.to_owned(),
        None,
    )
}

pub(super) fn country_region(code: &str) -> Option<(&'static str, &'static str)> {
    let region = itu_country_region(code)?;
    Some(continent_region(region))
}

pub(super) fn itu_country(code: &str) -> Option<&'static str> {
    let (name, _) = itu_country_and_continent(code)?;
    Some(name)
}

pub(super) fn itu_country_region(code: &str) -> Option<&'static str> {
    Some(itu_country_and_continent(code)?.1)
}

pub(super) fn itu_country_and_continent(code: &str) -> Option<(&'static str, &'static str)> {
    let value = match code {
        "CHN" => ("China", "AS"),
        "TWN" => ("Taiwan Province", "AS"),
        "USA" => ("United States", "NA"),
        "G" => ("United Kingdom", "EU"),
        "RUS" => ("Russia", "EU"),
        "CAN" => ("Canada", "NA"),
        "KRE" => ("North Korea", "AS"),
        "VTN" => ("Vietnam", "AS"),
        "POL" => ("Poland", "EU"),
        "E" => ("Spain", "EU"),
        "J" => ("Japan", "AS"),
        "AUS" => ("Australia", "OC"),
        "F" => ("France", "EU"),
        "NOR" => ("Norway", "EU"),
        "ROU" => ("Romania", "EU"),
        "IND" => ("India", "AS"),
        "D" => ("Germany", "EU"),
        "IRN" => ("Iran", "AS"),
        "CVA" => ("Vatican City", "EU"),
        "KOR" => ("South Korea", "AS"),
        "SWZ" => ("Eswatini", "AF"),
        "IRL" => ("Ireland", "EU"),
        "TUR" => ("Türkiye", "AS"),
        "HOL" => ("Netherlands", "EU"),
        "ALG" => ("Algeria", "AF"),
        "NZL" => ("New Zealand", "OC"),
        "PHL" => ("Philippines", "AS"),
        "ISL" => ("Iceland", "EU"),
        "THA" => ("Thailand", "AS"),
        "CUB" => ("Cuba", "NA"),
        "GRC" => ("Greece", "EU"),
        "HNG" => ("Hungary", "EU"),
        "INS" => ("Indonesia", "AS"),
        "S" => ("Sweden", "EU"),
        "B" => ("Brazil", "SA"),
        "I" => ("Italy", "EU"),
        "DNK" => ("Denmark", "EU"),
        "FIN" => ("Finland", "EU"),
        "CHL" => ("Chile", "SA"),
        "CZE" => ("Czechia", "EU"),
        "EQA" => ("Ecuador", "SA"),
        "GUM" => ("Guam", "OC"),
        "AZR" => ("Azores", "EU"),
        "CNR" => ("Canary Islands", "EU"),
        "HWA" => ("Hawaii", "NA"),
        "ALS" => ("Alaska", "NA"),
        "SVK" => ("Slovakia", "EU"),
        "MDG" => ("Madagascar", "AF"),
        "MYA" => ("Myanmar", "AS"),
        "HKG" => ("Hong Kong SAR", "AS"),
        "MAC" => ("Macao SAR", "AS"),
        "PRU" => ("Peru", "SA"),
        "ETH" => ("Ethiopia", "AF"),
        "AFS" => ("South Africa", "AF"),
        "TUN" => ("Tunisia", "AF"),
        "BEL" => ("Belgium", "EU"),
        "ARG" => ("Argentina", "SA"),
        "BOL" => ("Bolivia", "SA"),
        "EGY" => ("Egypt", "AF"),
        "MNG" => ("Mongolia", "AS"),
        "BHR" => ("Bahrain", "AS"),
        "BER" => ("Bermuda", "NA"),
        "ISR" => ("Israel", "AS"),
        "VUT" => ("Vanuatu", "OC"),
        "UKR" => ("Ukraine", "EU"),
        "CLM" => ("Colombia", "SA"),
        "MLI" => ("Mali", "AF"),
        "UZB" => ("Uzbekistan", "AS"),
        "SUI" => ("Switzerland", "EU"),
        "MEX" => ("Mexico", "NA"),
        "FJI" => ("Fiji", "OC"),
        "BUL" => ("Bulgaria", "EU"),
        "KGZ" => ("Kyrgyzstan", "AS"),
        _ => return None,
    };
    Some(value)
}

pub(super) fn frequency_type_label(value: &str) -> &str {
    match value {
        "TWR" => "Tower",
        "GND" => "Ground",
        "APP" | "A/D" => "Approach",
        "DEP" => "Departure",
        "RDO" => "Radio",
        "CNTR" => "Centre",
        "INFO" => "Information",
        "MISC" => "Miscellaneous",
        "A/G" => "Air-to-ground",
        "FSS" => "Flight service",
        "OPS" => "Operations",
        "ATF" => "Air traffic frequency",
        _ => value,
    }
}

pub(super) fn is_excluded_place(country_code: &str, country_or_target: &str) -> bool {
    matches!(
        country_code.trim().to_ascii_uppercase().as_str(),
        "IL" | "ISR"
    ) || country_or_target.trim().eq_ignore_ascii_case("israel")
}
