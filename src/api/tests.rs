use axum::{Router, http::StatusCode};
use serde_json::{Value, json};

use crate::{
    catalogue::CatalogueState,
    radio::{Modulation, RadioConfig, RadioState},
    tuner::TunerController,
};

use super::*;

use axum::{
    body::Body,
    http::{Request, header},
};
use http_body_util::BodyExt;
use tower::ServiceExt;

use crate::flight::tracker::FlightTracker;
use crate::maritime::model::{ContactKind, VesselUpdate};

fn test_controller() -> TunerController {
    let radio = RadioState::new(RadioConfig::default());
    TunerController::new(FlightTracker::new(), radio, false, RadioConfig::default())
}

fn test_router(controller: TunerController) -> Router {
    let catalogue = CatalogueState::open_in_memory().unwrap();
    router(controller, catalogue)
}

async fn next_sse_json(body: &mut Body) -> (String, Value) {
    let frame = tokio::time::timeout(std::time::Duration::from_secs(1), body.frame())
        .await
        .expect("the SSE event should arrive promptly")
        .expect("the stream should remain open")
        .expect("the SSE event should be a data frame");
    let data = frame.into_data().expect("the SSE event should carry data");
    let text = String::from_utf8_lossy(&data).into_owned();
    let json_line = text
        .lines()
        .find_map(|line| line.strip_prefix("data: "))
        .expect("the SSE event should have a data field");
    let payload: Value = serde_json::from_str(json_line).unwrap();
    (text, payload)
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
    assert_eq!(payload["receiver"]["status"]["mode"], "radar");
    assert_eq!(payload["receiver"]["issue"], Value::Null);
    assert_eq!(payload["receiver"]["revision"], 0);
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
    assert_eq!(payload["receiver"]["status"]["mode"], "radar");
    assert_eq!(payload["receiver"]["issue"], Value::Null);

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
async fn vessels_endpoint_returns_the_expected_envelope() {
    let app = test_router(test_controller());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/maritime/vessels")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), 200);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let payload: Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(payload["count"], 0);
    assert_eq!(payload["active_secs"], 300);
    assert_eq!(payload["expiry_secs"], 1800);
    assert_eq!(payload["vessels"], json!([]));
    assert_eq!(payload["receiver"]["status"]["mode"], "radar");
    assert_eq!(payload["receiver"]["issue"], Value::Null);
    assert_eq!(payload["receiver"]["revision"], 0);
}

#[tokio::test]
async fn vessels_stream_sends_an_immediate_snapshot_event() {
    let controller = test_controller();
    let app = test_router(controller.clone());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/maritime/vessels/stream")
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
    assert_eq!(payload["active_secs"], 300);
    assert_eq!(payload["expiry_secs"], 1800);
    assert_eq!(payload["receiver"]["status"]["mode"], "radar");
    assert_eq!(payload["receiver"]["issue"], Value::Null);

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
async fn radio_events_stream_pushes_issues_and_clears_them_after_success() {
    let controller = test_controller();
    let app = test_router(controller.clone());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/api/radio/events")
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
    let (_, initial) = next_sse_json(&mut body).await;
    assert_eq!(initial["status"]["mode"], "radar");
    assert_eq!(initial["status"]["sdr_enabled"], false);
    assert_eq!(initial["issue"], Value::Null);
    assert_eq!(initial["revision"], 0);

    controller
        .issue_reporter()
        .error("test-source", "hardware failed");
    let (_, reported) = next_sse_json(&mut body).await;
    assert_eq!(reported["issue"]["severity"], "error");
    assert_eq!(reported["issue"]["source"], "test-source");
    assert_eq!(reported["issue"]["message"], "hardware failed");
    assert_eq!(reported["revision"], 1);

    controller
        .activate_radio(RadioConfig {
            frequency_hz: 100_000_000,
            modulation: Modulation::Am,
        })
        .unwrap();
    let (_, cleared) = next_sse_json(&mut body).await;
    assert_eq!(cleared["status"]["mode"], "radio");
    assert_eq!(cleared["issue"], Value::Null);
    assert_eq!(cleared["revision"], 2);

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
async fn maritime_mode_can_be_activated_and_returns_tracked_vessels() {
    let controller = test_controller();
    controller.maritime().record(
        VesselUpdate {
            mmsi: 477_553_000,
            kind: ContactKind::Vessel,
            name: Some("MV Example".to_owned()),
            speed_over_ground_knots: Some(12.4),
            ..Default::default()
        },
        crate::maritime::tracker::unix_seconds(),
    );

    let activate_response = test_router(controller.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/maritime/activate")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(activate_response.status(), 200);
    let body = activate_response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["mode"], "maritime");

    let vessels_response = test_router(controller)
        .oneshot(
            Request::builder()
                .uri("/api/maritime/vessels")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(vessels_response.status(), 200);
    let body = vessels_response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes();
    let payload: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["count"], 1);
    assert_eq!(payload["vessels"][0]["mmsi"], 477_553_000);
    assert_eq!(payload["vessels"][0]["name"], "MV Example");
    assert_eq!(payload["vessels"][0]["speed_over_ground_knots"], 12.4);
    assert_eq!(payload["vessels"][0]["kind"], "vessel");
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
