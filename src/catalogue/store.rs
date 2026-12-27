use rusqlite::{Connection, Row, params, params_from_iter, types::Value as SqlValue};

use super::model::*;

pub(super) const DEFAULT_RESULT_LIMIT: i64 = 250;
pub(super) const MAX_RESULT_LIMIT: i64 = 500;

pub(super) const SCHEMA: &str = "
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

pub(super) fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<CatalogueEntry> {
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

pub(super) fn load_sources(connection: &Connection) -> Result<Vec<CatalogueSourceSummary>, String> {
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

pub(super) fn load_facets(connection: &Connection) -> Result<CatalogueFacets, String> {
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

pub(super) fn collect_facets(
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

pub(super) fn build_filters(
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

pub(super) fn store_source(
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

pub(super) fn record_source_error(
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

pub(super) fn purge_excluded_entries(connection: &Connection) -> Result<(), String> {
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

pub(super) fn ensure_subdivision_schema(connection: &Connection) -> Result<(), String> {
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

pub(super) fn normalise_greater_china_rows(connection: &Connection) -> Result<(), String> {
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
