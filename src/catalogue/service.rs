use std::{
    fs,
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};

use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, params, params_from_iter, types::Value as SqlValue};

use super::model::*;
use super::sources::*;
use super::store::*;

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

    pub(super) fn lock_connection(&self) -> MutexGuard<'_, Connection> {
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
