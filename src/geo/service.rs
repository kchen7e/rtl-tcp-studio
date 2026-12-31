use std::{collections::HashSet, path::Path, sync::Arc, time::Duration};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::Mutex;

use super::{
    FETCH_MOVEMENT_TOLERANCE_KM, FETCH_RADIUS_KM, MAX_RADAR_RANGE_KM,
    model::*,
    source::{GEO_SOURCE, GEO_SOURCE_VERSION, OverpassClient},
};

const MAX_REFERENCES: usize = 12;

const SCHEMA: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS geo_flight_places (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    source_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    latitude REAL NOT NULL,
    longitude REAL NOT NULL,
    importance INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(source, source_id)
);

CREATE INDEX IF NOT EXISTS idx_geo_flight_places_position
    ON geo_flight_places(latitude, longitude);

CREATE TABLE IF NOT EXISTS geo_maritime_places (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    source_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    latitude REAL NOT NULL,
    longitude REAL NOT NULL,
    importance INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(source, source_id)
);

CREATE INDEX IF NOT EXISTS idx_geo_maritime_places_position
    ON geo_maritime_places(latitude, longitude);

CREATE TABLE IF NOT EXISTS geo_fetch_state (
    module TEXT PRIMARY KEY,
    center_lat REAL NOT NULL,
    center_lon REAL NOT NULL,
    fetch_radius_km REAL NOT NULL,
    fetched_at TEXT NOT NULL,
    source TEXT NOT NULL,
    source_version TEXT NOT NULL
);
"#;

#[derive(Clone)]
pub struct GeoState {
    connection: Arc<Mutex<Connection>>,
    refresh_lock: Arc<Mutex<()>>,
    source: OverpassClient,
}

#[derive(Debug)]
struct FetchState {
    center_lat: f64,
    center_lon: f64,
    fetch_radius_km: f64,
    source: String,
    source_version: String,
}

#[derive(Debug)]
struct ReferenceRow {
    name: String,
    latitude: f64,
    longitude: f64,
    kind: String,
    importance: i32,
}

impl GeoState {
    pub fn open(path: &Path) -> Result<Self, GeoError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                GeoError::Database(format!("could not create geodata directory: {error}"))
            })?;
        }
        let connection = Connection::open(path).map_err(|error| {
            GeoError::Database(format!("could not open geodata database: {error}"))
        })?;
        Self::from_connection(connection, OverpassClient::default_endpoint())
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, GeoError> {
        let connection = Connection::open_in_memory().map_err(|error| {
            GeoError::Database(format!(
                "could not open in-memory geodata database: {error}"
            ))
        })?;
        Self::from_connection(connection, OverpassClient::default_endpoint())
    }

    fn from_connection(connection: Connection, endpoint: String) -> Result<Self, GeoError> {
        initialise_connection(&connection)?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            refresh_lock: Arc::new(Mutex::new(())),
            source: OverpassClient::new(endpoint)?,
        })
    }

    pub async fn references(
        &self,
        request: RadarReferencesRequest,
    ) -> Result<RadarReferencesResponse, GeoError> {
        validate_request(&request)?;
        let _refresh_guard = self.refresh_lock.lock().await;

        let needs_refresh = {
            let connection = self.connection.lock().await;
            cache_needs_refresh(
                &connection,
                request.module,
                request.latitude,
                request.longitude,
            )?
        };

        if needs_refresh {
            let points = self
                .source
                .fetch_references(request.module, request.latitude, request.longitude)
                .await?;
            let points = points
                .into_iter()
                .filter(|point| {
                    haversine_km(
                        request.latitude,
                        request.longitude,
                        point.latitude,
                        point.longitude,
                    ) <= FETCH_RADIUS_KM + 0.001
                })
                .collect::<Vec<_>>();
            let fetched_at = Utc::now().to_rfc3339();

            let mut connection = self.connection.lock().await;
            let transaction = connection.transaction().map_err(database_error)?;
            replace_module_points(&transaction, request.module, &points, &fetched_at)?;
            upsert_fetch_state(
                &transaction,
                request.module,
                request.latitude,
                request.longitude,
                &fetched_at,
            )?;
            transaction.commit().map_err(database_error)?;
            let references = query_references(
                &connection,
                request.module,
                request.latitude,
                request.longitude,
                request.range_km,
            )?;
            Ok(RadarReferencesResponse {
                references,
                updated: true,
                fetch_radius_km: FETCH_RADIUS_KM,
            })
        } else {
            let connection = self.connection.lock().await;
            let references = query_references(
                &connection,
                request.module,
                request.latitude,
                request.longitude,
                request.range_km,
            )?;
            Ok(RadarReferencesResponse {
                references,
                updated: false,
                fetch_radius_km: FETCH_RADIUS_KM,
            })
        }
    }
}

