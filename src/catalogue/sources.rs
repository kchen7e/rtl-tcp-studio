use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
};

use calamine::{Data, DataType, Reader, open_workbook_auto_from_rs};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use serde_json::Value;
use zip::ZipArchive;

use crate::radio::{MAX_FREQUENCY_HZ, MIN_FREQUENCY_HZ};

use super::geography::*;
use super::model::*;

pub(super) const EIBI_SOURCE_ID: &str = "eibi";
pub(super) const EIBI_SOURCE_LABEL: &str = "EiBi shortwave schedules";
pub(super) const EIBI_SOURCE_URL: &str = "http://www.eibispace.de/";
pub(super) const EIBI_SCHEDULE_BASE: &str = "http://www.eibispace.de/dx";

pub(super) const AIRPORTS_SOURCE_ID: &str = "ourairports";
pub(super) const AIRPORTS_SOURCE_LABEL: &str = "OurAirports airport frequencies";
pub(super) const AIRPORTS_SOURCE_URL: &str = "https://ourairports.com/data/";
pub(super) const AIRPORTS_DATA_BASE: &str = "https://davidmegginson.github.io/ourairports-data";

pub(super) const ON_AIR_SOURCE_ID: &str = "onair";
pub(super) const ON_AIR_SOURCE_LABEL: &str = "OnAir community FM & DAB";
pub(super) const ON_AIR_SOURCE_URL: &str = "https://github.com/adswill/OnAir-channels";
pub(super) const ON_AIR_ARCHIVE_URL: &str =
    "https://codeload.github.com/adswill/OnAir-channels/zip/refs/heads/main";
pub(super) const ON_AIR_COUNTRIES_URL: &str =
    "https://raw.githubusercontent.com/adswill/OnAir-channels/main/countries.csv";

pub(super) const ACMA_SOURCE_ID: &str = "acma";
pub(super) const ACMA_SOURCE_LABEL: &str = "ACMA broadcast transmitters (Australia)";
pub(super) const ACMA_SOURCE_URL: &str =
    "https://www.acma.gov.au/list-transmitters-licence-broadcast";
pub(super) const ACMA_ARCHIVE_URL: &str =
    "https://www.acma.gov.au/sites/default/files/2026-10/BroadcastTransmitterExcel.zip";

pub(super) const FCC_SOURCE_ID: &str = "fcc";
pub(super) const FCC_SOURCE_LABEL: &str = "FCC licensed AM/FM (United States)";
pub(super) const FCC_SOURCE_URL: &str = "https://www.fcc.gov/media/radio/radio-broadcasting";
pub(super) const FCC_AM_URL: &str = "https://transition.fcc.gov/fcc-bin/amq?serv=AM&list=4";
pub(super) const FCC_FM_URL: &str = "https://transition.fcc.gov/fcc-bin/fmq?serv=FM&list=4";

pub(super) const FIXED_SOURCE_ID: &str = "ferrite_fixed";
pub(super) const FIXED_SOURCE_LABEL: &str = "Ferrite fixed channel sets";
pub(super) const FIXED_SOURCE_URL: &str = "https://data.ferritefw.dev/fixed/";
pub(super) const FIXED_INDEX_URL: &str = "https://data.ferritefw.dev/fixed/index.json";
pub(super) const FIXED_BASE_URL: &str = "https://data.ferritefw.dev/fixed";

pub(super) const REPEATERS_SOURCE_ID: &str = "hearham";
pub(super) const REPEATERS_SOURCE_LABEL: &str = "HearHam amateur repeaters";
pub(super) const REPEATERS_SOURCE_URL: &str = "https://hearham.com/repeaters";
pub(super) const REPEATERS_FEED_URL: &str = "https://hearham.com/api/repeaters/v1";
pub(super) const COUNTRY_BOUNDARIES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_0_countries.geojson";

pub(super) const SATELLITES_SOURCE_ID: &str = "ferrite_satellites";
pub(super) const SATELLITES_SOURCE_LABEL: &str = "Ferrite amateur satellites";
pub(super) const SATELLITES_SOURCE_URL: &str = "https://data.ferritefw.dev/satellites/";
pub(super) const SATELLITES_DATA_URL: &str = "https://data.ferritefw.dev/satellites/sats.json";

pub(super) async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("{url}: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{url}: HTTP {status}"));
    }
    response
        .text()
        .await
        .map_err(|error| format!("{url}: could not read body: {error}"))
}

pub(super) async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("{url}: {error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{url}: HTTP {status}"));
    }
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|error| format!("{url}: could not read body: {error}"))
}

pub(super) async fn fetch_eibi_entries(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<EntryRecord>, String> {
    let text = fetch_text(client, url).await?;
    parse_eibi_schedule(&text)
}

pub(super) async fn fetch_airport_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let countries_url = format!("{AIRPORTS_DATA_BASE}/countries.csv");
    let airports_url = format!("{AIRPORTS_DATA_BASE}/airports.csv");
    let frequencies_url = format!("{AIRPORTS_DATA_BASE}/airport-frequencies.csv");
    let (countries, airports, frequencies) = tokio::join!(
        fetch_text(client, &countries_url),
        fetch_text(client, &airports_url),
        fetch_text(client, &frequencies_url),
    );

    parse_airport_entries(&countries?, &airports?, &frequencies?)
}

pub(super) async fn fetch_onair_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let archive_url = ON_AIR_ARCHIVE_URL;
    let continents_url = format!("{AIRPORTS_DATA_BASE}/countries.csv");
    let (archive, countries, continents) = tokio::join!(
        fetch_bytes(client, archive_url),
        fetch_text(client, ON_AIR_COUNTRIES_URL),
        fetch_text(client, &continents_url),
    );

    parse_onair_entries(&archive?, &countries?, &continents?)
}

