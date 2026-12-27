use axum::{Json, extract::State};
use serde_json::{Value, json};
use tracing::debug;

use crate::{flight::tracking, tuner::TunerController};

pub(super) async fn get_tracking_types(State(receiver): State<TunerController>) -> Json<Value> {
    debug!(target: "rtl_adsb::api", "tracking types requested");
    Json(json!({
        "active": receiver.tracking_type().id,
        "types": tracking::ALL_TRACKING_TYPES,
    }))
}