fn initialise_connection(connection: &Connection) -> Result<(), GeoError> {
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(database_error)?;
    connection.execute_batch(SCHEMA).map_err(database_error)?;
    Ok(())
}

fn validate_request(request: &RadarReferencesRequest) -> Result<(), GeoError> {
    if !request.latitude.is_finite() || !(-90.0..=90.0).contains(&request.latitude) {
        return Err(GeoError::InvalidRequest(
            "latitude must be between -90 and 90 degrees".to_owned(),
        ));
    }
    if !request.longitude.is_finite() || !(-180.0..=180.0).contains(&request.longitude) {
        return Err(GeoError::InvalidRequest(
            "longitude must be between -180 and 180 degrees".to_owned(),
        ));
    }
    if !request.range_km.is_finite()
        || request.range_km <= 0.0
        || request.range_km > MAX_RADAR_RANGE_KM
    {
        return Err(GeoError::InvalidRequest(format!(
            "range_km must be greater than 0 and no more than {MAX_RADAR_RANGE_KM}"
        )));
    }
    Ok(())
}

fn cache_needs_refresh(
    connection: &Connection,
    module: GeoModule,
    latitude: f64,
    longitude: f64,
) -> Result<bool, GeoError> {
    let state = connection
        .query_row(
            "SELECT center_lat, center_lon, fetch_radius_km, source, source_version \
             FROM geo_fetch_state WHERE module = ?1",
            [module.as_str()],
            |row| {
                Ok(FetchState {
                    center_lat: row.get(0)?,
                    center_lon: row.get(1)?,
                    fetch_radius_km: row.get(2)?,
                    source: row.get(3)?,
                    source_version: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(database_error)?;
    let Some(state) = state else {
        return Ok(true);
    };

    if (state.fetch_radius_km - FETCH_RADIUS_KM).abs() > 0.001
        || state.source != GEO_SOURCE
        || state.source_version != GEO_SOURCE_VERSION
    {
        return Ok(true);
    }
    if haversine_km(latitude, longitude, state.center_lat, state.center_lon)
        > FETCH_MOVEMENT_TOLERANCE_KM
    {
        return Ok(true);
    }

    let sql = format!("SELECT latitude, longitude FROM {}", module.table_name());
    let mut statement = connection.prepare(&sql).map_err(database_error)?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, f64>(0)?, row.get::<_, f64>(1)?)))
        .map_err(database_error)?;
    for row in rows {
        let (point_latitude, point_longitude) = row.map_err(database_error)?;
        if haversine_km(
            point_latitude,
            point_longitude,
            state.center_lat,
            state.center_lon,
        ) > state.fetch_radius_km + 0.001
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn replace_module_points(
    connection: &Connection,
    module: GeoModule,
    points: &[GeoPointRecord],
    updated_at: &str,
) -> Result<(), GeoError> {
    let table = module.table_name();
    connection
        .execute(&format!("DELETE FROM {table}"), [])
        .map_err(database_error)?;
    let mut statement = connection
        .prepare(&format!(
            "INSERT INTO {table} \
             (source, source_id, name, kind, latitude, longitude, importance, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
        ))
        .map_err(database_error)?;
    for point in points {
        statement
            .execute(params![
                GEO_SOURCE,
                point.source_id,
                point.name,
                point.kind,
                point.latitude,
                point.longitude,
                point.importance,
                updated_at,
            ])
            .map_err(database_error)?;
    }
    Ok(())
}

fn upsert_fetch_state(
    connection: &Connection,
    module: GeoModule,
    latitude: f64,
    longitude: f64,
    fetched_at: &str,
) -> Result<(), GeoError> {
    connection
        .execute(
            "INSERT INTO geo_fetch_state \
             (module, center_lat, center_lon, fetch_radius_km, fetched_at, source, source_version) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
             ON CONFLICT(module) DO UPDATE SET \
             center_lat = excluded.center_lat, \
             center_lon = excluded.center_lon, \
             fetch_radius_km = excluded.fetch_radius_km, \
             fetched_at = excluded.fetched_at, \
             source = excluded.source, \
             source_version = excluded.source_version",
            params![
                module.as_str(),
                latitude,
                longitude,
                FETCH_RADIUS_KM,
                fetched_at,
                GEO_SOURCE,
                GEO_SOURCE_VERSION,
            ],
        )
        .map_err(database_error)?;
    Ok(())
}

fn query_references(
    connection: &Connection,
    module: GeoModule,
    latitude: f64,
    longitude: f64,
    range_km: f64,
) -> Result<Vec<RadarReference>, GeoError> {
    let sql = format!(
        "SELECT name, latitude, longitude, kind, importance FROM {}",
        module.table_name()
    );
    let mut statement = connection.prepare(&sql).map_err(database_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok(ReferenceRow {
                name: row.get(0)?,
                latitude: row.get(1)?,
                longitude: row.get(2)?,
                kind: row.get(3)?,
                importance: row.get(4)?,
            })
        })
        .map_err(database_error)?;

    let mut candidates = Vec::new();
    for row in rows {
        let row = row.map_err(database_error)?;
        let distance = haversine_km(latitude, longitude, row.latitude, row.longitude);
        if distance <= range_km + 0.001 {
            candidates.push((
                row.importance,
                distance,
                RadarReference {
                    name: row.name,
                    latitude: row.latitude,
                    longitude: row.longitude,
                    kind: row.kind,
                },
            ));
        }
    }
    candidates.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then(left.1.total_cmp(&right.1))
            .then(left.2.name.cmp(&right.2.name))
    });

    let mut seen_names = HashSet::new();
    let mut references = Vec::new();
    for (_, _, reference) in candidates {
        if !seen_names.insert(reference.name.to_lowercase()) {
            continue;
        }
        references.push(reference);
        if references.len() >= MAX_REFERENCES {
            break;
        }
    }
    Ok(references)
}