pub(super) fn parse_onair_entries(
    archive_bytes: &[u8],
    countries_csv: &str,
    continents_csv: &str,
) -> Result<Vec<EntryRecord>, String> {
    let country_names = parse_onair_country_names(countries_csv)?;
    let continents = parse_our_airports_continents(continents_csv)?;
    let mut archive = ZipArchive::new(Cursor::new(archive_bytes.to_vec()))
        .map_err(|error| format!("could not open OnAir archive: {error}"))?;
    let names: Vec<String> = archive
        .file_names()
        .filter_map(Result::ok)
        .map(|name| name.into_owned())
        .collect();

    let mut needed_cities = HashSet::new();
    for name in &names {
        for mode in ["fm", "dab"] {
            if let Some(code) = archive_mode_country(name, mode) {
                needed_cities.insert(code);
            }
        }
    }

    let mut cities = HashMap::new();
    for name in &names {
        let Some(code) = archive_mode_country(name, "cities") else {
            continue;
        };
        if !needed_cities.contains(&code) {
            continue;
        }
        let text = read_zip_text(&mut archive, name)?;
        match parse_onair_city_admin1(&text) {
            Ok(admin1) => {
                for (city, region) in admin1 {
                    cities.insert((code.clone(), city), region);
                }
            }
            Err(_) => continue,
        }
    }

    let mut entries = Vec::new();
    for name in &names {
        for (mode, service, service_label, modulation) in [
            ("fm", "fm_broadcast", "FM broadcast", "wfm"),
            ("dab", "dab", "DAB digital radio", "dab"),
        ] {
            let Some(code) = archive_mode_country(name, mode) else {
                continue;
            };
            if (mode == "fm" && matches!(code.as_str(), "AU" | "US"))
                || (mode == "dab" && code == "AU")
            {
                continue;
            }
            let text = read_zip_text(&mut archive, name)?;
            let country_name = country_names
                .get(&code)
                .cloned()
                .unwrap_or_else(|| code.clone());
            let continent = continents.get(&code).map(String::as_str).unwrap_or("");
            entries.extend(parse_onair_broadcast_file(
                &text,
                &code,
                &country_name,
                continent,
                service,
                service_label,
                modulation,
                &cities,
            )?);
        }
    }

    if entries.is_empty() {
        return Err("OnAir archive contained no usable broadcast entries".to_owned());
    }
    Ok(entries)
}

pub(super) fn parse_onair_country_names(text: &str) -> Result<HashMap<String, String>, String> {
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| format!("could not read OnAir country header: {error}"))?
        .clone();
    let iso_column = header_index(&headers, "iso2")?;
    let name_column = header_index(&headers, "name")?;
    let mut names = HashMap::new();
    for record in reader.records() {
        let record = record.map_err(|error| format!("could not read OnAir country: {error}"))?;
        let code = record
            .get(iso_column)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let name = record.get(name_column).unwrap_or("").trim();
        if !code.is_empty() && !name.is_empty() {
            names.insert(code, name.to_owned());
        }
    }
    Ok(names)
}

pub(super) fn parse_our_airports_continents(text: &str) -> Result<HashMap<String, String>, String> {
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| format!("could not read OurAirports country header: {error}"))?
        .clone();
    let code_column = header_index(&headers, "code")?;
    let continent_column = header_index(&headers, "continent")?;
    let mut continents = HashMap::new();
    for record in reader.records() {
        let record =
            record.map_err(|error| format!("could not read OurAirports country: {error}"))?;
        let code = record
            .get(code_column)
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let continent = record.get(continent_column).unwrap_or("").trim();
        if !code.is_empty() && !continent.is_empty() {
            continents.insert(code, continent.to_owned());
        }
    }
    Ok(continents)
}

pub(super) fn parse_onair_city_admin1(text: &str) -> Result<HashMap<String, String>, String> {
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| format!("could not read OnAir city header: {error}"))?
        .clone();
    let name_column = header_index(&headers, "name")?;
    let admin_column = header_index(&headers, "admin1")?;
    let mut admin1 = HashMap::new();
    for record in reader.records() {
        let record = record.map_err(|error| format!("could not read OnAir city: {error}"))?;
        let name = record.get(name_column).unwrap_or("").trim();
        if !name.is_empty() {
            admin1.insert(
                name.to_owned(),
                record.get(admin_column).unwrap_or("").trim().to_owned(),
            );
        }
    }
    Ok(admin1)
}

pub(super) fn archive_mode_country(name: &str, mode: &str) -> Option<String> {
    let marker = format!("/{mode}/");
    let file_name = name.split_once(&marker)?.1;
    let code = file_name.strip_suffix(".csv")?;
    if code.len() == 2
        && code
            .chars()
            .all(|character| character.is_ascii_alphabetic())
    {
        Some(code.to_ascii_uppercase())
    } else {
        None
    }
}

pub(super) fn read_zip_text(
    archive: &mut ZipArchive<Cursor<Vec<u8>>>,
    name: &str,
) -> Result<String, String> {
    let mut file = archive
        .by_name(name)
        .map_err(|error| format!("could not open {name} in archive: {error}"))?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|error| format!("could not read {name} from archive: {error}"))?;
    Ok(text)
}

pub(super) fn read_zip_bytes(
    archive: &mut ZipArchive<Cursor<Vec<u8>>>,
    name: &str,
) -> Result<Vec<u8>, String> {
    let mut file = archive
        .by_name(name)
        .map_err(|error| format!("could not open {name} in archive: {error}"))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| format!("could not read {name} from archive: {error}"))?;
    Ok(bytes)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn parse_onair_broadcast_file(
    text: &str,
    country_code_in: &str,
    country_name: &str,
    continent: &str,
    service: &'static str,
    service_label: &'static str,
    modulation: &'static str,
    cities: &HashMap<(String, String), String>,
) -> Result<Vec<EntryRecord>, String> {
    let mut reader = csv::Reader::from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|error| format!("could not read OnAir broadcast header: {error}"))?
        .clone();
    let city_column = header_index(&headers, "city")?;
    let frequency_column = header_index(&headers, "freq_mhz")?;
    let bandwidth_column = header_index(&headers, "bw_mhz")?;
    let standard_column = header_index(&headers, "standard")?;
    let network_column = header_index(&headers, "network")?;
    let services_column = header_index(&headers, "services")?;
    let reports_column = header_index(&headers, "reports")?;
    let last_seen_column = header_index(&headers, "last_seen")?;

    let (country, country_code, subdivision) = normalise_place(country_code_in, country_name);
    if is_excluded_place(country_code_in, country_name) {
        return Ok(Vec::new());
    }
    let (region, region_label) = continent_region(continent);
    let mut entries = Vec::new();

    for record in reader.records() {
        let record =
            record.map_err(|error| format!("could not read OnAir broadcast row: {error}"))?;
        let Ok(frequency_mhz) = record
            .get(frequency_column)
            .unwrap_or("")
            .trim()
            .parse::<f64>()
        else {
            continue;
        };
        let frequency_hz = (frequency_mhz * 1_000_000.0).round() as i64;
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let city = record.get(city_column).unwrap_or("").trim();
        let standard = record.get(standard_column).unwrap_or("").trim();
        let network = record.get(network_column).unwrap_or("").trim();
        let services = record.get(services_column).unwrap_or("").trim();
        let admin1 = cities
            .get(&(country_code_in.to_ascii_uppercase(), city.to_owned()))
            .map(String::as_str)
            .unwrap_or("");
        let place = if admin1.is_empty() {
            city.to_owned()
        } else {
            format!("{city}, {admin1}")
        };

        let first_service = services
            .split('|')
            .map(str::trim)
            .find(|value| !value.is_empty())
            .unwrap_or("");
        let title = if !network.is_empty() {
            network.to_owned()
        } else if !first_service.is_empty() {
            format!("{first_service} · {:.3} MHz", frequency_mhz)
        } else {
            format!("{} {:.3} MHz", standard, frequency_mhz)
        };
        let subtitle = if place.is_empty() {
            standard.to_owned()
        } else {
            format!("{standard} · {place}")
        };

        let mut details = Vec::new();
        if !services.is_empty() {
            details.push(format!("Services: {}", services.replace('|', ", ")));
        }
        let bandwidth = record.get(bandwidth_column).unwrap_or("").trim();
        if !bandwidth.is_empty() {
            details.push(format!("Bandwidth {bandwidth} MHz"));
        }
        let reports = record.get(reports_column).unwrap_or("").trim();
        if !reports.is_empty() {
            details.push(format!("{reports} scan reports"));
        }
        let last_seen = record.get(last_seen_column).unwrap_or("").trim();
        if !last_seen.is_empty() {
            details.push(format!("Last seen {last_seen}"));
        }

        entries.push(EntryRecord {
            source: ON_AIR_SOURCE_ID,
            service,
            service_label,
            region,
            region_label,
            country: country.clone(),
            country_code: country_code.clone(),
            subdivision: subdivision.clone(),
            title: truncate_chars(&title, 120),
            subtitle: Some(subtitle),
            frequency_hz,
            modulation,
            time_utc: None,
            days: None,
            language: None,
            location: (!place.is_empty()).then_some(place),
            details: (!details.is_empty()).then(|| truncate_chars(&details.join(" · "), 500)),
        });
    }

    Ok(entries)
}

