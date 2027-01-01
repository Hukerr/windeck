fn main() {
    use std::{env, fs, process::Command};
    // A project build prepares a fresh selection. Cargo-only tests and the
    // signing workstation also verify those inputs before using any of them.
    for source in [
        "../scripts/quietshift-build.cjs",
        "../scripts/quietshift-bridge.lock.json",
        "../scripts/quietshift-session.cjs",
        "../vendor/quietshift-auto",
        "../quietshift.auto.json",
        "../quietshift.tools.json",
        "../quietshift.components.json",
        "target/qs-prepared",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rerun-if-env-changed=WINDECK_QS_BUILD");
    let output = Command::new("node")
        .args(["scripts/quietshift-build.cjs", "compile"])
        .arg(env::var_os("OUT_DIR").expect("Cargo output directory"))
        .current_dir("..")
        .env_remove("QUIETSHIFT_SIGNING_KEY")
        .output()
        .expect("QuietShift requires Node.js 24.5+");
    assert!(
        output.status.success(),
        "QuietShift build verification failed. Run node scripts/quietshift-build.cjs prepare\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    print!("{}", String::from_utf8(output.stdout).unwrap());
    fs::create_dir_all("target/qs-bridge").expect("QuietShift resource directory");
    tauri_build::build()
}
