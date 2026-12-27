use std::{convert::Infallible, time::Duration};

use axum::{
    Json,
    extract::State,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::{Stream, stream};

use crate::{flight::model::PlanesResponse, tuner::TunerController};

pub(super) async fn get_planes(State(receiver): State<TunerController>) -> Json<PlanesResponse> {
    Json(receiver.flight().snapshot())
}

pub(super) async fn planes_stream(
    State(receiver): State<TunerController>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let stream = stream::unfold(
        (receiver.flight(), true, receiver.subscribe_shutdown()),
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
