use std::{convert::Infallible, time::Duration};

use axum::{
    Extension, Json, Router,
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use futures_util::{Stream, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::{
    catalogue::{CatalogueQuery, CatalogueRefreshReport, CatalogueResponse, CatalogueState},
    flight::{model::PlanesResponse, tracking},
    radio::{Modulation, RadioConfig, RadioSettings, RadioState, validate_radio_config},
    tuner::{ReceiverController, ReceiverStatus},
};

type ApiError = (StatusCode, Json<Value>);

fn api_error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({ "error": message.into() })))
}

pub fn router(receiver: ReceiverController, catalogue: CatalogueState) -> Router {
    Router::new()
        .route("/api/planes", get(get_planes))
        .route("/api/planes/stream", get(planes_stream))
        .route("/api/health", get(health))
        .route("/api/receiver/status", get(get_status))
        .route("/api/tracking/types", get(get_tracking_types))
        .route("/api/radio/tune", post(tune_radio))
        .route("/api/radio/modulation", post(set_radio_modulation))
        .route("/api/radio/settings", post(set_radio_settings))
        .route("/api/radar/activate", post(activate_radar))
        .route("/api/radio/audio", get(radio_audio_socket))
        .route("/api/radio/spectrum", get(radio_spectrum_socket))
        .route("/api/catalogue", get(get_catalogue))
        .route("/api/catalogue/refresh", post(refresh_catalogue))
        .with_state(receiver)
        .layer(Extension(catalogue))
}

async fn get_planes(State(receiver): State<ReceiverController>) -> Json<PlanesResponse> {
    Json(receiver.radar().snapshot())
}

async fn planes_stream(
    State(receiver): State<ReceiverController>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = stream::unfold(
        (receiver.radar(), true, receiver.subscribe_shutdown()),
        |(radar, first, mut shutdown)| async move {
            if *shutdown.borrow() {
                return None;
            }
            if !first {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = shutdown.changed() => return None,
                }
            }
            let snapshot = radar.snapshot();
            let event = Event::default()
                .retry(Duration::from_secs(1))
                .json_data(&snapshot)
                .unwrap_or_else(|_| {
                    Event::default().comment("aircraft snapshot could not be encoded")
                });
            Some((Ok::<_, Infallible>(event), (radar, false, shutdown)))
        },
    );

    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn get_status(State(receiver): State<ReceiverController>) -> Json<ReceiverStatus> {
    Json(receiver.status())
}

async fn get_tracking_types(State(receiver): State<ReceiverController>) -> Json<Value> {
    Json(json!({
        "active": receiver.tracking_type().id,
        "types": tracking::ALL_TRACKING_TYPES,
    }))
}

async fn get_catalogue(
    Extension(catalogue): Extension<CatalogueState>,
    Query(query): Query<CatalogueQuery>,
) -> Result<Json<CatalogueResponse>, ApiError> {
    catalogue
        .list(&query)
        .map(Json)
        .map_err(|message| api_error(StatusCode::INTERNAL_SERVER_ERROR, message))
}

async fn refresh_catalogue(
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

async fn tune_radio(
    State(receiver): State<ReceiverController>,
    Json(config): Json<RadioConfig>,
) -> Result<Json<ReceiverStatus>, ApiError> {
    validate_radio_config(&config)
        .map_err(|message| api_error(StatusCode::BAD_REQUEST, message))?;

    receiver
        .activate_radio(config)
        .map(Json)
        .map_err(|message| api_error(StatusCode::SERVICE_UNAVAILABLE, message))
}

#[derive(Deserialize)]
struct ModulationRequest {
    modulation: Modulation,
}

async fn set_radio_modulation(
    State(receiver): State<ReceiverController>,
    Json(request): Json<ModulationRequest>,
) -> Result<Json<ReceiverStatus>, ApiError> {
    receiver
        .set_modulation(request.modulation)
        .map(Json)
        .map_err(|message| api_error(StatusCode::CONFLICT, message))
}

async fn set_radio_settings(
    State(receiver): State<ReceiverController>,
    Json(settings): Json<RadioSettings>,
) -> Result<Json<ReceiverStatus>, ApiError> {
    receiver
        .set_settings(settings)
        .map(Json)
        .map_err(|message| api_error(StatusCode::CONFLICT, message))
}

async fn activate_radar(
    State(receiver): State<ReceiverController>,
) -> Result<Json<ReceiverStatus>, ApiError> {
    receiver
        .activate_radar()
        .map(Json)
        .map_err(|message| api_error(StatusCode::SERVICE_UNAVAILABLE, message))
}

async fn radio_audio_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<ReceiverController>,
) -> Response {
    let radio = receiver.radio();
    let shutdown = receiver.subscribe_shutdown();
    websocket
        .on_upgrade(move |socket| stream_radio_audio(socket, radio, shutdown))
        .into_response()
}

