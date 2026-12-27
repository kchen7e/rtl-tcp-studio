#![forbid(unsafe_code)]

mod api;
mod catalogue;
mod flight;
mod hardware;
mod maritime;
mod radio;
mod tuner;

use std::{env, net::SocketAddr, path::PathBuf};

use tower_http::services::ServeDir;

use crate::{
    catalogue::CatalogueState,
    flight::tracker::FlightTracker,
    radio::{RadioConfig, RadioState},
    tuner::TunerController,
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let address: SocketAddr = env::var("RADAR_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8000".to_owned())
        .parse()?;
    let web_directory = env::var_os("RADAR_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/dist"));
    let index_file = web_directory.join("index.html");

    if !index_file.is_file() {
        eprintln!(
            "Frontend bundle not found at {}. Run `pnpm run build` in frontend/.",
            index_file.display()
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

    let app = api::router(tuner.clone(), catalogue).fallback_service(ServeDir::new(&web_directory));

    let listener = tokio::net::TcpListener::bind(address).await?;
    let listening_address = listener.local_addr()?;
    println!("Radar server listening at http://{listening_address}");

    let server_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal(tuner.clone()))
        .await;

    tuner.shutdown();
    server_result?;

    Ok(())
}

async fn shutdown_signal(tuner: TunerController) {
    let _ = tokio::signal::ctrl_c().await;
    tuner.shutdown();
}
