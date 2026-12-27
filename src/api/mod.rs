//! HTTP, SSE and WebSocket adapters. Handlers stay thin and delegate to feature modules.

use axum::{
    Extension, Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};
use tracing::{debug, error, warn};

use crate::{catalogue::CatalogueState, tuner::TunerController};

use catalogue::{get_catalogue, refresh_catalogue};
use flight::{get_planes, planes_stream};
use maritime::{get_vessels, vessels_stream};
use radio::{
    radio_audio_socket, radio_spectrum_socket, receiver_events_stream, set_radio_modulation,
    set_radio_settings, tune_radio,
};
use tracking::get_tracking_types;
use tuner::{activate_flight, activate_maritime, get_status};

mod catalogue;
mod flight;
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

pub fn router(receiver: TunerController, catalogue: CatalogueState) -> Router {
    Router::new()
        .route("/api/planes", get(get_planes))
        .route("/api/planes/stream", get(planes_stream))
        .route("/api/maritime/vessels", get(get_vessels))
        .route("/api/maritime/vessels/stream", get(vessels_stream))
        .route("/api/health", get(health))
        .route("/api/receiver/status", get(get_status))
        .route("/api/tracking/types", get(get_tracking_types))
        .route("/api/radio/tune", post(tune_radio))
        .route("/api/radio/modulation", post(set_radio_modulation))
        .route("/api/radio/settings", post(set_radio_settings))
        .route("/api/radar/activate", post(activate_flight))
        .route("/api/maritime/activate", post(activate_maritime))
        .route("/api/radio/audio", get(radio_audio_socket))
        .route("/api/radio/spectrum", get(radio_spectrum_socket))
        .route("/api/radio/events", get(receiver_events_stream))
        .route("/api/catalogue", get(get_catalogue))
        .route("/api/catalogue/refresh", post(refresh_catalogue))
        .with_state(receiver)
        .layer(Extension(catalogue))
}

async fn health() -> Json<Value> {
    debug!(target: "rtl_adsb::api", "health requested");
    Json(json!({ "status": "ok" }))
}

#[cfg(test)]
mod tests;
