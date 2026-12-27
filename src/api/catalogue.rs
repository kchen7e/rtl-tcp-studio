use axum::{Extension, Json, extract::Query, http::StatusCode};

use crate::catalogue::{CatalogueQuery, CatalogueRefreshReport, CatalogueResponse, CatalogueState};

use super::{ApiError, api_error};

pub(super) async fn get_catalogue(
    Extension(catalogue): Extension<CatalogueState>,
    Query(query): Query<CatalogueQuery>,
) -> Result<Json<CatalogueResponse>, ApiError> {
    catalogue
        .list(&query)
        .map(Json)
        .map_err(|message| api_error(StatusCode::INTERNAL_SERVER_ERROR, message))
}

pub(super) async fn refresh_catalogue(
    Extension(catalogue): Extension<CatalogueState>,
) -> Result<Json<CatalogueRefreshReport>, ApiError> {
    catalogue.refresh().await.map(Json).map_err(|message| {
        let status = if message.contains("already in progress") {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        };
        api_error(status, message)
    })
}