async fn radio_spectrum_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<ReceiverController>,
) -> Response {
    let radio = receiver.radio();
    let shutdown = receiver.subscribe_shutdown();
    websocket
        .on_upgrade(move |socket| stream_radio_spectrum(socket, radio, shutdown))
        .into_response()
}

async fn stream_radio_audio(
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

async fn stream_radio_spectrum(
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

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{Request, header},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::{catalogue::CatalogueState, flight::tracker::RadarState, radio::Modulation};

    use super::*;

    fn test_controller() -> ReceiverController {
        let radio = RadioState::new(RadioConfig::default());
        ReceiverController::new(RadarState::new(), radio, false, RadioConfig::default())
    }

    fn test_router(controller: ReceiverController) -> Router {
        let catalogue = CatalogueState::open_in_memory().unwrap();
        router(controller, catalogue)
    }

    #[tokio::test]
    async fn planes_endpoint_returns_the_expected_envelope() {
        let app = test_router(test_controller());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/planes")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(payload["count"], 0);
        assert_eq!(payload["active_secs"], 8);
        assert_eq!(payload["expiry_secs"], 60);
        assert_eq!(payload["identity_cache_secs"], 300);
        assert_eq!(payload["planes"], json!([]));
    }

    #[tokio::test]
    async fn planes_stream_sends_an_immediate_snapshot_event() {
        let controller = test_controller();
        let app = test_router(controller.clone());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/planes/stream")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
        assert!(
            response.headers()[header::CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/event-stream")
        );

        let mut body = response.into_body();
        let frame = tokio::time::timeout(std::time::Duration::from_millis(500), body.frame())
            .await
            .expect("the initial snapshot should arrive promptly")
            .expect("the stream should remain open")
            .expect("the snapshot should be a data frame");
        let data = frame.into_data().expect("the SSE event should carry data");
        let text = String::from_utf8_lossy(&data);
        let json_line = text
            .lines()
            .find_map(|line| line.strip_prefix("data: "))
            .expect("the event should have a data field");
        let payload: Value = serde_json::from_str(json_line).unwrap();

        assert!(text.contains("retry: 1000"));
        assert_eq!(payload["count"], 0);
        assert_eq!(payload["active_secs"], 8);
        assert_eq!(payload["expiry_secs"], 60);

        controller.shutdown();
        let ended = tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while let Some(frame) = body.frame().await {
                frame.expect("the stream should end cleanly after shutdown");
            }
        })
        .await;
        assert!(ended.is_ok(), "the SSE stream should close after shutdown");
    }

    #[tokio::test]
    async fn tracking_types_endpoint_exposes_the_protocol_registry() {
        let app = test_router(test_controller());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/tracking/types")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["active"], "mode_s_1090");
        assert_eq!(payload["types"].as_array().unwrap().len(), 5);
        assert_eq!(
            payload["types"][0]["formats"],
            "ADS-B DF17/DF18 · Mode S Standard DF4/DF5/DF11/DF20/DF21"
        );
        assert_eq!(payload["types"][0]["available"], true);
        assert_eq!(payload["types"][1]["id"], "mode_s_standard");
        assert_eq!(payload["types"][1]["available"], true);
        assert!(payload["types"][0].get("protocol").is_none());
    }

    #[tokio::test]
    async fn receiver_status_returns_the_initial_radio_configuration() {
        let app = test_router(test_controller());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/receiver/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();

        assert_eq!(payload["mode"], "radar");
        assert_eq!(payload["sdr_enabled"], false);
        assert_eq!(payload["radio"]["frequency_hz"], 90_900_000);
        assert_eq!(payload["radio"]["modulation"], "wfm");
        assert_eq!(payload["tracking"]["id"], "mode_s_1090");
        assert_eq!(payload["tracking"]["name"], "1090 MHz");
        assert_eq!(
            payload["tracking"]["formats"],
            "ADS-B DF17/DF18 · Mode S Standard DF4/DF5/DF11/DF20/DF21"
        );
    }

    #[tokio::test]
    async fn tune_rejects_an_out_of_range_frequency() {
        let app = test_router(test_controller());
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/tune")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "frequency_hz": 10,
                            "modulation": "am",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert!(payload["error"].as_str().unwrap().contains("frequency"));
    }

    #[tokio::test]
    async fn radio_and_radar_modes_can_be_switched_without_an_sdr() {
        let controller = test_controller();
        let tune_response = test_router(controller.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/tune")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "frequency_hz": 124_700_000,
                            "modulation": "am",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(tune_response.status(), 200);
        let body = tune_response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["mode"], "radio");
        assert_eq!(payload["radio"]["frequency_hz"], 124_700_000);
        assert_eq!(payload["radio"]["modulation"], "am");

        let radar_response = test_router(controller)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radar/activate")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(radar_response.status(), 200);
        let body = radar_response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["mode"], "radar");
    }

    #[tokio::test]
    async fn modulation_changes_without_retuning_the_frequency() {
        let controller = test_controller();
        let tune_response = test_router(controller.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/tune")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "frequency_hz": 124_700_000,
                            "modulation": "am",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(tune_response.status(), 200);

        let modulation_response = test_router(controller)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/modulation")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "modulation": "nfm" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(modulation_response.status(), 200);
        let body = modulation_response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["mode"], "radio");
        assert_eq!(payload["radio"]["frequency_hz"], 124_700_000);
        assert_eq!(payload["radio"]["modulation"], "nfm");
    }

    #[tokio::test]
    async fn reception_settings_apply_without_changing_frequency() {
        let controller = test_controller();
        let tune_response = test_router(controller.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/tune")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "frequency_hz": 100_000_000,
                            "modulation": "am",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(tune_response.status(), 200);

        let settings_response = test_router(controller.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/settings")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "gain_tenths_db": 496,
                            "squelch_db": 12,
                            "bandwidth_hz": 3000,
                            "deemphasis_us": 75,
                            "noise_suppression": true,
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(settings_response.status(), 200);
        let body = settings_response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["radio"]["frequency_hz"], 100_000_000);
        assert_eq!(payload["radio"]["modulation"], "am");
        assert_eq!(payload["settings"]["gain_tenths_db"], 496);
        assert_eq!(payload["settings"]["squelch_db"], 12);
        assert_eq!(payload["settings"]["bandwidth_hz"], 3000);
        assert_eq!(payload["settings"]["deemphasis_us"], 75);
        assert_eq!(payload["settings"]["noise_suppression"], true);

        let modulation_response = test_router(controller)
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/radio/modulation")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "modulation": "wfm" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = modulation_response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["radio"]["modulation"], "wfm");
        assert_eq!(payload["settings"]["noise_suppression"], false);
    }

    #[tokio::test]
    async fn catalogue_endpoint_starts_empty_with_its_sources() {
        let app = test_router(test_controller());
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/catalogue")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), 200);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let payload: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["total"], 0);
        assert_eq!(payload["entries"], json!([]));
        assert_eq!(payload["sources"].as_array().unwrap().len(), 8);
    }

    #[test]
    fn every_modulation_round_trips_through_json() {
        for modulation in [
            Modulation::Wfm,
            Modulation::Nfm,
            Modulation::Am,
            Modulation::Usb,
            Modulation::Lsb,
            Modulation::Cw,
            Modulation::Pm,
        ] {
            let config = RadioConfig {
                frequency_hz: 100_000_000,
                modulation,
            };
            let encoded = serde_json::to_string(&config).unwrap();
            let decoded: RadioConfig = serde_json::from_str(&encoded).unwrap();
            assert_eq!(decoded, config);
        }
    }
}
