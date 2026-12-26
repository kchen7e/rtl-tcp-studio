use axum::{
    Json, Router,
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::{
    model::PlanesResponse,
    radio::{RadioConfig, RadioState, validate_radio_config},
    receiver::{ReceiverController, ReceiverStatus},
};

type ApiError = (StatusCode, Json<Value>);

fn api_error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({ "error": message.into() })))
}

pub fn router(receiver: ReceiverController) -> Router {
    Router::new()
        .route("/api/planes", get(get_planes))
        .route("/api/health", get(health))
        .route("/api/receiver/status", get(get_status))
        .route("/api/radio/tune", post(tune_radio))
        .route("/api/radar/activate", post(activate_radar))
        .route("/api/radio/audio", get(radio_audio_socket))
        .route("/api/radio/spectrum", get(radio_spectrum_socket))
        .with_state(receiver)
}

async fn get_planes(State(receiver): State<ReceiverController>) -> Json<PlanesResponse> {
    Json(receiver.radar().snapshot())
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

async fn get_status(State(receiver): State<ReceiverController>) -> Json<ReceiverStatus> {
    Json(receiver.status())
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
    websocket
        .on_upgrade(move |socket| stream_radio_audio(socket, receiver.radio()))
        .into_response()
}

async fn radio_spectrum_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<ReceiverController>,
) -> Response {
    websocket
        .on_upgrade(move |socket| stream_radio_spectrum(socket, receiver.radio()))
        .into_response()
}

async fn stream_radio_audio(mut socket: WebSocket, radio: RadioState) {
    let mut frames = radio.subscribe_audio();

    loop {
        match frames.recv().await {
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
        }
    }
}

async fn stream_radio_spectrum(mut socket: WebSocket, radio: RadioState) {
    let mut frames = radio.subscribe_spectrum();

    loop {
        match frames.recv().await {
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
        }
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{Request, header},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::{radar::RadarState, radio::Modulation};

    use super::*;

    fn test_controller() -> ReceiverController {
        let radio = RadioState::new(RadioConfig::default());
        ReceiverController::new(RadarState::new(), radio, false, RadioConfig::default())
    }

    #[tokio::test]
    async fn planes_endpoint_returns_the_expected_envelope() {
        let app = router(test_controller());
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
        assert_eq!(payload["window_mins"], 30);
        assert_eq!(payload["planes"], json!([]));
    }

    #[tokio::test]
    async fn receiver_status_returns_the_initial_radio_configuration() {
        let app = router(test_controller());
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
    }

    #[tokio::test]
    async fn tune_rejects_an_out_of_range_frequency() {
        let app = router(test_controller());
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
        let tune_response = router(controller.clone())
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

        let radar_response = router(controller)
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