pub(super) fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>()
        + "…"
}

pub(super) async fn fetch_acma_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let archive = fetch_bytes(client, ACMA_ARCHIVE_URL).await?;
    parse_acma_entries(&archive)
}

pub(super) fn parse_acma_entries(zip_bytes: &[u8]) -> Result<Vec<EntryRecord>, String> {
    let mut archive = ZipArchive::new(Cursor::new(zip_bytes.to_vec()))
        .map_err(|error| format!("could not open ACMA archive: {error}"))?;
    let workbook_name = archive
        .file_names()
        .filter_map(Result::ok)
        .find(|name| name.ends_with(".xlsx"))
        .map(|name| name.into_owned())
        .ok_or_else(|| "ACMA archive did not contain a workbook".to_owned())?;
    let workbook_bytes = read_zip_bytes(&mut archive, &workbook_name)?;
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(workbook_bytes))
        .map_err(|error| format!("could not open ACMA workbook: {error}"))?;

    let am_range = workbook
        .worksheet_range("AM")
        .map_err(|error| format!("could not read ACMA AM sheet: {error}"))?;
    let fm_range = workbook
        .worksheet_range("FM")
        .map_err(|error| format!("could not read ACMA FM sheet: {error}"))?;
    let dab_range = workbook
        .worksheet_range("DR")
        .map_err(|error| format!("could not read ACMA DAB sheet: {error}"))?;

    let mut entries =
        parse_acma_am_fm_sheet(&am_range, true, "am_broadcast", "AM broadcast", "am")?;
    entries.extend(parse_acma_am_fm_sheet(
        &fm_range,
        false,
        "fm_broadcast",
        "FM broadcast",
        "wfm",
    )?);
    entries.extend(parse_acma_dab_sheet(&dab_range)?);

    if entries.is_empty() {
        return Err("ACMA workbook contained no usable broadcast entries".to_owned());
    }
    Ok(entries)
}

pub(super) fn calamine_text(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(value) => value.trim().to_owned(),
        Data::Int(value) => value.to_string(),
        Data::Float(value) if value.fract() == 0.0 => format!("{value:.0}"),
        Data::Float(value) => value.to_string(),
        Data::Bool(value) => value.to_string(),
        _ => cell.as_string().unwrap_or_default().trim().to_owned(),
    }
}

type AcmaSheet<'a> = (HashMap<String, usize>, Vec<&'a [Data]>);

pub(super) fn acma_headers<'a>(range: &'a calamine::Range<Data>) -> Result<AcmaSheet<'a>, String> {
    let mut rows = range.rows();
    let header = rows
        .next()
        .ok_or_else(|| "ACMA worksheet was empty".to_owned())?;
    let mut headers = HashMap::new();
    for (index, cell) in header.iter().enumerate() {
        headers.entry(calamine_text(cell)).or_insert(index);
    }
    Ok((headers, rows.collect()))
}

pub(super) fn acma_text(row: &[Data], headers: &HashMap<String, usize>, names: &[&str]) -> String {
    for name in names {
        let Some(index) = headers.get(*name) else {
            continue;
        };
        let Some(cell) = row.get(*index) else {
            continue;
        };
        let text = calamine_text(cell);
        if !text.is_empty() {
            return text;
        }
    }
    String::new()
}

