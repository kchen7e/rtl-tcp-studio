use axum::{Json, extract::State};
use serde_json::{Value, json};

use crate::{flight::tracking, tuner::TunerController};

pub(super) async fn get_tracking_types(State(receiver): State<TunerController>) -> Json<Value> {
    Json(json!({
        "active": receiver.tracking_type().id,
        "types": tracking::ALL_TRACKING_TYPES,
    }))
}
