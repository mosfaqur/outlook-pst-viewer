#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod config;
mod db;
#[cfg(target_os = "windows")]
mod gui_win;
mod preview;
mod pst;
mod server;

use config::AppConfig;
use db::DbManager;
use server::{build_router, AppState};
use std::net::SocketAddr;
use std::process::Command;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("merge") {
        let cfg = AppConfig::from_env_and_args();
        let db = DbManager::new(cfg.db_path.clone()).expect("Failed to initialize SQLite database");
        if args.len() < 3 {
            eprintln!("Usage: outlook-pst-viewer merge <base.pst> <extra1.pst> [extra2.pst ...]");
            std::process::exit(1);
        }
        let base = &args[1];
        let extras = &args[2..];
        if let Err(e) = db::merge::run_merge(&db, base, extras) {
            eprintln!("Merge failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let cfg = AppConfig::from_env_and_args();
    let db = DbManager::new(cfg.db_path.clone()).expect("Failed to initialize SQLite database");
    let state = AppState::new(cfg.clone(), db);

    if cfg.server_only {
        run_server_mode(cfg, state);
        return;
    }

    #[cfg(target_os = "windows")]
    {
        // Launch embedded localhost HTTP backend in a background thread; run Win32/WebView2 GUI on main thread
        let (url_tx, url_rx) = std::sync::mpsc::channel::<String>();
        let state_srv = state.clone();
        let host = cfg.host.clone();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("Failed to build Tokio runtime");
            rt.block_on(async move {
                let st_init = state_srv.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    st_init.init_default_pst();
                })
                .await;

                let app = build_router(state_srv);
                let listener = tokio::net::TcpListener::bind(format!("{host}:0"))
                    .await
                    .expect("Failed to bind localhost port");
                let bound: SocketAddr = listener.local_addr().expect("local_addr");
                let url = format!("http://127.0.0.1:{}/", bound.port());
                let _ = url_tx.send(url);
                let _ = axum::serve(listener, app).await;
            });
        });

        let url = url_rx.recv().expect("Embedded server failed to start");
        gui_win::run_gui(url, state);
    }

    #[cfg(not(target_os = "windows"))]
    {
        run_server_mode(cfg, state);
    }
}

fn run_server_mode(cfg: AppConfig, state: AppState) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to build Tokio runtime");
    rt.block_on(async move {
        let state_init = state.clone();
        let _ = tokio::task::spawn_blocking(move || {
            state_init.init_default_pst();
        })
        .await;

        let app = build_router(state);
        let addr_str = format!("{}:{}", cfg.host, cfg.port);
        let listener = match tokio::net::TcpListener::bind(&addr_str).await {
            Ok(l) => l,
            Err(_) => {
                let fallback = format!("{}:0", cfg.host);
                tokio::net::TcpListener::bind(&fallback)
                    .await
                    .expect("Failed to bind HTTP listener")
            }
        };

        let bound: SocketAddr = listener.local_addr().expect("local_addr");
        let url = format!(
            "http://{}:{}/",
            if bound.ip().is_unspecified() {
                "127.0.0.1".to_string()
            } else {
                bound.ip().to_string()
            },
            bound.port()
        );
        println!("Outlook PST Web Viewer running at {url}");
        println!("Press Ctrl+C to stop.");

        if cfg.open_browser {
            open_in_browser(&url);
        }

        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = tokio::signal::ctrl_c().await;
                println!("\nShutting down Outlook PST Web Viewer...");
            })
            .await
            .expect("HTTP server error");
    });
}

fn open_in_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}