pub(super) fn parse_acma_am_fm_sheet(
    range: &calamine::Range<Data>,
    frequency_in_khz: bool,
    service: &'static str,
    service_label: &'static str,
    modulation: &'static str,
) -> Result<Vec<EntryRecord>, String> {
    let (headers, rows) = acma_headers(range)?;
    let frequency_column_name = if frequency_in_khz {
        "Frequency(kHz)"
    } else {
        "Frequency(MHz)"
    };
    let frequency_column = *headers
        .get(frequency_column_name)
        .ok_or_else(|| format!("ACMA sheet was missing {frequency_column_name}"))?;
    let (region, region_label) = continent_region("OC");
    let mut seen = HashSet::new();
    let mut entries = Vec::new();

    for row in rows {
        if !acma_text(row, &headers, &["Status"]).eq_ignore_ascii_case("issued") {
            continue;
        }
        let Some(frequency) = row.get(frequency_column).and_then(DataType::as_f64) else {
            continue;
        };
        let frequency_hz = if frequency_in_khz {
            (frequency * 1_000.0).round() as i64
        } else {
            (frequency * 1_000_000.0).round() as i64
        };
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let area = acma_text(row, &headers, &["Area Served"]);
        let callsign = acma_text(row, &headers, &["Callsign"]);
        let purpose = acma_text(row, &headers, &["Purpose"]);
        let state = acma_text(row, &headers, &["State"]);
        let dedupe_key = format!("{area}\u{1f}{callsign}\u{1f}{frequency_hz}\u{1f}{purpose}");
        if !seen.insert(dedupe_key) {
            continue;
        }

        let site = acma_text(row, &headers, &["Site Name", "Site name"]);
        let power = acma_text(row, &headers, &["Transmitter Power (W)", "Maximum ERP (W)"]);
        let licence_area = acma_text(row, &headers, &["Licence Area", "Licence Area Name"]);
        let location = if state.is_empty() {
            area.clone()
        } else {
            format!("{area}, {state}")
        };
        let title = if callsign.is_empty() {
            area.clone()
        } else {
            format!("{callsign} · {area}")
        };
        let subtitle_parts: Vec<String> = [purpose, state]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        let mut detail_parts = Vec::new();
        if !site.is_empty() {
            detail_parts.push(format!("Site: {site}"));
        }
        if !power.is_empty() {
            detail_parts.push(format!("Power: {power} W"));
        }
        if !licence_area.is_empty() {
            detail_parts.push(format!("Licence area: {licence_area}"));
        }

        entries.push(EntryRecord {
            source: ACMA_SOURCE_ID,
            service,
            service_label,
            region,
            region_label,
            country: "Australia".to_owned(),
            country_code: "AU".to_owned(),
            subdivision: None,
            title: truncate_chars(&title, 120),
            subtitle: (!subtitle_parts.is_empty())
                .then(|| truncate_chars(&subtitle_parts.join(" · "), 200)),
            frequency_hz,
            modulation,
            time_utc: None,
            days: None,
            language: None,
            location: (!location.is_empty()).then_some(location),
            details: (!detail_parts.is_empty())
                .then(|| truncate_chars(&detail_parts.join(" · "), 500)),
        });
    }

    Ok(entries)
}

pub(super) fn parse_acma_dab_sheet(
    range: &calamine::Range<Data>,
) -> Result<Vec<EntryRecord>, String> {
    let (headers, rows) = acma_headers(range)?;
    let frequency_column = *headers
        .get("Frequency(MHz)")
        .ok_or_else(|| "ACMA DAB sheet was missing Frequency(MHz)".to_owned())?;
    let (region, region_label) = continent_region("OC");
    let mut entries = Vec::new();

    for row in rows {
        if !acma_text(row, &headers, &["Status"]).eq_ignore_ascii_case("issued") {
            continue;
        }
        let Some(frequency) = row.get(frequency_column).and_then(DataType::as_f64) else {
            continue;
        };
        let frequency_hz = (frequency * 1_000_000.0).round() as i64;
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let area = acma_text(row, &headers, &["Area Served"]);
        let block = acma_text(row, &headers, &["Frequency Block"]);
        let state = acma_text(row, &headers, &["State"]);
        let purpose = acma_text(row, &headers, &["Purpose"]);
        let site = acma_text(row, &headers, &["Site Name", "Site name"]);
        let power = acma_text(row, &headers, &["Maximum ERP (W)"]);
        let location = if state.is_empty() {
            area.clone()
        } else {
            format!("{area}, {state}")
        };
        let title = if block.is_empty() {
            format!("DAB · {area}")
        } else {
            format!("DAB block {block} · {area}")
        };
        let subtitle = if purpose.is_empty() {
            "Digital radio multiplex".to_owned()
        } else {
            format!("Digital radio multiplex · {purpose}")
        };
        let mut detail_parts = Vec::new();
        if !site.is_empty() {
            detail_parts.push(format!("Site: {site}"));
        }
        if !power.is_empty() {
            detail_parts.push(format!("Power: {power} W"));
        }

        entries.push(EntryRecord {
            source: ACMA_SOURCE_ID,
            service: "dab",
            service_label: "DAB digital radio",
            region,
            region_label,
            country: "Australia".to_owned(),
            country_code: "AU".to_owned(),
            subdivision: None,
            title: truncate_chars(&title, 120),
            subtitle: Some(subtitle),
            frequency_hz,
            modulation: "dab",
            time_utc: None,
            days: None,
            language: None,
            location: (!location.is_empty()).then_some(location),
            details: (!detail_parts.is_empty())
                .then(|| truncate_chars(&detail_parts.join(" · "), 500)),
        });
    }

    Ok(entries)
}

pub(super) async fn fetch_fcc_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let (am_text, fm_text) = tokio::join!(
        fetch_text(client, FCC_AM_URL),
        fetch_text(client, FCC_FM_URL),
    );
    let mut entries = parse_fcc_text(&am_text?, true)?;
    entries.extend(parse_fcc_text(&fm_text?, false)?);
    if entries.is_empty() {
        return Err("FCC queries contained no usable licensed US broadcast entries".to_owned());
    }
    Ok(entries)
}

pub(super) fn parse_fcc_text(text: &str, is_am: bool) -> Result<Vec<EntryRecord>, String> {
    let (service, service_label, modulation) = if is_am {
        ("am_broadcast", "AM broadcast", "am")
    } else {
        ("fm_broadcast", "FM broadcast", "wfm")
    };
    let expected_service = if is_am { "AM" } else { "FM" };
    let (region, region_label) = continent_region("NA");
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    for line in text.lines() {
        let fields: Vec<&str> = line.split('|').collect();
        if fields.len() < 28 {
            continue;
        }
        if fields[3].trim() != expected_service
            || fields[9].trim() != "LIC"
            || fields[12].trim() != "US"
        {
            continue;
        }
        let Some(frequency) = fields[2]
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<f64>().ok())
        else {
            continue;
        };
        let frequency_hz = if is_am {
            (frequency * 1_000.0).round() as i64
        } else {
            (frequency * 1_000_000.0).round() as i64
        };
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let callsign = fields[1].trim();
        let city = fields[10].trim();
        let state = fields[11].trim();
        let dedupe_key = format!("{callsign}\u{1f}{frequency_hz}\u{1f}{city}\u{1f}{state}");
        if !seen.insert(dedupe_key) {
            continue;
        }

        let title = if callsign.is_empty() {
            format!("{city} · {frequency} {}", if is_am { "kHz" } else { "MHz" })
        } else {
            format!("{callsign} · {city}")
        };
        let location = if state.is_empty() {
            city.to_owned()
        } else {
            format!("{city}, {state}")
        };
        let licence = fields[27].trim();
        let power = fields[14].trim();
        let mut detail_parts = Vec::new();
        if is_am {
            let hours = fields[6].trim();
            if !hours.is_empty() {
                detail_parts.push(hours.to_owned());
            }
        } else {
            let class = fields[7].trim();
            if !class.is_empty() {
                detail_parts.push(format!("Class {class}"));
            }
        }
        if !power.is_empty() && power != "-" {
            detail_parts.push(format!("Power: {power}"));
        }
        if !licence.is_empty() && licence != "-" {
            detail_parts.push(format!("Licensee: {licence}"));
        }

        entries.push(EntryRecord {
            source: FCC_SOURCE_ID,
            service,
            service_label,
            region,
            region_label,
            country: "United States".to_owned(),
            country_code: "US".to_owned(),
            subdivision: None,
            title: truncate_chars(&title, 120),
            subtitle: (!state.is_empty()).then(|| format!("Licensed US station · {state}")),
            frequency_hz,
            modulation,
            time_utc: None,
            days: None,
            language: None,
            location: (!location.is_empty()).then_some(location),
            details: (!detail_parts.is_empty())
                .then(|| truncate_chars(&detail_parts.join(" · "), 400)),
        });
    }

    if entries.is_empty() {
        return Err(format!(
            "FCC {} query contained no usable licensed US entries",
            if is_am { "AM" } else { "FM" }
        ));
    }
    Ok(entries)
}

