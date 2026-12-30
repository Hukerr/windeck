fn main() {
    // Tauri walks the configured directory even for cargo test and dev.
    // The bundle hook populates it and verifies the complete payload.
    std::fs::create_dir_all("target/qs-bridge").expect("QuietShift resource directory");
    tauri_build::build()
}
