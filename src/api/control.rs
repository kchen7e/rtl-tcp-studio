use std::time::Duration;

use axum::{
    Extension, Json,
    extract::{
        Request, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tracing::debug;

use crate::{
    client::ClientGate,
    flight::model::PlanesResponse,
    maritime::model::VesselsResponse,
    radio::SpectrumFrame,
    tuner::{ReceiverSnapshot, TunerController},
};

const CLIENT_TOKEN_HEADER: &str = "x-client-token";
const CLIENT_TOKEN_QUERY: &str = "client";
const PING_INTERVAL: Duration = Duration::from_secs(10);
const MAX_MISSED_PONGS: u8 = 3;

pub(super) async fn require_client(
    Extension(gate): Extension<ClientGate>,
    request: Request,
    next: Next,
) -> Response {
    if let Some(token) = request_token(&request)
        && gate.is_owner(token)
    {
        return next.run(request).await;
    }

    debug!(
        target: "rtl_adsb::client",
        path = %request.uri().path(),
        "API request rejected without an active client session"
    );
    (
        StatusCode::LOCKED,
        Json(json!({
            "error": "This receiver is controlled by another browser tab or device."
        })),
    )
        .into_response()
}

fn request_token(request: &Request) -> Option<&str> {
    if let Some(token) = request
        .headers()
        .get(CLIENT_TOKEN_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        return Some(token);
    }

    request.uri().query()?.split('&').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key == CLIENT_TOKEN_QUERY && !value.is_empty()).then_some(value)
    })
}

pub(super) async fn control_socket(
    websocket: WebSocketUpgrade,
    State(receiver): State<TunerController>,
    Extension(gate): Extension<ClientGate>,
) -> Response {
    websocket.on_upgrade(move |socket| run_control_socket(socket, receiver, gate))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ControlView {
    Flight,
    Maritime,
    Radio,
    Spectrum,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientControlMessage {
    Subscribe { view: ControlView },
}

fn parse_subscription(text: &str) -> Option<ControlView> {
    match serde_json::from_str::<ClientControlMessage>(text) {
        Ok(ClientControlMessage::Subscribe { view }) => Some(view),
        Err(error) => {
            debug!(target: "rtl_adsb::client", %error, "ignoring invalid control message");
            None
        }
    }
}

async fn send_json(socket: &mut WebSocket, payload: Value) -> bool {
    let Ok(text) = serde_json::to_string(&payload) else {
        return false;
    };
    socket.send(Message::Text(text.into())).await.is_ok()
}

async fn send_planes(socket: &mut WebSocket, snapshot: PlanesResponse) -> bool {
    send_json(
        socket,
        json!({
            "type": "planes",
            "snapshot": snapshot,
        }),
    )
    .await
}

async fn send_vessels(socket: &mut WebSocket, snapshot: VesselsResponse) -> bool {
    send_json(
        socket,
        json!({
            "type": "vessels",
            "snapshot": snapshot,
        }),
    )
    .await
}

async fn send_spectrum(socket: &mut WebSocket, frame: &SpectrumFrame) -> bool {
    send_json(
        socket,
        json!({
            "type": "spectrum",
            "frame": frame,
        }),
    )
    .await
}

async fn run_control_socket(mut socket: WebSocket, receiver: TunerController, gate: ClientGate) {
    let Some(token) = gate.try_acquire() else {
        debug!(target: "rtl_adsb::client", "control session rejected: receiver already in use");
        let _ = send_json(&mut socket, json!({ "type": "busy" })).await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    debug!(target: "rtl_adsb::client", "control session claimed");

    let mut receiver_events = receiver.subscribe_receiver_events();
    let initial_receiver = receiver_events.borrow_and_update().clone();
    let mut shutdown = receiver.subscribe_shutdown();
    let mut radio_spectrum = receiver.radio().subscribe_spectrum();
    let mut spectrum_enabled = true;
    let mut view: Option<ControlView> = None;

    let claimed = json!({
        "type": "claimed",
        "token": token,
        "receiver": initial_receiver,
    });
    if !send_json(&mut socket, claimed).await {
        gate.release(&token);
        debug!(target: "rtl_adsb::client", "control session closed before handshake completed");
        return;
    }

    if *shutdown.borrow() {
        gate.release(&token);
        let _ = socket.send(Message::Close(None)).await;
        return;
    }

    let mut data_tick = tokio::time::interval(Duration::from_secs(1));
    data_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping_tick = tokio::time::interval(PING_INTERVAL);
    ping_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut awaiting_pong = false;
    let mut missed_pongs: u8 = 0;

    loop {
        tokio::select! {
            _ = shutdown.changed() => break,
            result = receiver_events.changed() => {
                if result.is_err() {
                    break;
                }
                let snapshot: ReceiverSnapshot = receiver_events.borrow_and_update().clone();
                if !send_json(
                    &mut socket,
                    json!({
                        "type": "receiver",
                        "receiver": snapshot,
                    }),
                ).await {
                    break;
                }
            }
            _ = data_tick.tick() => {
                if let Some(active_view) = view {
                    let sent = match active_view {
                        ControlView::Flight => {
                            send_planes(&mut socket, receiver.flight().snapshot()).await
                        }
                        ControlView::Maritime => {
                            send_vessels(&mut socket, receiver.maritime().snapshot()).await
                        }
                        ControlView::Radio | ControlView::Spectrum => true,
                    };
                    if !sent {
                        break;
                    }
                }
            }
            result = radio_spectrum.recv(), if spectrum_enabled => {
                match result {
                    Ok(frame) => {
                        if view == Some(ControlView::Spectrum)
                            && !send_spectrum(&mut socket, frame.as_ref()).await
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        debug!(
                            target: "rtl_adsb::client",
                            skipped,
                            "spectrum frames skipped for control session"
                        );
                    }
                    Err(broadcast::error::RecvError::Closed) => spectrum_enabled = false,
                }
            }
            _ = ping_tick.tick() => {
                if awaiting_pong {
                    missed_pongs = missed_pongs.saturating_add(1);
                    if missed_pongs >= MAX_MISSED_PONGS {
                        debug!(target: "rtl_adsb::client", "control session timed out");
                        break;
                    }
                }
                awaiting_pong = true;
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            message = socket.recv() => {
                match message {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(next_view) = parse_subscription(&text) {
                            view = Some(next_view);
                            let sent = match next_view {
                                ControlView::Flight => {
                                    send_planes(&mut socket, receiver.flight().snapshot()).await
                                }
                                ControlView::Maritime => {
                                    send_vessels(&mut socket, receiver.maritime().snapshot()).await
                                }
                                ControlView::Radio | ControlView::Spectrum => true,
                            };
                            if !sent {
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Pong(_))) => {
                        awaiting_pong = false;
                        missed_pongs = 0;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }

    gate.release(&token);
    let _ = socket.send(Message::Close(None)).await;
    debug!(target: "rtl_adsb::client", "control session released");
}
