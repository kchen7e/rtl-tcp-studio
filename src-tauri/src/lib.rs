use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use rtl_adsb::{BackendConfig, BackendController, init_tracing, start_backend};
use rusqlite::{Connection, MAIN_DB, OpenFlags};
use tauri::{
    Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use url::Url;

const CATALOGUE_FILE_NAME: &str = "catalogue.sqlite3";
const LEGACY_BUNDLE_IDENTIFIER: &str = "com.coomera.sdr";

struct DesktopState {
    backend: BackendController,
    backend_thread: Mutex<Option<thread::JoinHandle<()>>>,
    window_url: Url,
    quitting: AtomicBool,
}

fn migrate_legacy_catalogue(
    legacy_app_data_dir: &Path,
    app_data_dir: &Path,
) -> Result<bool, String> {
    let source_path = legacy_app_data_dir.join(CATALOGUE_FILE_NAME);
    let destination_path = app_data_dir.join(CATALOGUE_FILE_NAME);
    if destination_path.exists() || !source_path.is_file() {
        return Ok(false);
    }

    let temporary_path = app_data_dir.join(format!("{CATALOGUE_FILE_NAME}.migrating"));
    if temporary_path.exists() {
        std::fs::remove_file(&temporary_path).map_err(|error| {
            format!("could not remove the unfinished catalogue migration: {error}")
        })?;
    }

    let backup = (|| -> rusqlite::Result<()> {
        let source = Connection::open_with_flags(
            &source_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        source.backup(
            MAIN_DB,
            &temporary_path,
            None::<fn(rusqlite::backup::Progress)>,
        )
    })();
    if let Err(error) = backup {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(format!("could not back up the legacy catalogue: {error}"));
    }

    if let Err(error) = std::fs::rename(&temporary_path, &destination_path) {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(format!("could not install the migrated catalogue: {error}"));
    }

    Ok(true)
}

fn show_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }

    let window_url = app.state::<DesktopState>().window_url.clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(window_url))
        .title("RTL-TCP Studio")
        .inner_size(1440.0, 1100.0)
        .min_inner_size(900.0, 600.0)
        .center()
        .build()?;
    Ok(())
}