pub(super) async fn fetch_fixed_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let (index_text, country_text) = tokio::join!(
        fetch_text(client, FIXED_INDEX_URL),
        fetch_text(client, ON_AIR_COUNTRIES_URL),
    );
    let index: Value = serde_json::from_str(&index_text?)
        .map_err(|error| format!("could not decode Ferrite fixed index: {error}"))?;
    let country_names = parse_onair_country_names(&country_text?)?;
    let regions = index
        .get("regions")
        .and_then(Value::as_object)
        .ok_or_else(|| "Ferrite fixed index did not contain regions".to_owned())?;

    let mut entries = Vec::new();
    for (code, metadata) in regions {
        let file = metadata
            .get("file")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("Ferrite fixed region {code} had no file"))?;
        let region_name = metadata.get("name").and_then(Value::as_str).unwrap_or(code);
        let text = fetch_text(client, &format!("{FIXED_BASE_URL}/{file}")).await?;
        let region_data: Value = serde_json::from_str(&text)
            .map_err(|error| format!("could not decode Ferrite region {code}: {error}"))?;
        entries.extend(parse_fixed_region(
            &region_data,
            code,
            region_name,
            &country_names,
        )?);
    }

    if entries.is_empty() {
        return Err("Ferrite fixed sets contained no usable entries".to_owned());
    }
    Ok(entries)
}

pub(super) fn fixed_region_info(
    code: &str,
    name: &str,
) -> (&'static str, &'static str, String, String) {
    match code {
        "US" => (
            "north-america",
            "North America",
            "United States".to_owned(),
            "US".to_owned(),
        ),
        "CA" => (
            "north-america",
            "North America",
            "Canada".to_owned(),
            "CA".to_owned(),
        ),
        "UK" => (
            "europe",
            "Europe",
            "United Kingdom".to_owned(),
            "GB".to_owned(),
        ),
        "EU" => ("europe", "Europe", name.to_owned(), "EU".to_owned()),
        "AU" => (
            "oceania",
            "Oceania",
            "Australia".to_owned(),
            "AU".to_owned(),
        ),
        "NZ" => (
            "oceania",
            "Oceania",
            "New Zealand".to_owned(),
            "NZ".to_owned(),
        ),
        "JP" => ("asia", "Asia", "Japan".to_owned(), "JP".to_owned()),
        "CN" => ("asia", "Asia", "China".to_owned(), "CN".to_owned()),
        "PH" => ("asia", "Asia", "Philippines".to_owned(), "PH".to_owned()),
        "LA" => (
            "latin-america",
            "Latin America",
            "Latin America".to_owned(),
            "LA".to_owned(),
        ),
        "OTHER" => (
            "global",
            "Global",
            "International".to_owned(),
            "INT".to_owned(),
        ),
        _ => ("other", "Other", name.to_owned(), code.to_owned()),
    }
}

pub(super) fn fixed_service(category: &str) -> (&'static str, &'static str) {
    match category {
        "amateur" => ("amateur", "Amateur radio"),
        "licence-free" => ("licence_free", "Licence-free / CB"),
        "marine" => ("marine", "Marine"),
        "weather" => ("weather", "Weather"),
        "aviation" => ("aviation", "Aviation"),
        "satellite" => ("satellite", "Satellites"),
        "rail" => ("rail", "Rail"),
        "emergency" => ("emergency", "Emergency services"),
        "business" => ("business", "Business / PMR"),
        _ => ("other", "Other channels"),
    }
}

pub(super) fn parse_fixed_region(
    region_data: &Value,
    region_code: &str,
    region_name: &str,
    country_names: &HashMap<String, String>,
) -> Result<Vec<EntryRecord>, String> {
    let (region, region_label, default_country, default_code) =
        fixed_region_info(region_code, region_name);
    let mut entries = Vec::new();

    let sets = region_data
        .get("sets")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("Ferrite region {region_code} had no sets"))?;
    for set in sets {
        let set_name = set
            .get("displayName")
            .or_else(|| set.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("Fixed channel set");
        let description = set.get("description").and_then(Value::as_str).unwrap_or("");
        let category = set
            .get("category")
            .and_then(Value::as_str)
            .unwrap_or("other");
        let (service, service_label) = fixed_service(category);
        let default_mode = set
            .get("defaultMode")
            .and_then(Value::as_str)
            .unwrap_or("Analog");
        let modulation = if default_mode.eq_ignore_ascii_case("AM") {
            "am"
        } else {
            "nfm"
        };

        let listed_codes = set
            .get("countries")
            .and_then(Value::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(|value| value.split('-').next())
                    .map(str::to_ascii_uppercase)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let listed_countries = listed_codes
            .iter()
            .map(|code| {
                country_names
                    .get(code)
                    .cloned()
                    .unwrap_or_else(|| code.clone())
            })
            .collect::<Vec<_>>();

        let groups: Vec<(String, String, Option<String>)> = if listed_codes.is_empty() {
            vec![(default_country.clone(), default_code.clone(), None)]
        } else {
            listed_codes
                .iter()
                .zip(listed_countries.iter())
                .map(|(code, name)| {
                    let (country, country_code, subdivision) = normalise_place(code, name);
                    (country, country_code, subdivision)
                })
                .filter(|(country, country_code, _)| !is_excluded_place(country_code, country))
                .collect()
        };

        let frequencies = set
            .get("frequencies")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("Ferrite set {set_name} had no frequencies"))?;
        for frequency in frequencies {
            let Some(rx_mhz) = frequency.get("rx").and_then(Value::as_f64) else {
                continue;
            };
            let frequency_hz = (rx_mhz * 1_000_000.0).round() as i64;
            if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
                continue;
            }
            let channel_name = frequency
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Fixed channel");
            let note = frequency.get("note").and_then(Value::as_str).unwrap_or("");
            let mut detail_parts = Vec::new();
            if !description.is_empty() {
                detail_parts.push(description.to_owned());
            }
            if !note.is_empty() {
                detail_parts.push(note.to_owned());
            }
            if let Some(tx_mhz) = frequency.get("tx").and_then(Value::as_f64)
                && (tx_mhz - rx_mhz).abs() > 0.000_5
            {
                detail_parts.push(format!("Transmit {tx_mhz:.5} MHz"));
            }
            if let Some(tone) = frequency.get("ctcss").and_then(Value::as_f64) {
                detail_parts.push(format!("CTCSS {tone:.1} Hz"));
            }
            if let Some(tone) = frequency.get("dcs").and_then(Value::as_u64) {
                detail_parts.push(format!("DCS {tone:03}"));
            }
            if frequency
                .get("rxOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                detail_parts.push("Receive-only".to_owned());
            }
            if listed_countries.len() > 1 {
                detail_parts.push(format!("Applies to: {}", listed_countries.join(", ")));
            }
            let details =
                (!detail_parts.is_empty()).then(|| truncate_chars(&detail_parts.join(" · "), 500));

            for (country, country_code, subdivision) in &groups {
                entries.push(EntryRecord {
                    source: FIXED_SOURCE_ID,
                    service,
                    service_label,
                    region,
                    region_label,
                    country: country.clone(),
                    country_code: country_code.clone(),
                    subdivision: subdivision.clone(),
                    title: truncate_chars(channel_name, 120),
                    subtitle: Some(truncate_chars(set_name, 200)),
                    frequency_hz,
                    modulation,
                    time_utc: None,
                    days: None,
                    language: None,
                    location: None,
                    details: details.clone(),
                });
            }
        }
    }

    Ok(entries)
}