fn haversine_km(
    first_latitude: f64,
    first_longitude: f64,
    second_latitude: f64,
    second_longitude: f64,
) -> f64 {
    const EARTH_RADIUS_KM: f64 = 6_371.008_8;
    let latitude_delta = (second_latitude - first_latitude).to_radians();
    let longitude_delta = (second_longitude - first_longitude).to_radians();
    let a = (latitude_delta / 2.0).sin().powi(2)
        + first_latitude.to_radians().cos()
            * second_latitude.to_radians().cos()
            * (longitude_delta / 2.0).sin().powi(2);
    let a = a.clamp(0.0, 1.0);
    EARTH_RADIUS_KM * 2.0 * a.sqrt().atan2((1.0 - a).sqrt())
}

fn database_error(error: rusqlite::Error) -> GeoError {
    GeoError::Database(format!("geodata database error: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_connection() -> Connection {
        let connection = Connection::open_in_memory().unwrap();
        initialise_connection(&connection).unwrap();
        connection
    }

    fn point(name: &str, latitude: f64, longitude: f64, importance: i32) -> GeoPointRecord {
        GeoPointRecord {
            source_id: format!("test:{name}"),
            name: name.to_owned(),
            kind: "city".to_owned(),
            latitude,
            longitude,
            importance,
        }
    }

    #[test]
    fn haversine_handles_known_distances_and_the_antimeridian() {
        assert!((haversine_km(0.0, 0.0, 0.0, 1.0) - 111.195).abs() < 0.2);
        assert!(haversine_km(0.0, 179.9, 0.0, -179.9) < 25.0);
    }

    #[test]
    fn empty_cache_refreshes() {
        let connection = test_connection();
        assert!(cache_needs_refresh(&connection, GeoModule::Flight, -27.86, 153.31).unwrap());
    }

    #[test]
    fn valid_cache_is_reused_and_small_movement_does_not_refresh() {
        let connection = test_connection();
        replace_module_points(
            &connection,
            GeoModule::Flight,
            &[point("Nearby", -27.9, 153.3, 60)],
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        upsert_fetch_state(
            &connection,
            GeoModule::Flight,
            -27.86,
            153.31,
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        assert!(!cache_needs_refresh(&connection, GeoModule::Flight, -27.86, 153.31).unwrap());
        assert!(!cache_needs_refresh(&connection, GeoModule::Flight, -27.8605, 153.31).unwrap());
        assert!(cache_needs_refresh(&connection, GeoModule::Flight, -27.87, 153.31).unwrap());
    }

    #[test]
    fn a_row_outside_the_stored_radius_invalidates_the_cache() {
        let connection = test_connection();
        replace_module_points(
            &connection,
            GeoModule::Maritime,
            &[point("Outside", -30.0, 153.3, 60)],
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        upsert_fetch_state(
            &connection,
            GeoModule::Maritime,
            -27.86,
            153.31,
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        assert!(cache_needs_refresh(&connection, GeoModule::Maritime, -27.86, 153.31).unwrap());
    }

    #[test]
    fn query_filters_by_range_and_limits_labels() {
        let connection = test_connection();
        let points = (0..20)
            .map(|index| {
                point(
                    &format!("Place {index}"),
                    -27.86,
                    153.31 + index as f64 * 0.01,
                    50,
                )
            })
            .collect::<Vec<_>>();
        replace_module_points(
            &connection,
            GeoModule::Flight,
            &points,
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        let references =
            query_references(&connection, GeoModule::Flight, -27.86, 153.31, 25.0).unwrap();
        assert_eq!(references.len(), MAX_REFERENCES);
        assert!(references.iter().all(|reference| {
            haversine_km(-27.86, 153.31, reference.latitude, reference.longitude) <= 25.0
        }));
    }
}
