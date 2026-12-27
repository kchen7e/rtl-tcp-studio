use axum::{
    Json,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::{broadcast, watch};

use crate::{
    radio::{Modulation, RadioConfig, RadioSettings, RadioState, validate_radio_config},
    tuner::{TunerController, TunerStatus},
};

use super::{ApiError, api_error};

pub(super) async fn tune_radio(
    State(receiver): State<TunerController>,
    Json(config): Json<RadioConfig>,
) -> Result<Json<TunerStatus>, ApiError> {
    validate_radio_config(&config)
        .map_err(|message| api_error(StatusCode::BAD_REQUEST, message))?;

    tokio::task::spawn_blocking(move || receiver.activate_radio(config))
        .await
        .map_err(|error| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver switch failed: {error}"),
            )
        })?
        .map(Json)
        .map_err(|message| api_error(StatusCode::SERVICE_UNAVAILABLE, message))
}

#[derive(Deserialize)]
pub(super) struct ModulationRequest {
    modulation: Modulation,
}

pub(super) async fn set_radio_modulation(
    State(receiver): State<TunerController>,
    Json(request): Json<ModulationRequest>,
) -> Result<Json<TunerStatus>, ApiError> {
    let modulation = request.modulation;
    tokio::task::spawn_blocking(move || receiver.set_modulation(modulation))
        .await
        .map_err(|error| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver update failed: {error}"),
            )
        })?
        .map(Json)
        .map_err(|message| api_error(StatusCode::CONFLICT, message))
}

pub(super) async fn set_radio_settings(
    State(receiver): State<TunerController>,
    Json(settings): Json<RadioSettings>,
) -> Result<Json<TunerStatus>, ApiError> {
    tokio::task::spawn_blocking(move || receiver.set_settings(settings))
        .await
        .map_err(|error| {
            api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver update failed: {error}"),
            )
        })?
        .map(Json)
        .map_err(|message| api_error(StatusCode::CONFLICT, message))
}

pub(super) async fn radio_audio_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<TunerController>,
) -> Response {
    let radio = receiver.radio();
    let shutdown = receiver.subscribe_shutdown();
    websocket
        .on_upgrade(move |socket| stream_radio_audio(socket, radio, shutdown))
        .into_response()
}

pub(super) async fn radio_spectrum_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<TunerController>,
) -> Response {
    let radio = receiver.radio();
    let shutdown = receiver.subscribe_shutdown();
    websocket
        .on_upgrade(move |socket| stream_radio_spectrum(socket, radio, shutdown))
        .into_response()
}

pub(super) async fn stream_radio_audio(
    mut socket: WebSocket,
    radio: RadioState,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut frames = radio.subscribe_audio();

    while !*shutdown.borrow() {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = frames.recv() => match result {
            Ok(bytes) => {
                if socket
                    .send(Message::Binary(bytes.as_ref().clone().into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}

pub(super) async fn stream_radio_spectrum(
    mut socket: WebSocket,
    radio: RadioState,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut frames = radio.subscribe_spectrum();

    while !*shutdown.borrow() {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = frames.recv() => match result {
            Ok(frame) => {
                let Ok(text) = serde_json::to_string(frame.as_ref()) else {
                    break;
                };
                if socket.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
            },
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}