pub(super) async fn fetch_repeater_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let (feed, boundaries, countries) = tokio::join!(
        fetch_text(client, REPEATERS_FEED_URL),
        fetch_text(client, COUNTRY_BOUNDARIES_URL),
        fetch_text(client, ON_AIR_COUNTRIES_URL),
    );
    let country_names = parse_onair_country_names(&countries?)?;
    parse_repeater_feed(&feed?, &boundaries?, &country_names)
}

pub(super) fn parse_repeater_feed(
    feed_text: &str,
    boundary_text: &str,
    country_names: &HashMap<String, String>,
) -> Result<Vec<EntryRecord>, String> {
    let feed: Value = serde_json::from_str(feed_text)
        .map_err(|error| format!("could not decode HearHam feed: {error}"))?;
    let stations = feed
        .as_array()
        .ok_or_else(|| "HearHam feed was not an array".to_owned())?;
    let boundaries = parse_country_boundaries(boundary_text, country_names)?;
    let mut entries = Vec::new();

    for station in stations {
        if station.get("operational").and_then(Value::as_i64) != Some(1) {
            continue;
        }
        let mode = station
            .get("mode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !mode.to_ascii_uppercase().contains("FM") {
            continue;
        }
        let Some(frequency_hz) = station.get("frequency").and_then(Value::as_i64) else {
            continue;
        };
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }
        let Some(latitude) = station.get("latitude").and_then(Value::as_f64) else {
            continue;
        };
        let Some(longitude) = station.get("longitude").and_then(Value::as_f64) else {
            continue;
        };
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            continue;
        }

        let callsign = station
            .get("callsign")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let city = station
            .get("city")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let title = if callsign.is_empty() {
            if city.is_empty() {
                format!("{:.4} MHz repeater", frequency_hz as f64 / 1_000_000.0)
            } else {
                city.to_owned()
            }
        } else {
            callsign.to_owned()
        };
        let description = station
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut detail_parts = Vec::new();
        if let Some(offset) = station.get("offset").and_then(Value::as_i64)
            && offset != 0
        {
            detail_parts.push(format!("Offset {:+.4} MHz", offset as f64 / 1_000_000.0));
        }
        let encode = station
            .get("encode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let decode = station
            .get("decode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !encode.is_empty() {
            detail_parts.push(format!("CTCSS encode {encode} Hz"));
        }
        if !decode.is_empty() && decode != encode {
            detail_parts.push(format!("CTCSS decode {decode} Hz"));
        }
        if !description.is_empty() {
            detail_parts.push(description);
        }

        let (country, country_code, subdivision, region, region_label) =
            match lookup_country(&boundaries, longitude, latitude)
                .or_else(|| lookup_country_from_text(&boundaries, city))
            {
                Some(boundary) => (
                    boundary.country.clone(),
                    boundary.country_code.clone(),
                    boundary.subdivision.clone(),
                    boundary.region,
                    boundary.region_label,
                ),
                None => (
                    "Unknown".to_owned(),
                    "UNKNOWN".to_owned(),
                    None,
                    "other",
                    "Other",
                ),
            };
        if is_excluded_place(&country_code, &country) {
            continue;
        }
        let subtitle = if city.is_empty() {
            format!("Amateur repeater · {mode}")
        } else {
            format!("Amateur repeater · {mode} · {city}")
        };

        entries.push(EntryRecord {
            source: REPEATERS_SOURCE_ID,
            service: "amateur",
            service_label: "Amateur radio",
            region,
            region_label,
            country,
            country_code,
            subdivision,
            title: truncate_chars(&title, 120),
            subtitle: Some(truncate_chars(&subtitle, 200)),
            frequency_hz,
            modulation: "nfm",
            time_utc: None,
            days: None,
            language: None,
            location: (!city.is_empty()).then(|| truncate_chars(city, 120)),
            details: (!detail_parts.is_empty())
                .then(|| truncate_chars(&detail_parts.join(" · "), 500)),
        });
    }

    if entries.is_empty() {
        return Err("HearHam feed contained no usable analogue repeaters".to_owned());
    }
    Ok(entries)
}

pub(super) async fn fetch_satellite_entries(
    client: &reqwest::Client,
) -> Result<Vec<EntryRecord>, String> {
    let text = fetch_text(client, SATELLITES_DATA_URL).await?;
    parse_satellites(&text)
}

