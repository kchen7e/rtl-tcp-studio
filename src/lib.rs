#![forbid(unsafe_code)]

mod api;
mod catalogue;
mod client;
mod dsp;
mod flight;
mod geo;
mod hardware;
mod maritime;
mod radio;
mod spectrum;
mod tuner;

use std::{env, error::Error, io::IsTerminal, net::SocketAddr, path::PathBuf};

use tokio::sync::watch;
use tower_http::services::ServeDir;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::{
    catalogue::CatalogueState, client::ClientGate, flight::tracker::FlightTracker, geo::GeoState,
    radio::RadioState, tuner::TunerController,
};

pub fn init_tracing() {
    let default_filter = if cfg!(debug_assertions) {
        "info,rtl_adsb=debug"
    } else {
        "info"
    };
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default_filter));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .compact()
        .try_init();
}

#[derive(Clone, Debug)]
pub struct BackendConfig {
    pub address: SocketAddr,
    pub web_directory: PathBuf,
    pub catalogue_path: PathBuf,
    pub sdr_enabled: bool,
}

#[derive(Clone)]
pub struct BackendController {
    address: SocketAddr,
    shutdown: watch::Sender<bool>,
}

impl BackendController {
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn shutdown(&self) {
        self.shutdown.send_replace(true);
    }
}

pub struct Backend {
    address: SocketAddr,
    controller: BackendController,
    task: tokio::task::JoinHandle<Result<(), String>>,
}

impl Backend {
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn controller(&self) -> BackendController {
        self.controller.clone()
    }

    pub async fn wait(self) -> Result<(), String> {
        self.task
            .await
            .map_err(|error| format!("receiver server task failed: {error}"))?
    }
}

pub async fn start_backend(config: BackendConfig) -> Result<Backend, Box<dyn Error + Send + Sync>> {
    let index_file = config.web_directory.join("index.html");
    if !index_file.is_file() {
        warn!(
            target: "rtl_adsb",
            path = %index_file.display(),
            "frontend bundle not found; run `pnpm run build` in frontend/"
        );
    }
    if let Some(parent) = config.catalogue_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let radar = FlightTracker::new();
    let radio = RadioState::new(radio::DEFAULT_CONFIG);
    let tuner = TunerController::new(radar, radio, config.sdr_enabled, radio::DEFAULT_CONFIG);
    let catalogue = CatalogueState::open(&config.catalogue_path).map_err(std::io::Error::other)?;
    let geo = GeoState::open(&config.catalogue_path).map_err(std::io::Error::other)?;
    let client_gate = ClientGate::new();

    let app = api::router(tuner.clone(), catalogue, geo, client_gate)
        .fallback_service(ServeDir::new(&config.web_directory));

    let listener = tokio::net::TcpListener::bind(config.address).await?;
    let address = listener.local_addr()?;
    info!(target: "rtl_adsb", address = %address, "radar server listening");

    let (shutdown, mut shutdown_rx) = watch::channel(false);
    let tuner_for_serve = tuner.clone();
    let task = tokio::spawn(async move {
        let result = axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                if *shutdown_rx.borrow() {
                    return;
                }
                let _ = shutdown_rx.changed().await;
            })
            .await;
        tuner_for_serve.shutdown();
        result.map_err(|error| error.to_string())
    });

    Ok(Backend {
        address,
        controller: BackendController { address, shutdown },
        task,
    })
}

pub fn default_address() -> Result<SocketAddr, Box<dyn Error + Send + Sync>> {
    Ok(env::var("RADAR_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8000".to_owned())
        .parse()?)
}
