use axum::{Json, extract::State, http::StatusCode};
use tracing::{debug, info};

use crate::tuner::{TunerController, TunerStatus};

use super::{ApiError, api_failure};

pub(super) async fn get_status(State(receiver): State<TunerController>) -> Json<TunerStatus> {
    debug!(target: "rtl_adsb::api", "receiver status requested");
    Json(receiver.status())
}

pub(super) async fn activate_flight(
    State(receiver): State<TunerController>,
) -> Result<Json<TunerStatus>, ApiError> {
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.activate",
        profile = "flight",
        "API request"
    );
    let result = tokio::task::spawn_blocking(move || receiver.activate_flight())
        .await
        .map_err(|error| {
            api_failure(
                "receiver.activate",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver switch failed: {error}"),
            )
        })?;
    let status = result.map_err(|message| {
        api_failure(
            "receiver.activate",
            StatusCode::SERVICE_UNAVAILABLE,
            message,
        )
    })?;
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.activate",
        mode = ?status.mode,
        frequency_hz = ?status.tracking.frequency_hz,
        "receiver updated"
    );
    Ok(Json(status))
}

pub(super) async fn activate_maritime(
    State(receiver): State<TunerController>,
) -> Result<Json<TunerStatus>, ApiError> {
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.activate",
        profile = "maritime",
        "API request"
    );
    let result = tokio::task::spawn_blocking(move || receiver.activate_maritime())
        .await
        .map_err(|error| {
            api_failure(
                "receiver.activate",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver switch failed: {error}"),
            )
        })?;
    let status = result.map_err(|message| {
        api_failure(
            "receiver.activate",
            StatusCode::SERVICE_UNAVAILABLE,
            message,
        )
    })?;
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.activate",
        mode = ?status.mode,
        frequency_hz = ?status.tracking.frequency_hz,
        "receiver updated"
    );
    Ok(Json(status))
}

pub(super) async fn retry_receiver(
    State(receiver): State<TunerController>,
) -> Result<Json<TunerStatus>, ApiError> {
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.retry",
        "API request"
    );
    let result = tokio::task::spawn_blocking(move || receiver.retry_hardware())
        .await
        .map_err(|error| {
            api_failure(
                "receiver.retry",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver retry failed: {error}"),
            )
        })?;
    let status = result.map_err(|message| {
        api_failure("receiver.retry", StatusCode::SERVICE_UNAVAILABLE, message)
    })?;
    info!(
        target: "rtl_adsb::api",
        operation = "receiver.retry",
        mode = ?status.mode,
        "receiver retried"
    );
    Ok(Json(status))
}
