//! HTTP, SSE and WebSocket adapters. Handlers stay thin and delegate to feature modules.

use axum::{
    Extension, Json, Router,
    http::StatusCode,
    middleware,
    routing::{get, post},
};
use serde_json::{Value, json};
use tracing::{debug, error, warn};

use crate::{catalogue::CatalogueState, client::ClientGate, geo::GeoState, tuner::TunerController};

use catalogue::{get_catalogue, refresh_catalogue};
use control::{control_socket, require_client};
use flight::get_planes;
use geodata::get_radar_references;
use maritime::get_vessels;
use radio::{
    radio_audio_socket, set_radio_modulation, set_radio_settings, set_spectrum_settings,
    tune_radio, tune_spectrum,
};
use tracking::get_tracking_types;
use tuner::{activate_flight, activate_maritime, get_status, retry_receiver};

mod catalogue;
mod control;
mod flight;
mod geodata;
mod maritime;
mod radio;
mod tracking;
mod tuner;

type ApiError = (StatusCode, Json<Value>);

fn api_error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({ "error": message.into() })))
}

fn api_failure(
    operation: &'static str,
    status: StatusCode,
    message: impl Into<String>,
) -> ApiError {
    let message = message.into();
    if status.is_server_error() {
        error!(
            target: "rtl_adsb::api",
            operation,
            status = status.as_u16(),
            error = %message,
            "API request failed"
        );
    } else {
        warn!(
            target: "rtl_adsb::api",
            operation,
            status = status.as_u16(),
            error = %message,
            "API request rejected"
        );
    }
    api_error(status, message)
}

pub fn router(
    receiver: TunerController,
    catalogue: CatalogueState,
    geo: GeoState,
    client_gate: ClientGate,
) -> Router {
    let protected = Router::new()
        .route("/api/planes", get(get_planes))
        .route("/api/maritime/vessels", get(get_vessels))
        .route("/api/receiver/status", get(get_status))
        .route("/api/tracking/types", get(get_tracking_types))
        .route("/api/radio/tune", post(tune_radio))
        .route("/api/spectrum/tune", post(tune_spectrum))
        .route("/api/spectrum/settings", post(set_spectrum_settings))
        .route("/api/radio/modulation", post(set_radio_modulation))
        .route("/api/radio/settings", post(set_radio_settings))
        .route("/api/radar/activate", post(activate_flight))
        .route("/api/maritime/activate", post(activate_maritime))
        .route("/api/receiver/retry", post(retry_receiver))
        .route("/api/radio/audio", get(radio_audio_socket))
        .route("/api/catalogue", get(get_catalogue))
        .route("/api/catalogue/refresh", post(refresh_catalogue))
        .route("/api/geodata/references", post(get_radar_references))
        .layer(middleware::from_fn(require_client))
        .with_state(receiver.clone())
        .layer(Extension(catalogue))
        .layer(Extension(geo))
        .layer(Extension(client_gate.clone()));
    let control = Router::new()
        .route("/api/health", get(health))
        .route("/api/control", get(control_socket))
        .with_state(receiver)
        .layer(Extension(client_gate));

    protected.merge(control)
}

async fn health() -> Json<Value> {
    debug!(target: "rtl_adsb::api", "health requested");
    Json(json!({ "status": "ok" }))
}

#[cfg(test)]
mod tests;
