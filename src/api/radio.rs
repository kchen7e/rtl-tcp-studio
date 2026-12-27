use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures_util::{Stream, stream};
use serde::Deserialize;
use tokio::sync::{broadcast, watch};
use tracing::{debug, info};

use crate::{
    radio::{Modulation, RadioConfig, RadioSettings, RadioState, validate_radio_config},
    tuner::{TunerController, TunerStatus},
};

use super::{ApiError, api_failure};

pub(super) async fn tune_radio(
    State(receiver): State<TunerController>,
    Json(config): Json<RadioConfig>,
) -> Result<Json<TunerStatus>, ApiError> {
    validate_radio_config(&config)
        .map_err(|message| api_failure("radio.tune", StatusCode::BAD_REQUEST, message))?;
    info!(
        target: "rtl_adsb::api",
        operation = "radio.tune",
        frequency_hz = config.frequency_hz,
        modulation = ?config.modulation,
        "API request"
    );

    let result = tokio::task::spawn_blocking(move || receiver.activate_radio(config))
        .await
        .map_err(|error| {
            api_failure(
                "radio.tune",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver switch failed: {error}"),
            )
        })?;
    let status = result
        .map_err(|message| api_failure("radio.tune", StatusCode::SERVICE_UNAVAILABLE, message))?;
    info!(
        target: "rtl_adsb::api",
        operation = "radio.tune",
        mode = ?status.mode,
        frequency_hz = status.radio.frequency_hz,
        modulation = ?status.radio.modulation,
        gain_tenths_db = ?status.settings.gain_tenths_db,
        "receiver updated"
    );
    Ok(Json(status))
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
    info!(
        target: "rtl_adsb::api",
        operation = "radio.modulation",
        modulation = ?modulation,
        "API request"
    );
    let result = tokio::task::spawn_blocking(move || receiver.set_modulation(modulation))
        .await
        .map_err(|error| {
            api_failure(
                "radio.modulation",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver update failed: {error}"),
            )
        })?;
    let status =
        result.map_err(|message| api_failure("radio.modulation", StatusCode::CONFLICT, message))?;
    info!(
        target: "rtl_adsb::api",
        operation = "radio.modulation",
        mode = ?status.mode,
        frequency_hz = status.radio.frequency_hz,
        modulation = ?status.radio.modulation,
        "receiver updated"
    );
    Ok(Json(status))
}

pub(super) async fn set_radio_settings(
    State(receiver): State<TunerController>,
    Json(settings): Json<RadioSettings>,
) -> Result<Json<TunerStatus>, ApiError> {
    info!(
        target: "rtl_adsb::api",
        operation = "radio.settings",
        gain_tenths_db = ?settings.gain_tenths_db,
        squelch_db = ?settings.squelch_db,
        bandwidth_hz = ?settings.bandwidth_hz,
        deemphasis_us = ?settings.deemphasis_us,
        noise_suppression = settings.noise_suppression,
        "API request"
    );
    let result = tokio::task::spawn_blocking(move || receiver.set_settings(settings))
        .await
        .map_err(|error| {
            api_failure(
                "radio.settings",
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("receiver update failed: {error}"),
            )
        })?;
    let status =
        result.map_err(|message| api_failure("radio.settings", StatusCode::CONFLICT, message))?;
    info!(
        target: "rtl_adsb::api",
        operation = "radio.settings",
        mode = ?status.mode,
        gain_tenths_db = ?status.settings.gain_tenths_db,
        squelch_db = ?status.settings.squelch_db,
        bandwidth_hz = ?status.settings.bandwidth_hz,
        deemphasis_us = ?status.settings.deemphasis_us,
        noise_suppression = status.settings.noise_suppression,
        "receiver updated"
    );
    Ok(Json(status))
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

pub(super) async fn receiver_events_stream(
    State(receiver): State<TunerController>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    debug!(target: "rtl_adsb::api", "radio events SSE connected");
    let initial = receiver.receiver_snapshot();
    let events = receiver.subscribe_receiver_events();
    let shutdown = receiver.subscribe_shutdown();

    let stream = stream::unfold(
        (Some(initial), events, shutdown),
        |(initial, mut events, mut shutdown)| async move {
            if *shutdown.borrow() {
                return None;
            }

            let snapshot = if let Some(snapshot) = initial {
                snapshot
            } else {
                tokio::select! {
                    result = events.changed() => {
                        if result.is_err() {
                            return None;
                        }
                        events.borrow_and_update().clone()
                    }
                    _ = shutdown.changed() => return None,
                }
            };

            let event = Event::default()
                .retry(Duration::from_secs(1))
                .json_data(&snapshot)
                .unwrap_or_else(|_| {
                    Event::default().comment("receiver snapshot could not be encoded")
                });
            Some((Ok::<_, Infallible>(event), (None, events, shutdown)))
        },
    );

    Sse::new(stream).keep_alive(KeepAlive::default())
}

pub(super) async fn stream_radio_audio(
    mut socket: WebSocket,
    radio: RadioState,
    mut shutdown: watch::Receiver<bool>,
) {
    debug!(target: "rtl_adsb::api", "radio audio socket connected");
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
    debug!(target: "rtl_adsb::api", "radio audio socket closed");
}

pub(super) async fn stream_radio_spectrum(
    mut socket: WebSocket,
    radio: RadioState,
    mut shutdown: watch::Receiver<bool>,
) {
    debug!(target: "rtl_adsb::api", "radio spectrum socket connected");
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
    debug!(target: "rtl_adsb::api", "radio spectrum socket closed");
}
