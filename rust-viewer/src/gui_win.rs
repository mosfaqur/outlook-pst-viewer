#![cfg(target_os = "windows")]

use crate::server::AppState;
use std::path::PathBuf;
use std::process::Command;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

enum UserEvent {
    OpenUrlInNewWindow(String),
    ReloadUi,
    ShowError(String),
}

fn make_outlook_icon() -> Option<Icon> {
    // 32x32 RGBA Outlook-blue (#0078d4) rounded tile with white envelope glyph
    let w = 32usize;
    let h = 32usize;
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let in_box = x >= 2 && x < 30 && y >= 2 && y < 30;
            if !in_box {
                continue;
            }
            // Background #0078d4
            let mut r = 0u8;
            let mut g = 120u8;
            let mut b = 212u8;
            let a = 255u8;

            // Envelope border (x: 6..26, y: 9..23)
            let in_env = x >= 6 && x < 26 && y >= 9 && y < 23;
            if in_env {
                let is_border = x == 6 || x == 25 || y == 9 || y == 22;
                // V-flap lines from (6,10) -> (16,17) -> (25,10)
                let dx_left = (x as isize) - 6;
                let expected_y_left = 10 + (dx_left * 7) / 10;
                let dx_right = 25 - (x as isize);
                let expected_y_right = 10 + (dx_right * 7) / 9;
                let on_flap = ((y as isize - expected_y_left).abs() <= 0 && x <= 16)
                    || ((y as isize - expected_y_right).abs() <= 0 && x >= 16);
                if is_border || on_flap {
                    r = 255;
                    g = 255;
                    b = 255;
                }
            }
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }
    Icon::from_rgba(rgba, w as u32, h as u32).ok()
}

fn webview_data_dir() -> PathBuf {
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        if !local_app.trim().is_empty() {
            return PathBuf::from(local_app)
                .join("OutlookPstViewer")
                .join("WebView2");
        }
    }
    std::env::temp_dir().join("OutlookPstViewerWebView2")
}

pub fn run_gui(url: String, state: AppState) {
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let icon = make_outlook_icon();
    let mut wb = WindowBuilder::new()
        .with_title("Outlook - PST Viewer")
        .with_inner_size(tao::dpi::LogicalSize::new(1380.0, 860.0))
        .with_min_inner_size(tao::dpi::LogicalSize::new(900.0, 600.0));
    if let Some(ic) = icon.clone() {
        wb = wb.with_window_icon(Some(ic));
    }
    let main_window = wb.build(&event_loop).expect("Failed to create window");
    let main_id = main_window.id();

    let data_dir = webview_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let mut web_context = WebContext::new(Some(data_dir));

    let proxy_nw = proxy.clone();
    let proxy_dd = proxy.clone();
    let state_dd = state.clone();
    let main_webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
        .with_clipboard(true)
        .with_new_window_req_handler(move |target_url, _features| {
            if target_url.starts_with("http://127.0.0.1")
                || target_url.starts_with("http://localhost")
            {
                let _ = proxy_nw.send_event(UserEvent::OpenUrlInNewWindow(target_url));
            } else if target_url.starts_with("http://")
                || target_url.starts_with("https://")
                || target_url.starts_with("mailto:")
            {
                let _ = Command::new("cmd")
                    .args(["/C", "start", "", &target_url])
                    .spawn();
            }
            NewWindowResponse::Deny
        })
        .with_drag_drop_handler(move |ev| {
            if let wry::DragDropEvent::Drop { paths, .. } = ev {
                let valid_psts: Vec<PathBuf> = paths
                    .into_iter()
                    .filter(|p| {
                        let ext = p
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.to_ascii_lowercase())
                            .unwrap_or_default();
                        ext == "pst" || ext == "ost"
                    })
                    .collect();
                if !valid_psts.is_empty() {
                    let (opened, errors) = state_dd.add_and_enable_psts(&valid_psts);
                    if !opened.is_empty() {
                        let _ = proxy_dd.send_event(UserEvent::ReloadUi);
                    }
                    if !errors.is_empty() {
                        let _ = proxy_dd.send_event(UserEvent::ShowError(errors.join("\n\n")));
                    }
                }
            }
            false
        })
        .build(&main_window);

    let main_webview = match main_webview {
        Ok(wv) => wv,
        Err(err) => {
            // Graceful fallback if WebView2 runtime is missing on an older Windows PC
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("WebView2 Runtime Unavailable")
                .set_description(format!(
                    "Microsoft Edge WebView2 could not initialize ({err}).\nOpening Outlook PST Viewer in your default web browser instead."
                ))
                .show();
            let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
            return;
        }
    };

    let mut child_windows: Vec<(tao::window::Window, wry::WebView)> = Vec::new();
    let mut main_webview_opt = Some(main_webview);

    event_loop.run(move |event, elwt, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::UserEvent(UserEvent::ReloadUi) => {
                if let Some(wv) = main_webview_opt.as_ref() {
                    let _ = wv.evaluate_script(
                        "if (window.App) { document.getElementById('pst-selector-modal').style.display='none'; if (window.MailView) MailView.resetState(); App.checkStatusAndLoad(); App.showToast('PST opened successfully!'); }",
                    );
                }
            }
            Event::UserEvent(UserEvent::ShowError(err)) => {
                let _ = rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title("Failed to open PST")
                    .set_description(err)
                    .show();
            }
            Event::UserEvent(UserEvent::OpenUrlInNewWindow(target_url)) => {
                let mut child_wb = WindowBuilder::new()
                    .with_title("Attachment Preview - Outlook PST Viewer")
                    .with_inner_size(tao::dpi::LogicalSize::new(1120.0, 780.0));
                if let Some(ic) = icon.clone() {
                    child_wb = child_wb.with_window_icon(Some(ic));
                }
                if let Ok(win) = child_wb.build(elwt) {
                    if let Ok(wv) = WebViewBuilder::new_with_web_context(&mut web_context)
                        .with_url(&target_url)
                        .with_clipboard(true)
                        .build(&win)
                    {
                        child_windows.push((win, wv));
                    }
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == main_id {
                    child_windows.clear();
                    main_webview_opt.take();
                    *control_flow = ControlFlow::Exit;
                } else {
                    child_windows.retain(|(w, _)| w.id() != window_id);
                }
            }
            _ => {}
        }
    });
}
