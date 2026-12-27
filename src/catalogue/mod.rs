use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use calamine::{Data, DataType, Reader, open_workbook_auto_from_rs};
use chrono::{DateTime, Datelike, Duration, NaiveDate, SecondsFormat, Utc};
use rusqlite::{Connection, Row, params, params_from_iter, types::Value as SqlValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zip::ZipArchive;

use crate::radio::{MAX_FREQUENCY_HZ, MIN_FREQUENCY_HZ};

const EIBI_SOURCE_ID: &str = "eibi";
const EIBI_SOURCE_LABEL: &str = "EiBi shortwave schedules";
const EIBI_SOURCE_URL: &str = "http://www.eibispace.de/";
const EIBI_SCHEDULE_BASE: &str = "http://www.eibispace.de/dx";

const AIRPORTS_SOURCE_ID: &str = "ourairports";
const AIRPORTS_SOURCE_LABEL: &str = "OurAirports airport frequencies";
const AIRPORTS_SOURCE_URL: &str = "https://ourairports.com/data/";
const AIRPORTS_DATA_BASE: &str = "https://davidmegginson.github.io/ourairports-data";

const ON_AIR_SOURCE_ID: &str = "onair";
const ON_AIR_SOURCE_LABEL: &str = "OnAir community FM & DAB";
const ON_AIR_SOURCE_URL: &str = "https://github.com/adswill/OnAir-channels";
const ON_AIR_ARCHIVE_URL: &str =
    "https://codeload.github.com/adswill/OnAir-channels/zip/refs/heads/main";
const ON_AIR_COUNTRIES_URL: &str =
    "https://raw.githubusercontent.com/adswill/OnAir-channels/main/countries.csv";

const ACMA_SOURCE_ID: &str = "acma";
const ACMA_SOURCE_LABEL: &str = "ACMA broadcast transmitters (Australia)";
const ACMA_SOURCE_URL: &str = "https://www.acma.gov.au/list-transmitters-licence-broadcast";
const ACMA_ARCHIVE_URL: &str =
    "https://www.acma.gov.au/sites/default/files/2026-10/BroadcastTransmitterExcel.zip";

const FCC_SOURCE_ID: &str = "fcc";
const FCC_SOURCE_LABEL: &str = "FCC licensed AM/FM (United States)";
const FCC_SOURCE_URL: &str = "https://www.fcc.gov/media/radio/radio-broadcasting";
const FCC_AM_URL: &str = "https://transition.fcc.gov/fcc-bin/amq?serv=AM&list=4";
const FCC_FM_URL: &str = "https://transition.fcc.gov/fcc-bin/fmq?serv=FM&list=4";

const FIXED_SOURCE_ID: &str = "ferrite_fixed";
const FIXED_SOURCE_LABEL: &str = "Ferrite fixed channel sets";
const FIXED_SOURCE_URL: &str = "https://data.ferritefw.dev/fixed/";
const FIXED_INDEX_URL: &str = "https://data.ferritefw.dev/fixed/index.json";
const FIXED_BASE_URL: &str = "https://data.ferritefw.dev/fixed";

const REPEATERS_SOURCE_ID: &str = "hearham";
const REPEATERS_SOURCE_LABEL: &str = "HearHam amateur repeaters";
const REPEATERS_SOURCE_URL: &str = "https://hearham.com/repeaters";
const REPEATERS_FEED_URL: &str = "https://hearham.com/api/repeaters/v1";
const COUNTRY_BOUNDARIES_URL: &str = "https://raw.githubusercontent.com/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_0_countries.geojson";

const SATELLITES_SOURCE_ID: &str = "ferrite_satellites";
const SATELLITES_SOURCE_LABEL: &str = "Ferrite amateur satellites";
const SATELLITES_SOURCE_URL: &str = "https://data.ferritefw.dev/satellites/";
const SATELLITES_DATA_URL: &str = "https://data.ferritefw.dev/satellites/sats.json";

const DEFAULT_RESULT_LIMIT: i64 = 250;
const MAX_RESULT_LIMIT: i64 = 500;

const SCHEMA: &str = "
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS catalogue_sources (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    url TEXT NOT NULL,
    entry_count INTEGER NOT NULL DEFAULT 0,
    last_refresh TEXT,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS catalogue_entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    service TEXT NOT NULL,
    service_label TEXT NOT NULL,
    region TEXT NOT NULL,
    region_label TEXT NOT NULL,
    country TEXT NOT NULL,
    country_code TEXT NOT NULL,
    subdivision TEXT,
    title TEXT NOT NULL,
    subtitle TEXT,
    frequency_hz INTEGER,
    modulation TEXT,
    time_utc TEXT,
    days TEXT,
    language TEXT,
    location TEXT,
    details TEXT
);

CREATE INDEX IF NOT EXISTS idx_catalogue_filters
    ON catalogue_entries(service, region, country);

CREATE INDEX IF NOT EXISTS idx_catalogue_source
    ON catalogue_entries(source);
";

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueEntry {
    pub id: i64,
    pub source: String,
    pub service: String,
    pub service_label: String,
    pub region: String,
    pub region_label: String,
    pub country: String,
    pub country_code: String,
    pub subdivision: Option<String>,
    pub title: String,
    pub subtitle: Option<String>,
    pub frequency_hz: Option<i64>,
    pub modulation: Option<String>,
    pub time_utc: Option<String>,
    pub days: Option<String>,
    pub language: Option<String>,
    pub location: Option<String>,
    pub details: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueFacet {
    pub value: String,
    pub label: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueFacets {
    pub services: Vec<CatalogueFacet>,
    pub regions: Vec<CatalogueFacet>,
    pub countries: Vec<CatalogueFacet>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueSourceSummary {
    pub id: String,
    pub label: String,
    pub url: String,
    pub entry_count: i64,
    pub last_refresh: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueResponse {
    pub last_refresh: Option<String>,
    pub sources: Vec<CatalogueSourceSummary>,
    pub total: i64,
    pub limit: i64,
    pub entries: Vec<CatalogueEntry>,
    pub facets: CatalogueFacets,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueRefreshReport {
    pub refreshed_at: String,
    pub total_entries: i64,
    pub sources: Vec<CatalogueSourceSummary>,
}

#[derive(Debug, Default, Deserialize)]
pub struct CatalogueQuery {
    pub service: Option<String>,
    pub region: Option<String>,
    pub country: Option<String>,
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Clone)]
struct EntryRecord {
    source: &'static str,
    service: &'static str,
    service_label: &'static str,
    region: &'static str,
    region_label: &'static str,
    country: String,
    country_code: String,
    subdivision: Option<String>,
    title: String,
    subtitle: Option<String>,
    frequency_hz: i64,
    modulation: &'static str,
    time_utc: Option<String>,
    days: Option<String>,
    language: Option<String>,
    location: Option<String>,
    details: Option<String>,
}

type SourceOutcome = Result<Vec<EntryRecord>, String>;

#[derive(Clone)]
pub struct CatalogueState {
    connection: Arc<Mutex<Connection>>,
    client: reqwest::Client,
    refreshing: Arc<AtomicBool>,
}

impl CatalogueState {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create catalogue directory: {error}"))?;
        }
        let connection = Connection::open(path)
            .map_err(|error| format!("could not open catalogue database: {error}"))?;
        Self::from_connection(connection)
    }

    #[cfg(test)]
    pub(crate) fn open_in_memory() -> Result<Self, String> {
        let connection = Connection::open_in_memory()
            .map_err(|error| format!("could not open test catalogue: {error}"))?;
        Self::from_connection(connection)
    }

    fn from_connection(connection: Connection) -> Result<Self, String> {
        connection
            .execute_batch(SCHEMA)
            .map_err(|error| format!("could not initialise catalogue schema: {error}"))?;
        ensure_subdivision_schema(&connection)?;
        for (id, label, url) in [
            (EIBI_SOURCE_ID, EIBI_SOURCE_LABEL, EIBI_SOURCE_URL),
            (
                AIRPORTS_SOURCE_ID,
                AIRPORTS_SOURCE_LABEL,
                AIRPORTS_SOURCE_URL,
            ),
            (ON_AIR_SOURCE_ID, ON_AIR_SOURCE_LABEL, ON_AIR_SOURCE_URL),
            (ACMA_SOURCE_ID, ACMA_SOURCE_LABEL, ACMA_SOURCE_URL),
            (FCC_SOURCE_ID, FCC_SOURCE_LABEL, FCC_SOURCE_URL),
            (FIXED_SOURCE_ID, FIXED_SOURCE_LABEL, FIXED_SOURCE_URL),
            (
                REPEATERS_SOURCE_ID,
                REPEATERS_SOURCE_LABEL,
                REPEATERS_SOURCE_URL,
            ),
            (
                SATELLITES_SOURCE_ID,
                SATELLITES_SOURCE_LABEL,
                SATELLITES_SOURCE_URL,
            ),
        ] {
            connection
                .execute(
                    "INSERT OR IGNORE INTO catalogue_sources (id, label, url) VALUES (?, ?, ?)",
                    params![id, label, url],
                )
                .map_err(|error| format!("could not seed catalogue source: {error}"))?;
        }
        normalise_greater_china_rows(&connection)?;
        purge_excluded_entries(&connection)?;

        let client = reqwest::Client::builder()
            .user_agent(concat!("rtl-adsb/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .map_err(|error| format!("could not create catalogue HTTP client: {error}"))?;

        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            client,
            refreshing: Arc::new(AtomicBool::new(false)),
        })
    }

    fn lock_connection(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn list(&self, query: &CatalogueQuery) -> Result<CatalogueResponse, String> {
        let connection = self.lock_connection();
        let limit = query
            .limit
            .unwrap_or(DEFAULT_RESULT_LIMIT)
            .clamp(1, MAX_RESULT_LIMIT);

        let (where_sql, parameters) = build_filters(
            query.service.as_deref(),
            query.region.as_deref(),
            query.country.as_deref(),
            query.q.as_deref(),
        );

        let total: i64 = connection
            .query_row(
                &format!("SELECT COUNT(*) FROM catalogue_entries WHERE {where_sql}"),
                params_from_iter(parameters.iter()),
                |row| row.get(0),
            )
            .map_err(|error| format!("could not count catalogue entries: {error}"))?;

        let mut entry_parameters = parameters;
        entry_parameters.push(SqlValue::Integer(limit));
        let mut statement = connection
            .prepare(&format!(
                "SELECT id, source, service, service_label, region, region_label, country, \
                 country_code, subdivision, title, subtitle, frequency_hz, modulation, \
                 time_utc, days, language, location, details \
                 FROM catalogue_entries WHERE {where_sql} \
                 ORDER BY CASE region \
                     WHEN 'global' THEN 0 WHEN 'oceania' THEN 1 WHEN 'asia' THEN 2 \
                     WHEN 'europe' THEN 3 WHEN 'north-america' THEN 4 \
                     WHEN 'latin-america' THEN 5 WHEN 'south-america' THEN 6 \
                     WHEN 'africa' THEN 7 WHEN 'antarctica' THEN 8 ELSE 9 END, \
                     country COLLATE NOCASE, COALESCE(frequency_hz, 0), title COLLATE NOCASE \
                 LIMIT ?"
            ))
            .map_err(|error| format!("could not prepare catalogue query: {error}"))?;

        let entries = statement
            .query_map(params_from_iter(entry_parameters.iter()), entry_from_row)
            .map_err(|error| format!("could not read catalogue entries: {error}"))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("could not decode catalogue entries: {error}"))?;
        drop(statement);

        let facets = load_facets(&connection)?;
        let sources = load_sources(&connection)?;
        let last_refresh = sources
            .iter()
            .filter_map(|source| source.last_refresh.as_deref())
            .max()
            .map(str::to_owned);

        Ok(CatalogueResponse {
            last_refresh,
            sources,
            total,
            limit,
            entries,
            facets,
        })
    }

    pub async fn refresh(&self) -> Result<CatalogueRefreshReport, String> {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return Err("a catalogue refresh is already in progress".to_owned());
        }

        let result = self.perform_refresh().await;
        self.refreshing.store(false, Ordering::SeqCst);
        result
    }

    async fn perform_refresh(&self) -> Result<CatalogueRefreshReport, String> {
        let now = Utc::now();
        let eibi_url = eibi_schedule_url(now);
        let (
            eibi_result,
            airports_result,
            onair_result,
            acma_result,
            fcc_result,
            fixed_result,
            repeaters_result,
            satellites_result,
        ) = tokio::join!(
            fetch_eibi_entries(&self.client, &eibi_url),
            fetch_airport_entries(&self.client),
            fetch_onair_entries(&self.client),
            fetch_acma_entries(&self.client),
            fetch_fcc_entries(&self.client),
            fetch_fixed_entries(&self.client),
            fetch_repeater_entries(&self.client),
            fetch_satellite_entries(&self.client),
        );
        let refreshed_at = now.to_rfc3339_opts(SecondsFormat::Secs, true);
        let mut connection = self.lock_connection();

        let outcomes: [(&str, &str, &str, SourceOutcome); 8] = [
            (EIBI_SOURCE_ID, EIBI_SOURCE_LABEL, &eibi_url, eibi_result),
            (
                AIRPORTS_SOURCE_ID,
                AIRPORTS_SOURCE_LABEL,
                AIRPORTS_SOURCE_URL,
                airports_result,
            ),
            (
                ON_AIR_SOURCE_ID,
                ON_AIR_SOURCE_LABEL,
                ON_AIR_SOURCE_URL,
                onair_result,
            ),
            (
                ACMA_SOURCE_ID,
                ACMA_SOURCE_LABEL,
                ACMA_SOURCE_URL,
                acma_result,
            ),
            (FCC_SOURCE_ID, FCC_SOURCE_LABEL, FCC_SOURCE_URL, fcc_result),
            (
                FIXED_SOURCE_ID,
                FIXED_SOURCE_LABEL,
                FIXED_SOURCE_URL,
                fixed_result,
            ),
            (
                REPEATERS_SOURCE_ID,
                REPEATERS_SOURCE_LABEL,
                REPEATERS_SOURCE_URL,
                repeaters_result,
            ),
            (
                SATELLITES_SOURCE_ID,
                SATELLITES_SOURCE_LABEL,
                SATELLITES_SOURCE_URL,
                satellites_result,
            ),
        ];

        for (source, label, url, result) in outcomes {
            match result {
                Ok(entries) => {
                    store_source(&mut connection, source, label, url, &refreshed_at, &entries)?
                }
                Err(error) => {
                    record_source_error(&connection, source, label, url, &error)?;
                }
            }
        }

        let total_entries: i64 = connection
            .query_row("SELECT COUNT(*) FROM catalogue_entries", [], |row| {
                row.get(0)
            })
            .map_err(|error| format!("could not count catalogue entries: {error}"))?;
        let sources = load_sources(&connection)?;

        Ok(CatalogueRefreshReport {
            refreshed_at,
            total_entries,
            sources,
        })
    }
}

fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<CatalogueEntry> {
    Ok(CatalogueEntry {
        id: row.get(0)?,
        source: row.get(1)?,
        service: row.get(2)?,
        service_label: row.get(3)?,
        region: row.get(4)?,
        region_label: row.get(5)?,
        country: row.get(6)?,
        country_code: row.get(7)?,
        subdivision: row.get(8)?,
        title: row.get(9)?,
        subtitle: row.get(10)?,
        frequency_hz: row.get(11)?,
        modulation: row.get(12)?,
        time_utc: row.get(13)?,
        days: row.get(14)?,
        language: row.get(15)?,
        location: row.get(16)?,
        details: row.get(17)?,
    })
}

fn load_sources(connection: &Connection) -> Result<Vec<CatalogueSourceSummary>, String> {
    let mut statement = connection
        .prepare(
            "SELECT id, label, url, entry_count, last_refresh, last_error \
             FROM catalogue_sources \
             ORDER BY CASE id \
                 WHEN 'eibi' THEN 0 WHEN 'ourairports' THEN 1 WHEN 'onair' THEN 2 \
                 WHEN 'acma' THEN 3 WHEN 'fcc' THEN 4 WHEN 'ferrite_fixed' THEN 5 \
                 WHEN 'hearham' THEN 6 WHEN 'ferrite_satellites' THEN 7 ELSE 9 END, id",
        )
        .map_err(|error| format!("could not prepare catalogue sources query: {error}"))?;

    statement
        .query_map([], |row| {
            Ok(CatalogueSourceSummary {
                id: row.get(0)?,
                label: row.get(1)?,
                url: row.get(2)?,
                entry_count: row.get(3)?,
                last_refresh: row.get(4)?,
                last_error: row.get(5)?,
            })
        })
        .map_err(|error| format!("could not read catalogue sources: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not decode catalogue sources: {error}"))
}

fn load_facets(connection: &Connection) -> Result<CatalogueFacets, String> {
    let services = collect_facets(
        connection,
        "SELECT service, service_label, COUNT(*) FROM catalogue_entries \
         GROUP BY service, service_label \
         ORDER BY CASE service \
             WHEN 'fm_broadcast' THEN 0 WHEN 'am_broadcast' THEN 1 \
             WHEN 'shortwave' THEN 2 WHEN 'aviation' THEN 3 WHEN 'dab' THEN 4 \
             WHEN 'amateur' THEN 5 WHEN 'marine' THEN 6 WHEN 'weather' THEN 7 \
             WHEN 'licence_free' THEN 8 WHEN 'emergency' THEN 9 \
             WHEN 'business' THEN 10 WHEN 'rail' THEN 11 \
             WHEN 'satellite' THEN 12 ELSE 13 END, service",
        &[],
    )?;

    let regions = collect_facets(
        connection,
        "SELECT region, region_label, COUNT(*) FROM catalogue_entries \
         GROUP BY region, region_label \
         ORDER BY CASE region \
             WHEN 'global' THEN 0 WHEN 'oceania' THEN 1 WHEN 'asia' THEN 2 \
             WHEN 'europe' THEN 3 WHEN 'north-america' THEN 4 \
             WHEN 'latin-america' THEN 5 WHEN 'south-america' THEN 6 \
             WHEN 'africa' THEN 7 WHEN 'antarctica' THEN 8 ELSE 9 END, region_label",
        &[],
    )?;

    let countries = collect_facets(
        connection,
        "SELECT country, country, COUNT(*) FROM catalogue_entries \
         GROUP BY country ORDER BY country COLLATE NOCASE",
        &[],
    )?;

    Ok(CatalogueFacets {
        services,
        regions,
        countries,
    })
}

fn collect_facets(
    connection: &Connection,
    sql: &str,
    parameters: &[SqlValue],
) -> Result<Vec<CatalogueFacet>, String> {
    let mut statement = connection
        .prepare(sql)
        .map_err(|error| format!("could not prepare catalogue facet query: {error}"))?;
    let facets = statement
        .query_map(params_from_iter(parameters.iter()), |row| {
            Ok(CatalogueFacet {
                value: row.get(0)?,
                label: row.get(1)?,
                count: row.get(2)?,
            })
        })
        .map_err(|error| format!("could not read catalogue facets: {error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("could not decode catalogue facets: {error}"))?;
    Ok(facets)
}

fn build_filters(
    service: Option<&str>,
    region: Option<&str>,
    country: Option<&str>,
    search: Option<&str>,
) -> (String, Vec<SqlValue>) {
    let mut clauses = vec!["1 = 1".to_owned()];
    let mut parameters = Vec::new();

    for (column, value) in [
        ("service", service),
        ("region", region),
        ("country", country),
    ] {
        if let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) {
            clauses.push(format!("{column} = ?"));
            parameters.push(SqlValue::Text(value.to_owned()));
        }
    }

    if let Some(search) = search.map(str::trim).filter(|value| !value.is_empty()) {
        clauses.push(
            "(title LIKE ? OR subtitle LIKE ? OR country LIKE ? OR subdivision LIKE ? OR details LIKE ? \
             OR language LIKE ? OR location LIKE ?)"
                .to_owned(),
        );
        let pattern = format!("%{search}%");
        for _ in 0..7 {
            parameters.push(SqlValue::Text(pattern.clone()));
        }
    }

    (clauses.join(" AND "), parameters)
}

fn store_source(
    connection: &mut Connection,
    source: &str,
    label: &str,
    url: &str,
    refreshed_at: &str,
    entries: &[EntryRecord],
) -> Result<(), String> {
    let transaction = connection
        .transaction()
        .map_err(|error| format!("could not start catalogue transaction: {error}"))?;
    transaction
        .execute("DELETE FROM catalogue_entries WHERE source = ?", [source])
        .map_err(|error| format!("could not clear old {source} entries: {error}"))?;

    {
        let mut statement = transaction
            .prepare(
                "INSERT INTO catalogue_entries \
                 (source, service, service_label, region, region_label, country, country_code, \
                  subdivision, title, subtitle, frequency_hz, modulation, time_utc, days, \
                  language, location, details) \
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            )
            .map_err(|error| format!("could not prepare {source} insert: {error}"))?;

        for entry in entries {
            statement
                .execute(params![
                    entry.source,
                    entry.service,
                    entry.service_label,
                    entry.region,
                    entry.region_label,
                    entry.country,
                    entry.country_code,
                    entry.subdivision,
                    entry.title,
                    entry.subtitle,
                    entry.frequency_hz,
                    entry.modulation,
                    entry.time_utc,
                    entry.days,
                    entry.language,
                    entry.location,
                    entry.details,
                ])
                .map_err(|error| format!("could not insert {source} catalogue entry: {error}"))?;
        }
    }

    transaction
        .execute(
            "UPDATE catalogue_sources \
             SET label = ?, url = ?, entry_count = ?, last_refresh = ?, last_error = NULL \
             WHERE id = ?",
            params![label, url, entries.len() as i64, refreshed_at, source],
        )
        .map_err(|error| format!("could not update {source} metadata: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("could not commit {source} catalogue refresh: {error}"))?;
    Ok(())
}

fn record_source_error(
    connection: &Connection,
    source: &str,
    label: &str,
    url: &str,
    error: &str,
) -> Result<(), String> {
    connection
        .execute(
            "UPDATE catalogue_sources SET label = ?, url = ?, last_error = ? WHERE id = ?",
            params![label, url, error, source],
        )
        .map_err(|error| format!("could not record {source} error: {error}"))?;
    Ok(())
}

fn purge_excluded_entries(connection: &Connection) -> Result<(), String> {
    connection
        .execute(
            "DELETE FROM catalogue_entries \
             WHERE lower(country) = 'israel' \
                OR upper(country_code) IN ('IL', 'ISR') \
                OR lower(subtitle) LIKE '%target israel%'",
            [],
        )
        .map_err(|error| format!("could not purge excluded catalogue entries: {error}"))?;
    connection
        .execute(
            "UPDATE catalogue_sources \
             SET entry_count = ( \
                 SELECT COUNT(*) FROM catalogue_entries \
                 WHERE catalogue_entries.source = catalogue_sources.id \
             )",
            [],
        )
        .map_err(|error| format!("could not update catalogue counts: {error}"))?;
    Ok(())
}

fn ensure_subdivision_schema(connection: &Connection) -> Result<(), String> {
    let has_subdivision: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('catalogue_entries') WHERE name = 'subdivision'",
            [],
            |row| row.get(0),
        )
        .map_err(|error| format!("could not inspect catalogue schema: {error}"))?;
    if has_subdivision == 0 {
        connection
            .execute(
                "ALTER TABLE catalogue_entries ADD COLUMN subdivision TEXT",
                [],
            )
            .map_err(|error| format!("could not add catalogue subdivision column: {error}"))?;
    }
    Ok(())
}

fn normalise_greater_china_rows(connection: &Connection) -> Result<(), String> {
    let subdivisions = [
        (
            "Hong Kong SAR",
            "upper(country_code) IN ('HK', 'HKG') \
             OR lower(country) IN ('hong kong', 'hong kong sar')",
        ),
        (
            "Macao SAR",
            "upper(country_code) IN ('MO', 'MAC', 'MACAO', 'MACAU') \
             OR lower(country) IN ('macau', 'macao', 'macau sar', 'macao sar')",
        ),
        (
            "Taiwan Province",
            "upper(country_code) IN ('TW', 'TWN') \
             OR lower(country) IN ('taiwan', 'taiwan province', 'taiwan province of china')",
        ),
    ];

    for (subdivision, condition) in subdivisions {
        connection
            .execute(
                &format!(
                    "UPDATE catalogue_entries \
                     SET country = 'China', country_code = 'CN', subdivision = ? \
                     WHERE {condition}"
                ),
                [subdivision],
            )
            .map_err(|error| format!("could not normalise {subdivision} rows: {error}"))?;
    }

    connection
        .execute(
            "UPDATE catalogue_entries \
             SET country = 'China', country_code = 'CN' \
             WHERE (upper(country_code) = 'CHN' OR lower(country) = 'china') \
               AND country_code <> 'CN'",
            [],
        )
        .map_err(|error| format!("could not normalise China country codes: {error}"))?;

    for (origin_code, country, country_code, subdivision) in [
        ("AZR", "Portugal", "PT", "Azores"),
        ("CNR", "Spain", "ES", "Canary Islands"),
        ("HWA", "United States", "US", "Hawaii"),
        ("ALS", "United States", "US", "Alaska"),
    ] {
        connection
            .execute(
                "UPDATE catalogue_entries \
                 SET country = ?, country_code = ?, subdivision = ? \
                 WHERE source = 'eibi' AND upper(country_code) = ?",
                params![country, country_code, subdivision, origin_code],
            )
            .map_err(|error| format!("could not normalise {origin_code} rows: {error}"))?;
    }
    Ok(())
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String, String> {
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

async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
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

async fn fetch_eibi_entries(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<EntryRecord>, String> {
    let text = fetch_text(client, url).await?;
    parse_eibi_schedule(&text)
}

async fn fetch_airport_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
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

async fn fetch_onair_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
    let archive_url = ON_AIR_ARCHIVE_URL;
    let continents_url = format!("{AIRPORTS_DATA_BASE}/countries.csv");
    let (archive, countries, continents) = tokio::join!(
        fetch_bytes(client, archive_url),
        fetch_text(client, ON_AIR_COUNTRIES_URL),
        fetch_text(client, &continents_url),
    );

    parse_onair_entries(&archive?, &countries?, &continents?)
}

fn parse_onair_entries(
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

fn parse_onair_country_names(text: &str) -> Result<HashMap<String, String>, String> {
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

fn parse_our_airports_continents(text: &str) -> Result<HashMap<String, String>, String> {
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

fn parse_onair_city_admin1(text: &str) -> Result<HashMap<String, String>, String> {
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

fn archive_mode_country(name: &str, mode: &str) -> Option<String> {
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

fn read_zip_text(archive: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Result<String, String> {
    let mut file = archive
        .by_name(name)
        .map_err(|error| format!("could not open {name} in archive: {error}"))?;
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|error| format!("could not read {name} from archive: {error}"))?;
    Ok(text)
}

fn read_zip_bytes(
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
fn parse_onair_broadcast_file(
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

fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_owned();
    }
    value
        .chars()
        .take(max_chars.saturating_sub(1))
        .collect::<String>()
        + "…"
}

async fn fetch_acma_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
    let archive = fetch_bytes(client, ACMA_ARCHIVE_URL).await?;
    parse_acma_entries(&archive)
}

fn parse_acma_entries(zip_bytes: &[u8]) -> Result<Vec<EntryRecord>, String> {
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

fn calamine_text(cell: &Data) -> String {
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

fn acma_headers<'a>(range: &'a calamine::Range<Data>) -> Result<AcmaSheet<'a>, String> {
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

fn acma_text(row: &[Data], headers: &HashMap<String, usize>, names: &[&str]) -> String {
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

fn parse_acma_am_fm_sheet(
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

fn parse_acma_dab_sheet(range: &calamine::Range<Data>) -> Result<Vec<EntryRecord>, String> {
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

async fn fetch_fcc_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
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

fn parse_fcc_text(text: &str, is_am: bool) -> Result<Vec<EntryRecord>, String> {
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

async fn fetch_fixed_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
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

fn fixed_region_info(code: &str, name: &str) -> (&'static str, &'static str, String, String) {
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

fn fixed_service(category: &str) -> (&'static str, &'static str) {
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

fn parse_fixed_region(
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

struct CountryBoundary {
    country: String,
    country_code: String,
    subdivision: Option<String>,
    region: &'static str,
    region_label: &'static str,
    parts: Vec<BoundaryPart>,
}

struct BoundaryPart {
    outer: Vec<(f64, f64)>,
    holes: Vec<Vec<(f64, f64)>>,
    min_lon: f64,
    max_lon: f64,
    min_lat: f64,
    max_lat: f64,
}

fn continent_name_region(name: &str) -> (&'static str, &'static str) {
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

fn boundary_ring(value: &Value) -> Option<Vec<(f64, f64)>> {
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

fn boundary_part(value: &Value) -> Option<BoundaryPart> {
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

fn parse_country_boundaries(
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

fn point_in_ring(longitude: f64, latitude: f64, ring: &[(f64, f64)]) -> bool {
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

fn point_in_boundary(longitude: f64, latitude: f64, boundary: &CountryBoundary) -> bool {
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

fn lookup_country(
    boundaries: &[CountryBoundary],
    longitude: f64,
    latitude: f64,
) -> Option<&CountryBoundary> {
    boundaries
        .iter()
        .find(|boundary| point_in_boundary(longitude, latitude, boundary))
}

fn lookup_country_from_text<'a>(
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

async fn fetch_repeater_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
    let (feed, boundaries, countries) = tokio::join!(
        fetch_text(client, REPEATERS_FEED_URL),
        fetch_text(client, COUNTRY_BOUNDARIES_URL),
        fetch_text(client, ON_AIR_COUNTRIES_URL),
    );
    let country_names = parse_onair_country_names(&countries?)?;
    parse_repeater_feed(&feed?, &boundaries?, &country_names)
}

fn parse_repeater_feed(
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

async fn fetch_satellite_entries(client: &reqwest::Client) -> Result<Vec<EntryRecord>, String> {
    let text = fetch_text(client, SATELLITES_DATA_URL).await?;
    parse_satellites(&text)
}

fn parse_satellites(text: &str) -> Result<Vec<EntryRecord>, String> {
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

fn eibi_schedule_url(now: DateTime<Utc>) -> String {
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

fn last_sunday(year: i32, month: u32) -> NaiveDate {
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

fn parse_eibi_schedule(text: &str) -> Result<Vec<EntryRecord>, String> {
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

fn parse_airport_entries(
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

fn header_index(header: &csv::StringRecord, name: &str) -> Result<usize, String> {
    header
        .iter()
        .position(|value| value == name)
        .ok_or_else(|| format!("missing column {name} in CSV header"))
}

fn optional_field(record: &csv::StringRecord, index: usize) -> Option<String> {
    let value = record.get(index)?.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn continent_region(continent: &str) -> (&'static str, &'static str) {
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

fn target_region(target: &str) -> (&'static str, &'static str) {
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

fn target_label(target: &str) -> String {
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

fn itu_country_label(code: &str) -> String {
    itu_country(code)
        .map(str::to_owned)
        .unwrap_or_else(|| code.to_owned())
}

fn normalised_dependency(code: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match code.trim().to_ascii_uppercase().as_str() {
        "AZR" => Some(("Portugal", "PT", "Azores")),
        "CNR" => Some(("Spain", "ES", "Canary Islands")),
        "HWA" => Some(("United States", "US", "Hawaii")),
        "ALS" => Some(("United States", "US", "Alaska")),
        _ => None,
    }
}

fn normalise_place(country_code: &str, country_label: &str) -> (String, String, Option<String>) {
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

fn country_region(code: &str) -> Option<(&'static str, &'static str)> {
    let region = itu_country_region(code)?;
    Some(continent_region(region))
}

fn itu_country(code: &str) -> Option<&'static str> {
    let (name, _) = itu_country_and_continent(code)?;
    Some(name)
}

fn itu_country_region(code: &str) -> Option<&'static str> {
    Some(itu_country_and_continent(code)?.1)
}

fn itu_country_and_continent(code: &str) -> Option<(&'static str, &'static str)> {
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

fn frequency_type_label(value: &str) -> &str {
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

fn is_excluded_place(country_code: &str, country_or_target: &str) -> bool {
    matches!(
        country_code.trim().to_ascii_uppercase().as_str(),
        "IL" | "ISR"
    ) || country_or_target.trim().eq_ignore_ascii_case("israel")
}

#[cfg(test)]
mod tests {
    use super::*;

    const EIBI_FIXTURE: &str = "\
kHz:75;Time(UTC):93;Days:59;ITU:49;Station:201;Lng:49;Target:62;Remarks:135;P:35;Start:60;Stop:60;\n\
612;1700-1730;Mo-Fr;D;Test World Service;E;Eu;gr;1;;\n\
7000;0000-2400;;CHN;China Radio Int.;M;Glo;bj;1;;\n\
6120;0000-0100;;ISR;Excluded test;E;Glo;x;1;;\n\
40;0000-2400;;J;JJY; -TS;FE;ty;90;;\n\
9000;0000-2400;;F;Digital test;-HF;Eu;x;1;;\n";

    const COUNTRIES_FIXTURE: &str = "\
id,code,name,continent,wikipedia_link,keywords\n\
1,AU,Australia,OC,,\n\
2,NZ,New Zealand,OC,,\n";

    const AIRPORTS_FIXTURE: &str = "\
id,ident,type,name,latitude_deg,longitude_deg,elevation_ft,continent,iso_country,iso_region,municipality,scheduled_service,icao_code,iata_code,gps_code,local_code,home_link,wikipedia_link,keywords\n\
10,BNE,large_airport,Brisbane Airport,-27.38,153.12,13,OC,AU,AU-QLD,Brisbane,yes,BNE,BNE,BNE,BNE,,\n\
20,NZAA,large_airport,Auckland Airport,-37.0,174.8,23,OC,NZ,NZ-AUK,Auckland,yes,NZAA,AKL,NZAA,,,\n";

    const FREQUENCIES_FIXTURE: &str = "\
id,airport_ref,airport_ident,type,description,frequency_mhz\n\
1,10,BNE,TWR,Brisbane Tower,120.5\n\
2,20,NZAA,ATIS,Auckland ATIS,128.7\n\
3,999,MISSING,UNIC,Unknown,123.45\n";

    fn fixture_state() -> CatalogueState {
        let state = CatalogueState::open_in_memory().unwrap();
        let entries = parse_eibi_schedule(EIBI_FIXTURE).unwrap();
        let airport_entries =
            parse_airport_entries(COUNTRIES_FIXTURE, AIRPORTS_FIXTURE, FREQUENCIES_FIXTURE)
                .unwrap();
        let mut connection = state.lock_connection();
        store_source(
            &mut connection,
            EIBI_SOURCE_ID,
            EIBI_SOURCE_LABEL,
            "fixture",
            "2026-12-26T00:00:00Z",
            &entries,
        )
        .unwrap();
        store_source(
            &mut connection,
            AIRPORTS_SOURCE_ID,
            AIRPORTS_SOURCE_LABEL,
            "fixture",
            "2026-12-26T00:00:00Z",
            &airport_entries,
        )
        .unwrap();
        drop(connection);
        state
    }

    #[test]
    fn parses_and_filters_eibi_rows() {
        let entries = parse_eibi_schedule(EIBI_FIXTURE).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "Test World Service");
        assert_eq!(entries[0].region, "europe");
        assert_eq!(entries[0].frequency_hz, 612_000);
        assert_eq!(entries[1].region, "global");
        assert_eq!(entries[1].country, "China");
    }

    #[test]
    fn parses_airports_with_country_and_region() {
        let entries =
            parse_airport_entries(COUNTRIES_FIXTURE, AIRPORTS_FIXTURE, FREQUENCIES_FIXTURE)
                .unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].country, "Australia");
        assert_eq!(entries[0].region, "oceania");
        assert_eq!(entries[0].frequency_hz, 120_500_000);
        assert_eq!(entries[1].country, "New Zealand");
    }

    #[test]
    fn groups_hong_kong_macao_and_taiwan_under_china() {
        let cases = [
            ("HK", "Hong Kong", "Hong Kong SAR"),
            ("HKG", "Hong Kong SAR", "Hong Kong SAR"),
            ("MO", "Macau", "Macao SAR"),
            ("MAC", "Macao SAR", "Macao SAR"),
            ("TW", "Taiwan", "Taiwan Province"),
            ("TWN", "Taiwan Province", "Taiwan Province"),
        ];
        for (code, label, subdivision) in cases {
            assert_eq!(
                normalise_place(code, label),
                (
                    "China".to_owned(),
                    "CN".to_owned(),
                    Some(subdivision.to_owned())
                )
            );
        }

        assert_eq!(
            normalise_place("CHN", "China"),
            ("China".to_owned(), "CN".to_owned(), None)
        );
        assert_eq!(
            normalise_place("D", "Germany"),
            ("Germany".to_owned(), "D".to_owned(), None)
        );
    }

    #[test]
    fn groups_eibi_island_codes_under_their_parent_country() {
        for (code, country, country_code, subdivision) in [
            ("AZR", "Portugal", "PT", "Azores"),
            ("CNR", "Spain", "ES", "Canary Islands"),
            ("HWA", "United States", "US", "Hawaii"),
            ("ALS", "United States", "US", "Alaska"),
        ] {
            assert_eq!(
                normalise_place(code, code),
                (
                    country.to_owned(),
                    country_code.to_owned(),
                    Some(subdivision.to_owned())
                )
            );
        }
    }

    #[test]
    fn lists_grouped_facets_and_filters_entries() {
        let state = fixture_state();
        let all = state.list(&CatalogueQuery::default()).unwrap();
        assert_eq!(all.total, 4);
        assert_eq!(all.entries.len(), 4);
        assert_eq!(all.facets.services.len(), 2);
        assert!(
            all.facets
                .regions
                .iter()
                .any(|facet| facet.value == "global")
        );

        let global = state
            .list(&CatalogueQuery {
                service: Some("shortwave".to_owned()),
                region: Some("global".to_owned()),
                ..CatalogueQuery::default()
            })
            .unwrap();
        assert_eq!(global.total, 1);
        assert_eq!(global.entries[0].title, "China Radio Int.");

        let search = state
            .list(&CatalogueQuery {
                q: Some("Brisbane".to_owned()),
                ..CatalogueQuery::default()
            })
            .unwrap();
        assert_eq!(search.total, 1);
        assert_eq!(search.entries[0].title, "Brisbane Airport");
    }

    #[test]
    fn schedule_url_rolls_over_at_the_itu_seasons() {
        let january = NaiveDate::from_ymd_opt(2027, 1, 10)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        let april = NaiveDate::from_ymd_opt(2027, 4, 10)
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc();
        assert!(eibi_schedule_url(january).ends_with("sked-b26.csv"));
        assert!(eibi_schedule_url(april).ends_with("sked-a27.csv"));
    }
}
