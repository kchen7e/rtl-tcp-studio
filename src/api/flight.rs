use axum::{Json, extract::State};
use tracing::debug;

use crate::{flight::model::PlanesResponse, tuner::TunerController};

pub(super) async fn get_planes(State(receiver): State<TunerController>) -> Json<PlanesResponse> {
    debug!(target: "rtl_adsb::api", "planes snapshot requested");
    Json(receiver.flight().snapshot())
}
