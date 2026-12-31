use axum::{Extension, Json, http::StatusCode};
use tracing::{debug, info};

use crate::geo::{GeoError, GeoState, RadarReferencesRequest, RadarReferencesResponse};

use super::{ApiError, api_failure};

pub(super) async fn get_radar_references(
    Extension(geo): Extension<GeoState>,
    Json(request): Json<RadarReferencesRequest>,
) -> Result<Json<RadarReferencesResponse>, ApiError> {
    let module = request.module;
    let latitude = request.latitude;
    let longitude = request.longitude;
    let range_km = request.range_km;
    info!(
        target: "rtl_adsb::api",
        operation = "geodata.references",
        module = ?module,
        latitude,
        longitude,
        range_km,
        "API request"
    );
    let response = geo.references(request).await.map_err(|error| {
        let status = match error {
            GeoError::InvalidRequest(_) => StatusCode::BAD_REQUEST,
            GeoError::Source(_) => StatusCode::SERVICE_UNAVAILABLE,
            GeoError::Database(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        api_failure("geodata.references", status, error.to_string())
    })?;
    debug!(
        target: "rtl_adsb::api",
        operation = "geodata.references",
        module = ?module,
        updated = response.updated,
        count = response.references.len(),
        "geodata references returned"
    );
    Ok(Json(response))
}