pub(super) fn parse_satellites(text: &str) -> Result<Vec<EntryRecord>, String> {
    let document: Value = serde_json::from_str(text)
        .map_err(|error| format!("could not decode satellite data: {error}"))?;
    let satellites = document
        .get("satellites")
        .and_then(Value::as_array)
        .ok_or_else(|| "satellite data had no satellites".to_owned())?;
    let mut entries = Vec::new();

    for satellite in satellites {
        let name = satellite
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Amateur satellite");
        let short_name = satellite
            .get("short")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(name);
        let status = satellite
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(transmitters) = satellite.get("transmitters").and_then(Value::as_array) else {
            continue;
        };

        for transmitter in transmitters {
            let description = transmitter
                .get("desc")
                .and_then(Value::as_str)
                .unwrap_or("Amateur satellite transmitter");
            let mode = transmitter
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("FM");
            let Some(downlink) = transmitter.get("down").and_then(Value::as_array) else {
                continue;
            };
            let Some(downlink_low) = downlink.first().and_then(Value::as_i64) else {
                continue;
            };
            let downlink_high = downlink
                .get(1)
                .and_then(Value::as_i64)
                .unwrap_or(downlink_low);
            if downlink_low < MIN_FREQUENCY_HZ as i64 || downlink_low > MAX_FREQUENCY_HZ as i64 {
                continue;
            }

            let mut detail_parts = vec![format!("Mode {mode}")];
            if downlink_high != downlink_low {
                detail_parts.push(format!(
                    "Downlink {:.4}–{:.4} MHz",
                    downlink_low as f64 / 1_000_000.0,
                    downlink_high as f64 / 1_000_000.0
                ));
            }
            if let Some(tone) = transmitter
                .get("tone")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
            {
                detail_parts.push(format!("CTCSS {tone} Hz"));
            }
            if let Some(uplink) = transmitter.get("up").and_then(Value::as_array)
                && let Some(low) = uplink.first().and_then(Value::as_i64)
            {
                let high = uplink.get(1).and_then(Value::as_i64).unwrap_or(low);
                detail_parts.push(if low == high {
                    format!("Uplink {:.4} MHz", low as f64 / 1_000_000.0)
                } else {
                    format!(
                        "Uplink {:.4}–{:.4} MHz",
                        low as f64 / 1_000_000.0,
                        high as f64 / 1_000_000.0
                    )
                });
            }
            if !status.is_empty() {
                detail_parts.push(format!("Status {status}"));
            }
            detail_parts.push("Pass times vary".to_owned());

            entries.push(EntryRecord {
                source: SATELLITES_SOURCE_ID,
                service: "satellite",
                service_label: "Satellites",
                region: "global",
                region_label: "Global",
                country: "International".to_owned(),
                country_code: "INT".to_owned(),
                subdivision: None,
                title: truncate_chars(&format!("{short_name} · {description}"), 140),
                subtitle: Some(format!("Amateur satellite · {name} · {mode}")),
                frequency_hz: downlink_low,
                modulation: if mode.eq_ignore_ascii_case("FM") {
                    "nfm"
                } else {
                    "aprs"
                },
                time_utc: None,
                days: None,
                language: None,
                location: None,
                details: Some(truncate_chars(&detail_parts.join(" · "), 500)),
            });
        }
    }

    if entries.is_empty() {
        return Err("satellite data contained no usable transponders".to_owned());
    }
    Ok(entries)
}

pub(super) fn eibi_schedule_url(now: DateTime<Utc>) -> String {
    let year = now.year();
    let today = now.date_naive();
    let summer_start = last_sunday(year, 3);
    let winter_start = last_sunday(year, 10);

    let (season, season_year) = if today >= winter_start {
        ('b', year)
    } else if today >= summer_start {
        ('a', year)
    } else {
        ('b', year - 1)
    };

    format!(
        "{EIBI_SCHEDULE_BASE}/sked-{season}{:02}.csv",
        season_year.rem_euclid(100)
    )
}

pub(super) fn last_sunday(year: i32, month: u32) -> NaiveDate {
    let first_of_next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .expect("valid month");
    let last_day = first_of_next_month
        .pred_opt()
        .expect("valid preceding date");
    let days_since_sunday = last_day.weekday().num_days_from_sunday();
    last_day - Duration::days(i64::from(days_since_sunday))
}

