//! Isolated WebView2 acceptance driver, compiled only by quietshift-local.
//! No scripted releases, mock views, fake IPC results or transition triggers.
//! Each command operates on the real isolated WinDeck window.
use super::*;
use std::{fs, time::Duration};

pub fn report(w: &WebviewWindow, mut value: Value) -> Result<()> {
    let app = w.app_handle();
    let pos = w.outer_position().map_err(err)?;
    let size = w.inner_size().map_err(err)?;
    let state = app.state::<AppState>();
    value["native"] = json!({
        "pid": std::process::id(), "version":env!("CARGO_PKG_VERSION"),
        "worker":sets::worker_version(), "grouped":sets::running(),
        "origin":entry().map_err(err)?, "foreground":platform::foreground()==std::process::id(),
        "rect":[pos.x,pos.y,size.width,size.height],"tray":state.tray.lock().is_some(),
        "weather":app.get_webview_window("weather").is_some(),
        "ball":state.float_ball.status().running,
        "busy":WORK.load(Ordering::Acquire) != 0,"policy":policy(&state),
    });
    image::commit(
        &local_root().join("report.json"),
        &serde_json::to_vec(&value).map_err(err)?,
    )
}

pub fn listen(app: &AppHandle) {
    if std::env::var("WINDECK_ACCEPTANCE").as_deref() != Ok("1") {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let dir = local_root();
        let input = dir.join("step");
        while !host::stopping() {
            std::thread::sleep(Duration::from_millis(40));
            if sealed() || !input.exists() {
                continue;
            }
            let Ok(step) = fs::read_to_string(&input) else {
                continue;
            };
            if fs::remove_file(&input).is_err() {
                continue;
            }
            match step.trim() {
                "quit" => {
                    crate::tray::request_full_exit(&app);
                    return;
                }
                "open" => {
                    let _ = crate::tray::ensure_main_window(&app);
                    continue;
                }
                _ => {}
            }
            let Some(w) = app.get_webview_window("main") else {
                continue;
            };
            match step.trim() {
                "close" => {
                    let _ = w.close();
                }
                "resize" => {
                    let _ = w.unminimize();
                    let _ = w.set_size(tauri::PhysicalSize::new(1590, 994));
                    let _ = w.set_position(tauri::PhysicalPosition::new(105, 79));
                }
                "activate" => {
                    let _ = w.set_focus();
                }
                "inspect" | "type" | "edit" | "enable" | "disable" | "find" | "enter"
                | "dialog" | "cancel" | "weather" | "compose" | "done" | "typing" | "scan"
                | "draft" | "discard" | "off" | "minute" | "five" | "fifteen" | "thirty"
                | "sixHours" | "retry" => {
                    let call = format!(
                        "({})({},{})",
                        include_str!("quietshift-webview.js"),
                        json!(step.trim()),
                        json!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target"))
                    );
                    let _ = w.eval(&call);
                }
                _ => {}
            }
        }
    });
}
