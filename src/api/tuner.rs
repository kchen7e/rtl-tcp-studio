use axum::{Json, extract::State, http::StatusCode};

use crate::tuner::{TunerController, TunerStatus};

use super::{ApiError, api_error};

pub(super) async fn get_status(State(receiver): State<TunerController>) -> Json<TunerStatus> {
    Json(receiver.status())
}

pub(super) async fn activate_flight(
    State(receiver): State<TunerController>,
) -> Result<Json<TunerStatus>, ApiError> {
    receiver
        .activate_flight()
        .map(Json)
        .map_err(|message| api_error(StatusCode::SERVICE_UNAVAILABLE, message))
}

pub(super) async fn activate_maritime(
    State(receiver): State<TunerController>,
) -> Result<Json<TunerStatus>, ApiError> {
    receiver
        .activate_maritime()
        .map(Json)
        .map_err(|message| api_error(StatusCode::SERVICE_UNAVAILABLE, message))
}
