use axum::{Json, extract::State};
use tracing::debug;

use crate::{maritime::model::VesselsResponse, tuner::TunerController};

pub(super) async fn get_vessels(State(receiver): State<TunerController>) -> Json<VesselsResponse> {
    debug!(target: "rtl_adsb::api", "vessels snapshot requested");
    Json(receiver.maritime().snapshot())
}
