#![cfg_attr(
    any(not(debug_assertions), feature = "quietshift-local"),
    windows_subsystem = "windows"
)]

fn main() {
    // Intercept `--elevated-worker` BEFORE booting Tauri/WebView2 so the elevated
    // helper stays tiny (~2-4 MB), headless, and completely free of UI attack surface.
    if let Some(exit_code) = windeck_lib::elevation::worker::maybe_run_from_args() {
        std::process::exit(exit_code);
    }

    // Intercept `--scheduled-action` triggered by Windows Task Scheduler (`\PCControl\*`)
    // so process-guard checks and power actions execute silently with zero console flicker.
    if let Some(exit_code) = windeck_lib::core::schedule::maybe_run_scheduled_action_from_args() {
        std::process::exit(exit_code);
    }

    windeck_lib::run();
}