pub(super) fn parse_eibi_schedule(text: &str) -> Result<Vec<EntryRecord>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(b';')
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut records = reader.records();
    if records.next().is_none() {
        return Err("EiBi schedule was empty".to_owned());
    }

    let mut entries = Vec::new();
    for record in records {
        let record =
            record.map_err(|error| format!("could not parse EiBi schedule row: {error}"))?;
        if record.len() < 11 {
            continue;
        }

        let Ok(khz) = record.get(0).unwrap_or("").trim().parse::<f64>() else {
            continue;
        };
        let frequency_hz = (khz * 1_000.0).round() as i64;
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let persistence = record
            .get(8)
            .and_then(|value| value.trim().parse::<u16>().ok())
            .unwrap_or(1);
        if persistence == 8 || persistence >= 90 {
            continue;
        }

        let time_utc = record.get(1).unwrap_or("").trim().to_owned();
        let days = record.get(2).unwrap_or("").trim().to_owned();
        let itu = record.get(3).unwrap_or("").trim().to_owned();
        let station = record.get(4).unwrap_or("").trim().to_owned();
        let language = record.get(5).unwrap_or("").trim().to_owned();
        let target = record.get(6).unwrap_or("").trim().to_owned();
        let site = record.get(7).unwrap_or("").trim().to_owned();
        if station.is_empty() || time_utc.is_empty() {
            continue;
        }
        if is_excluded_place(&itu, &target) {
            continue;
        }
        if language.to_ascii_uppercase().starts_with("-HF")
            || language.to_ascii_uppercase().starts_with("-TY")
            || language.to_ascii_uppercase().starts_with("-EC")
        {
            continue;
        }

        let (region, region_label) = target_region(&target);
        let origin_label = itu_country_label(&itu);
        let (country, country_code, subdivision) = normalise_place(&itu, &origin_label);
        let modulation = if language.to_ascii_uppercase().contains("CW")
            || days.to_ascii_uppercase().contains("CW")
        {
            "cw"
        } else if days.to_ascii_uppercase().contains("USB") {
            "usb"
        } else if days.to_ascii_uppercase().contains("LSB") {
            "lsb"
        } else {
            "am"
        };
        let subtitle_parts = [
            Some(format!("Target {}", target_label(&target))),
            (!language.is_empty()).then(|| format!("Language {language}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let detail_parts = [
            (!itu.is_empty())
                .then(|| format!("Origin {}", subdivision.as_deref().unwrap_or(&origin_label))),
            (!site.is_empty()).then(|| format!("Transmitter site {site}")),
            (persistence == 6).then(|| {
                format!(
                    "Valid {} to {}",
                    record.get(9).unwrap_or("").trim(),
                    record.get(10).unwrap_or("").trim()
                )
            }),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();

        entries.push(EntryRecord {
            source: EIBI_SOURCE_ID,
            service: "shortwave",
            service_label: "Shortwave",
            region,
            region_label,
            country,
            country_code,
            subdivision,
            title: station,
            subtitle: (!subtitle_parts.is_empty()).then(|| subtitle_parts.join(" · ")),
            frequency_hz,
            modulation,
            time_utc: Some(time_utc),
            days: Some(if days.is_empty() {
                "Daily".to_owned()
            } else {
                days
            }),
            language: (!language.is_empty()).then_some(language),
            location: (!site.is_empty()).then_some(site),
            details: (!detail_parts.is_empty()).then(|| detail_parts.join(" · ")),
        });
    }

    if entries.is_empty() {
        return Err("EiBi schedule contained no usable entries".to_owned());
    }
    Ok(entries)
}

#[derive(Clone)]
struct AirportDetails {
    name: String,
    ident: String,
    municipality: Option<String>,
    country_code: String,
    continent: String,
}

pub(super) fn parse_airport_entries(
    countries_csv: &str,
    airports_csv: &str,
    frequencies_csv: &str,
) -> Result<Vec<EntryRecord>, String> {
    let mut country_reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(countries_csv.as_bytes());
    let country_header = country_reader
        .headers()
        .map_err(|error| format!("could not read OurAirports country header: {error}"))?
        .clone();
    let country_code_column = header_index(&country_header, "code")?;
    let country_name_column = header_index(&country_header, "name")?;
    let continent_column = header_index(&country_header, "continent")?;
    let mut countries = HashMap::new();
    for record in country_reader.records() {
        let record =
            record.map_err(|error| format!("could not read OurAirports country: {error}"))?;
        let code = record.get(country_code_column).unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        countries.insert(
            code.to_owned(),
            (
                record
                    .get(country_name_column)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
                record.get(continent_column).unwrap_or("").trim().to_owned(),
            ),
        );
    }

    let mut airport_reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(airports_csv.as_bytes());
    let airport_header = airport_reader
        .headers()
        .map_err(|error| format!("could not read OurAirports airport header: {error}"))?
        .clone();
    let airport_columns = AirportColumns {
        id: header_index(&airport_header, "id")?,
        ident: header_index(&airport_header, "ident")?,
        name: header_index(&airport_header, "name")?,
        municipality: header_index(&airport_header, "municipality")?,
        iso_country: header_index(&airport_header, "iso_country")?,
        continent: header_index(&airport_header, "continent")?,
    };
    let mut airports = HashMap::new();
    for record in airport_reader.records() {
        let record =
            record.map_err(|error| format!("could not read OurAirports airport: {error}"))?;
        let id = record.get(airport_columns.id).unwrap_or("").trim();
        let name = record.get(airport_columns.name).unwrap_or("").trim();
        if id.is_empty() || name.is_empty() {
            continue;
        }
        airports.insert(
            id.to_owned(),
            AirportDetails {
                name: name.to_owned(),
                ident: record
                    .get(airport_columns.ident)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
                municipality: optional_field(&record, airport_columns.municipality),
                country_code: record
                    .get(airport_columns.iso_country)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
                continent: record
                    .get(airport_columns.continent)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            },
        );
    }

    let mut frequency_reader = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(frequencies_csv.as_bytes());
    let frequency_header = frequency_reader
        .headers()
        .map_err(|error| format!("could not read OurAirports frequency header: {error}"))?
        .clone();
    let frequency_columns = FrequencyColumns {
        airport_ref: header_index(&frequency_header, "airport_ref")?,
        frequency_type: header_index(&frequency_header, "type")?,
        description: header_index(&frequency_header, "description")?,
        frequency_mhz: header_index(&frequency_header, "frequency_mhz")?,
    };

    let mut entries = Vec::new();
    for record in frequency_reader.records() {
        let record =
            record.map_err(|error| format!("could not read OurAirports frequency: {error}"))?;
        let airport_ref = record
            .get(frequency_columns.airport_ref)
            .unwrap_or("")
            .trim();
        let Some(airport) = airports.get(airport_ref) else {
            continue;
        };
        let Ok(frequency_mhz) = record
            .get(frequency_columns.frequency_mhz)
            .unwrap_or("")
            .trim()
            .parse::<f64>()
        else {
            continue;
        };
        let frequency_hz = (frequency_mhz * 1_000_000.0).round() as i64;
        if frequency_hz < MIN_FREQUENCY_HZ as i64 || frequency_hz > MAX_FREQUENCY_HZ as i64 {
            continue;
        }

        let frequency_type = record
            .get(frequency_columns.frequency_type)
            .unwrap_or("")
            .trim()
            .to_owned();
        let description = record
            .get(frequency_columns.description)
            .unwrap_or("")
            .trim()
            .to_owned();
        let (country, continent) = countries
            .get(&airport.country_code)
            .cloned()
            .unwrap_or_else(|| (airport.country_code.clone(), airport.continent.clone()));
        if is_excluded_place(&airport.country_code, &country) {
            continue;
        }
        let (country, country_code, subdivision) = normalise_place(&airport.country_code, &country);
        let (region, region_label) = continent_region(&continent);
        let title = airport.name.clone();
        let subtitle = format!(
            "{} · {}",
            frequency_type_label(&frequency_type),
            airport.ident
        );
        let detail_parts = [
            (!description.is_empty() && description != frequency_type).then_some(description),
            Some(format!("OurAirports airport {}", airport.ident)),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();

        entries.push(EntryRecord {
            source: AIRPORTS_SOURCE_ID,
            service: "aviation",
            service_label: "Aviation",
            region,
            region_label,
            country,
            country_code,
            subdivision,
            title,
            subtitle: Some(subtitle),
            frequency_hz,
            modulation: "am",
            time_utc: None,
            days: None,
            language: None,
            location: airport.municipality.clone(),
            details: (!detail_parts.is_empty()).then(|| detail_parts.join(" · ")),
        });
    }

    if entries.is_empty() {
        return Err("OurAirports data contained no usable frequencies".to_owned());
    }
    Ok(entries)
}

struct AirportColumns {
    id: usize,
    ident: usize,
    name: usize,
    municipality: usize,
    iso_country: usize,
    continent: usize,
}

struct FrequencyColumns {
    airport_ref: usize,
    frequency_type: usize,
    description: usize,
    frequency_mhz: usize,
}

pub(super) fn header_index(header: &csv::StringRecord, name: &str) -> Result<usize, String> {
    header
        .iter()
        .position(|value| value == name)
        .ok_or_else(|| format!("missing column {name} in CSV header"))
}

pub(super) fn optional_field(record: &csv::StringRecord, index: usize) -> Option<String> {
    let value = record.get(index)?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