fn backend_web_directory(resource_dir: &std::path::Path) -> PathBuf {
    let bundled = resource_dir.join("frontend-dist");
    if bundled.join("index.html").is_file() {
        bundled
    } else {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../frontend/dist")
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    init_tracing();

    let app = tauri::Builder::default()
        .setup(|app| {
            let resource_dir = app.path().resource_dir()?;
            let web_directory = backend_web_directory(&resource_dir);
            let app_data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_data_dir)?;

            let catalogue_path = if let Some(path) = env::var_os("RADAR_CATALOGUE_DB") {
                PathBuf::from(path)
            } else {
                if let Some(legacy_app_data_dir) = app_data_dir
                    .parent()
                    .map(|parent| parent.join(LEGACY_BUNDLE_IDENTIFIER))
                {
                    match migrate_legacy_catalogue(&legacy_app_data_dir, &app_data_dir) {
                        Ok(true) => tracing::info!(
                            target: "rtl_adsb",
                            path = %app_data_dir.join(CATALOGUE_FILE_NAME).display(),
                            "migrated catalogue from legacy app data"
                        ),
                        Ok(false) => {}
                        Err(error) => tracing::warn!(
                            target: "rtl_adsb",
                            %error,
                            "could not migrate the legacy catalogue; starting with a new catalogue"
                        ),
                    }
                }
                app_data_dir.join(CATALOGUE_FILE_NAME)
            };
            let address = env::var("RADAR_ADDR")
                .unwrap_or_else(|_| "127.0.0.1:8000".to_owned())
                .parse::<SocketAddr>()?;
            let sdr_enabled = env::var_os("RADAR_DISABLE_SDR").is_none();
            let config = BackendConfig {
                address,
                web_directory,
                catalogue_path,
                sdr_enabled,
            };

            let (ready_tx, ready_rx) = mpsc::channel::<Result<(BackendController, Url), String>>();
            let backend_thread = thread::Builder::new()
                .name("rtl-tcp-studio-backend".to_owned())
                .spawn(move || {
                    let runtime = match tokio::runtime::Builder::new_multi_thread()
                        .enable_all()
                        .build()
                    {
                        Ok(runtime) => runtime,
                        Err(error) => {
                            let _ = ready_tx.send(Err(error.to_string()));
                            return;
                        }
                    };

                    runtime.block_on(async move {
                        match start_backend(config).await {
                            Ok(backend) => {
                                let url =
                                    match Url::parse(&format!("http://{}/", backend.address())) {
                                        Ok(url) => url,
                                        Err(error) => {
                                            let _ = ready_tx.send(Err(error.to_string()));
                                            return;
                                        }
                                    };
                                if ready_tx.send(Ok((backend.controller(), url))).is_err() {
                                    return;
                                }
                                if let Err(error) = backend.wait().await {
                                    tracing::warn!(
                                        target: "rtl_adsb",
                                        %error,
                                        "backend server stopped"
                                    );
                                }
                            }
                            Err(error) => {
                                let _ = ready_tx.send(Err(error.to_string()));
                            }
                        }
                    });
                })
                .map_err(std::io::Error::other)?;

            let (backend, window_url) = ready_rx
                .recv()
                .map_err(|_| std::io::Error::other("backend startup thread stopped"))?
                .map_err(std::io::Error::other)?;
            let backend_port = backend.address().port();

            app.manage(DesktopState {
                backend,
                backend_thread: Mutex::new(Some(backend_thread)),
                window_url,
                quitting: AtomicBool::new(false),
            });

            let open_item =
                MenuItem::with_id(app, "open", "Open RTL-TCP Studio", true, None::<&str>)?;
            let quit_item =
                MenuItem::with_id(app, "quit", "Quit RTL-TCP Studio", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&open_item, &quit_item])?;
            let icon = app
                .default_window_icon()
                .cloned()
                .ok_or_else(|| std::io::Error::other("missing default window icon"))?;
            let _tray = TrayIconBuilder::new()
                .icon(icon)
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open" => {
                        let _ = show_main_window(app);
                    }
                    "quit" => {
                        app.state::<DesktopState>()
                            .quitting
                            .store(true, Ordering::SeqCst);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let _ = show_main_window(tray.app_handle());
                    }
                })
                .build(app)?;

            show_main_window(app.handle())?;
            tracing::info!(
                target: "rtl_adsb",
                address = %format!("http://127.0.0.1:{backend_port}/"),
                "desktop window opened"
            );
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building RTL-TCP Studio");

    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { code, api, .. } => {
            let state = app_handle.state::<DesktopState>();
            if code.is_none()
                && !state.quitting.load(Ordering::SeqCst)
                && app_handle.webview_windows().is_empty()
            {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            let state = app_handle.state::<DesktopState>();
            state.backend.shutdown();
            if let Some(thread) = state
                .backend_thread
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take()
            {
                let _ = thread.join();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            let _ = show_main_window(app_handle);
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEMP_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "rtl-tcp-studio-migration-{}-{}",
                std::process::id(),
                NEXT_TEMP_DIR.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&path).expect("test directory should be created");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn create_catalogue(path: &Path, title: &str) {
        let connection = Connection::open(path).expect("test catalogue should open");
        connection
            .execute_batch("CREATE TABLE entries (title TEXT NOT NULL);")
            .expect("test catalogue schema should be created");
        connection
            .execute("INSERT INTO entries (title) VALUES (?1)", [title])
            .expect("test catalogue entry should be inserted");
    }

    fn read_title(path: &Path) -> String {
        let connection = Connection::open(path).expect("test catalogue should open");
        connection
            .query_row("SELECT title FROM entries LIMIT 1", [], |row| row.get(0))
            .expect("test catalogue title should be readable")
    }

    #[test]
    fn copies_the_legacy_catalogue_to_the_new_app_data_directory() {
        let root = TestDirectory::new();
        let legacy = root.0.join("legacy");
        let current = root.0.join("current");
        std::fs::create_dir_all(&legacy).expect("legacy directory should be created");
        std::fs::create_dir_all(&current).expect("current directory should be created");
        create_catalogue(&legacy.join(CATALOGUE_FILE_NAME), "Airband");

        assert!(
            migrate_legacy_catalogue(&legacy, &current)
                .expect("catalogue migration should succeed")
        );
        assert_eq!(read_title(&current.join(CATALOGUE_FILE_NAME)), "Airband");
        assert!(legacy.join(CATALOGUE_FILE_NAME).is_file());
        assert!(
            !current
                .join(format!("{CATALOGUE_FILE_NAME}.migrating"))
                .exists()
        );
    }

    #[test]
    fn keeps_an_existing_catalogue_instead_of_overwriting_it() {
        let root = TestDirectory::new();
        let legacy = root.0.join("legacy");
        let current = root.0.join("current");
        std::fs::create_dir_all(&legacy).expect("legacy directory should be created");
        std::fs::create_dir_all(&current).expect("current directory should be created");
        create_catalogue(&legacy.join(CATALOGUE_FILE_NAME), "Legacy");
        create_catalogue(&current.join(CATALOGUE_FILE_NAME), "Existing");

        assert!(
            !migrate_legacy_catalogue(&legacy, &current)
                .expect("existing catalogue should be left in place")
        );
        assert_eq!(read_title(&current.join(CATALOGUE_FILE_NAME)), "Existing");
    }

    #[test]
    fn does_nothing_when_the_legacy_catalogue_is_missing() {
        let root = TestDirectory::new();
        let legacy = root.0.join("legacy");
        let current = root.0.join("current");
        std::fs::create_dir_all(&legacy).expect("legacy directory should be created");
        std::fs::create_dir_all(&current).expect("current directory should be created");

        assert!(
            !migrate_legacy_catalogue(&legacy, &current)
                .expect("missing legacy catalogue should be skipped")
        );
        assert!(!current.join(CATALOGUE_FILE_NAME).exists());
    }
}
