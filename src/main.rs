#![forbid(unsafe_code)]

use std::{env, path::PathBuf};

use rtl_adsb::{BackendConfig, default_address, init_tracing, start_backend};
use tracing::info;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    init_tracing();

    let address = default_address()?;
    let web_directory = env::var_os("RADAR_WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/dist"));
    let catalogue_path = env::var_os("RADAR_CATALOGUE_DB")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/catalogue.sqlite3")
        });
    let sdr_enabled = env::var_os("RADAR_DISABLE_SDR").is_none();

    let backend = start_backend(BackendConfig {
        address,
        web_directory,
        catalogue_path,
        sdr_enabled,
    })
    .await?;

    let _ = tokio::signal::ctrl_c().await;
    info!(target: "rtl_adsb", "shutdown requested");
    backend.controller().shutdown();
    backend.wait().await.map_err(std::io::Error::other)?;

    Ok(())
}
