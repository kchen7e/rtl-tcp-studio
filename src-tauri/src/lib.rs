use std::{
    env,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use rtl_adsb::{BackendConfig, BackendController, init_tracing, start_backend};
use tauri::{
    Manager, RunEvent, WebviewUrl, WebviewWindowBuilder,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use url::Url;

struct DesktopState {
    backend: BackendController,
    backend_thread: Mutex<Option<thread::JoinHandle<()>>>,
    window_url: Url,
    quitting: AtomicBool,
}

fn show_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        window.set_focus()?;
        return Ok(());
    }

    let window_url = app.state::<DesktopState>().window_url.clone();
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(window_url))
        .title("Coomera SDR")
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

            let catalogue_path = env::var_os("RADAR_CATALOGUE_DB")
                .map(PathBuf::from)
                .unwrap_or_else(|| app_data_dir.join("catalogue.sqlite3"));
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
                .name("coomera-sdr-backend".to_owned())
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

            let open_item = MenuItem::with_id(app, "open", "Open Coomera SDR", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit Coomera SDR", true, None::<&str>)?;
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
        .expect("error while building Coomera SDR");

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
