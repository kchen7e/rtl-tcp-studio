use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::{Stream, stream};
use serde::Serialize;
use tracing::debug;

use crate::{
    maritime::model::VesselsResponse,
    tuner::{ReceiverSnapshot, TunerController},
};

#[derive(Serialize)]
pub(super) struct VesselsSnapshot {
    #[serde(flatten)]
    vessels: VesselsResponse,
    receiver: ReceiverSnapshot,
}

pub(super) async fn get_vessels(State(receiver): State<TunerController>) -> Json<VesselsSnapshot> {
    debug!(target: "rtl_adsb::api", "vessels snapshot requested");
    Json(VesselsSnapshot {
        vessels: receiver.maritime().snapshot(),
        receiver: receiver.receiver_snapshot(),
    })
}

pub(super) async fn vessels_stream(
    State(receiver): State<TunerController>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    debug!(target: "rtl_adsb::api", "vessels SSE connected");
    let stream = stream::unfold((receiver, true), |(receiver, first)| async move {
        let mut shutdown = receiver.subscribe_shutdown();
        if *shutdown.borrow() {
            return None;
        }
        if !first {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                _ = shutdown.changed() => return None,
            }
        }
        let snapshot = VesselsSnapshot {
            vessels: receiver.maritime().snapshot(),
            receiver: receiver.receiver_snapshot(),
        };
        let event = Event::default()
            .retry(Duration::from_secs(1))
            .json_data(&snapshot)
            .unwrap_or_else(|_| Event::default().comment("vessel snapshot could not be encoded"));
        Some((Ok::<_, Infallible>(event), (receiver, false)))
    });

    Sse::new(stream).keep_alive(KeepAlive::default())
}
