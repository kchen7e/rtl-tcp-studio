use axum::{Extension, Json, extract::Query, http::StatusCode};
use tracing::{debug, info};

use crate::catalogue::{CatalogueQuery, CatalogueRefreshReport, CatalogueResponse, CatalogueState};

use super::{ApiError, api_failure};

pub(super) async fn get_catalogue(
    Extension(catalogue): Extension<CatalogueState>,
    Query(query): Query<CatalogueQuery>,
) -> Result<Json<CatalogueResponse>, ApiError> {
    debug!(target: "rtl_adsb::api", "catalogue snapshot requested");
    catalogue.list(&query).map(Json).map_err(|message| {
        api_failure("catalogue.list", StatusCode::INTERNAL_SERVER_ERROR, message)
    })
}

pub(super) async fn refresh_catalogue(
    Extension(catalogue): Extension<CatalogueState>,
) -> Result<Json<CatalogueRefreshReport>, ApiError> {
    info!(
        target: "rtl_adsb::api",
        operation = "catalogue.refresh",
        "API request"
    );
    match catalogue.refresh().await {
        Ok(report) => {
            info!(
                target: "rtl_adsb::api",
                operation = "catalogue.refresh",
                total_entries = report.total_entries,
                "catalogue refreshed"
            );
            Ok(Json(report))
        }
        Err(message) => {
            let status = if message.contains("already in progress") {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            Err(api_failure("catalogue.refresh", status, message))
        }
    }
}
