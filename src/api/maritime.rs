use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::{Stream, stream};

use crate::{maritime::model::VesselsResponse, tuner::TunerController};

pub(super) async fn get_vessels(State(receiver): State<TunerController>) -> Json<VesselsResponse> {
    Json(receiver.maritime().snapshot())
}

pub(super) async fn vessels_stream(
    State(receiver): State<TunerController>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = stream::unfold(
        (receiver.maritime(), true, receiver.subscribe_shutdown()),
        |(tracker, first, mut shutdown)| async move {
            if *shutdown.borrow() {
                return None;
            }
            if !first {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = shutdown.changed() => return None,
                }
            }
            let snapshot = tracker.snapshot();
            let event = Event::default()
                .retry(Duration::from_secs(1))
                .json_data(&snapshot)
                .unwrap_or_else(|_| {
                    Event::default().comment("vessel snapshot could not be encoded")
                });
            Some((Ok::<_, Infallible>(event), (tracker, false, shutdown)))
        },
    );

    Sse::new(stream).keep_alive(KeepAlive::default())
}
