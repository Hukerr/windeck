#![cfg_attr(
    any(not(debug_assertions), feature = "quietshift-local"),
    windows_subsystem = "windows"
)]

fn main() {
    // Also attest the worker-only and portable builds, even with LTO.
    std::hint::black_box(env!("WINDECK_QS_RECEIPT"));
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--windeck-worker-check"))
    {
        let command = br#"{"kind":"streaming","job":{"op":"repair","source":null,"version":null}}"#;
        if matches!(
            serde_json::from_slice::<windeck_lib::core::types::ElevatedCommand>(command),
            Ok(windeck_lib::core::types::ElevatedCommand::Streaming { .. })
        ) {
            println!("windeck/admin/1 {} streaming", env!("CARGO_PKG_VERSION"));
            return;
        }
        std::process::exit(41);
    }
    // Intercept `--elevated-worker` BEFORE booting Tauri/WebView2 so the elevated
    // helper stays tiny (~2-4 MB), headless, and completely free of UI attack surface.
    if let Some(exit_code) = windeck_lib::elevation::worker::maybe_run_from_args() {
        std::process::exit(exit_code);
    }

    #[cfg(feature = "worker-only")]
    std::process::exit(42);
    #[cfg(not(feature = "worker-only"))]
    run_desktop();
}

#[cfg(not(feature = "worker-only"))]
fn run_desktop() {
    // Intercept `--scheduled-action` triggered by Windows Task Scheduler (`\PCControl\*`)
    // so process-guard checks and power actions execute silently with zero console flicker.
    if let Some(exit_code) = windeck_lib::core::schedule::maybe_run_scheduled_action_from_args() {
        std::process::exit(exit_code);
    }

    windeck_lib::run();
}
