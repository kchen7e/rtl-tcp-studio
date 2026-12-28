#![forbid(unsafe_code)]

mod api;
mod catalogue;
mod client;
mod flight;
mod hardware;
mod maritime;
mod radio;
mod tuner;

use std::{env, io::IsTerminal, net::SocketAddr, path::PathBuf};

use tower_http::services::ServeDir;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::{
    catalogue::CatalogueState,
    client::ClientGate,
    flight::tracker::FlightTracker,
    radio::{RadioConfig, RadioState},
    tuner::TunerController,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,rtl_adsb=debug"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .compact()
        .init();

    let address: SocketAddr = env::var("RADAR_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8000".to_owned())
        .parse()?;
    let web_directory = env::var_os("RADAR_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/dist"));
    let index_file = web_directory.join("index.html");

    if !index_file.is_file() {
        warn!(
            target: "rtl_adsb",
            path = %index_file.display(),
            "frontend bundle not found; run `pnpm run build` in frontend/"
        );
    }

    let radar = FlightTracker::new();
    let radio = RadioState::new(RadioConfig::default());
    let sdr_enabled = env::var_os("RADAR_DISABLE_SDR").is_none();
    let tuner = TunerController::new(radar, radio, sdr_enabled, RadioConfig::default());
    let catalogue_path = env::var_os("RADAR_CATALOGUE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/catalogue.sqlite3")
        });
    let catalogue = CatalogueState::open(&catalogue_path).map_err(std::io::Error::other)?;
    let client_gate = ClientGate::new();

    let app = api::router(tuner.clone(), catalogue, client_gate)
        .fallback_service(ServeDir::new(&web_directory));

    let listener = tokio::net::TcpListener::bind(address).await?;
    let listening_address = listener.local_addr()?;
    info!(target: "rtl_adsb", address = %listening_address, "radar server listening");

    let server_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(tuner.clone()))
        .await;

    tuner.shutdown();
    server_result?;

    Ok(())
}

async fn shutdown_signal(tuner: TunerController) {
    let _ = tokio::signal::ctrl_c().await;
    info!(target: "rtl_adsb", "shutdown requested");
    tuner.shutdown();
}
