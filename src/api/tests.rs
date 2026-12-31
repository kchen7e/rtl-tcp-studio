use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
    middleware::{self, Next},
    response::Response,
};
use serde_json::{Value, json};

use crate::{
    catalogue::CatalogueState,
    client::ClientGate,
    geo::GeoState,
    radio::{self, Modulation, RadioConfig, RadioState},
    tuner::TunerController,
};

use super::*;

use http_body_util::BodyExt;
use tower::ServiceExt;

use crate::flight::tracker::FlightTracker;
use crate::maritime::model::{ContactKind, VesselUpdate};

const TEST_CLIENT_TOKEN: &str = "test-client-token";

fn test_controller() -> TunerController {
    let radio = RadioState::new(radio::DEFAULT_CONFIG);
    TunerController::new(FlightTracker::new(), radio, false, radio::DEFAULT_CONFIG)
}

async fn inject_test_client_token(mut request: Request<Body>, next: Next) -> Response {
    request.headers_mut().insert(
        "x-client-token",
        header::HeaderValue::from_static(TEST_CLIENT_TOKEN),
    );
    next.run(request).await
}

fn test_router(controller: TunerController) -> Router {
    let catalogue = CatalogueState::open_in_memory().unwrap();
    let geo = GeoState::open_in_memory().unwrap();
    let gate = ClientGate::new();
    assert!(gate.force_acquire(TEST_CLIENT_TOKEN));
    router(controller, catalogue, geo, gate).layer(middleware::from_fn(inject_test_client_token))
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
}

#[tokio::test]
async fn protected_api_requires_the_active_client_token() {
    let gate = ClientGate::new();
    assert!(gate.force_acquire(TEST_CLIENT_TOKEN));
    let app = router(
        test_controller(),
        CatalogueState::open_in_memory().unwrap(),
        GeoState::open_in_memory().unwrap(),
        gate,
    );

    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/planes")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::LOCKED);

    let wrong = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/planes")
                .header("x-client-token", "wrong-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong.status(), StatusCode::LOCKED);

    let header_token = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/planes")
                .header("x-client-token", TEST_CLIENT_TOKEN)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(header_token.status(), StatusCode::OK);

    let query_token = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/planes?client=test-client-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(query_token.status(), StatusCode::OK);

    let health = app
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
}

#[tokio::test]
async fn receiver_events_publish_and_clear_issues() {
    let controller = test_controller();
    let mut events = controller.subscribe_receiver_events();
    let initial = events.borrow_and_update().clone();
    assert!(initial.issue.is_none());
    assert_eq!(initial.revision, 0);

    controller
        .issue_reporter()
        .error("test-source", "hardware failed");
    events.changed().await.unwrap();
    let reported = events.borrow_and_update().clone();
    assert_eq!(reported.issue.unwrap().message, "hardware failed");
    assert_eq!(reported.revision, 1);

    controller
        .activate_radio(RadioConfig {
            frequency_hz: 100_000_000,
            modulation: Modulation::Am,
        })
        .unwrap();
    events.changed().await.unwrap();
    let cleared = events.borrow_and_update().clone();
    assert_eq!(cleared.status.mode, crate::tuner::TunerMode::Radio);
    assert!(cleared.issue.is_none());
    assert_eq!(cleared.revision, 2);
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
    assert_eq!(
        payload["modules"]["radio"]["config"]["frequency_hz"],
        90_900_000
    );
    assert_eq!(
        payload["modules"]["spectrum"]["config"]["frequency_hz"],
        433_920_000
    );
    assert!(
        payload["modules"]["spectrum"]["config"]
            .get("modulation")
            .is_none()
    );
    assert_eq!(
        payload["modules"]["spectrum"]["settings"]["gain_tenths_db"],
        Value::Null
    );
    assert_eq!(payload["tracking"]["id"], "mode_s_1090");
    assert_eq!(payload["tracking"]["name"], "1090 MHz");
    assert_eq!(
        payload["tracking"]["formats"],
        "ADS-B DF17/DF18 · Mode S Standard DF4/DF5/DF11/DF20/DF21"
    );
}

#[tokio::test]
async fn receiver_retry_endpoint_returns_the_current_status() {
    let app = test_router(test_controller());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/receiver/retry")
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
}

#[tokio::test]
async fn geodata_references_reject_an_out_of_range_radius() {
    let app = test_router(test_controller());
    let response = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/geodata/references")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "module": "flight",
                        "latitude": -27.86,
                        "longitude": 153.31,
                        "range_km": 201,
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
    assert!(payload["error"].as_str().unwrap().contains("range_km"));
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
async fn radio_and_spectrum_keep_independent_configurations() {
    let controller = test_controller();

    let response = test_router(controller.clone())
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
    assert_eq!(response.status(), 200);

    let response = test_router(controller.clone())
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
                        "noise_suppression": false,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let response = test_router(controller.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/spectrum/tune")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "frequency_hz": 433_920_000,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let payload: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(payload["mode"], "spectrum");
    assert_eq!(payload["radio"]["frequency_hz"], 124_700_000);
    assert_eq!(
        payload["modules"]["radio"]["config"]["frequency_hz"],
        124_700_000
    );
    assert_eq!(
        payload["modules"]["radio"]["settings"]["gain_tenths_db"],
        496
    );
    assert_eq!(
        payload["modules"]["spectrum"]["config"]["frequency_hz"],
        433_920_000
    );

    let response = test_router(controller.clone())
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
    assert_eq!(response.status(), StatusCode::CONFLICT);

    let response = test_router(controller.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/spectrum/settings")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "gain_tenths_db": 144,
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), 200);

    let response = test_router(controller)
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
    assert_eq!(response.status(), 200);
    let payload: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(payload["mode"], "radio");
    assert_eq!(payload["radio"]["frequency_hz"], 124_700_000);
    assert_eq!(payload["radio"]["modulation"], "am");
    assert_eq!(payload["settings"]["gain_tenths_db"], 496);
    assert_eq!(payload["settings"]["squelch_db"], 12);
    assert_eq!(
        payload["modules"]["spectrum"]["config"]["frequency_hz"],
        433_920_000
    );
    assert_eq!(
        payload["modules"]["spectrum"]["settings"]["gain_tenths_db"],
        144
    );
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
