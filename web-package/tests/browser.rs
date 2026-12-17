//! Compile the production transport modules and run them in isolated Node
//! Web Streams. This test never loads the configurator or requests hardware.
use std::{path::Path, process::Command};

#[test]
fn offline_browser_transports() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("target/browser");
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--offline",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
            "tests/browser/Cargo.toml",
            "--features",
            "loader-test",
            "--target-dir",
        ])
        .arg(&dir)
        .status()
        .unwrap();
    assert!(status.success(), "Failed to compile WASM test fixture");
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(dir.join("wasm32-unknown-unknown/debug/browser_test.wasm"))
        .nodejs(true)
        .unwrap()
        .typescript(false)
        .generate(&dir)
        .unwrap();
    let status = Command::new("node")
        .current_dir(root)
        .args(["--unhandled-rejections=strict", "tests/browser/fakes.cjs"])
        .arg(dir.join("browser_test.js"))
        .status()
        .expect("Install Node.js 20+ to run the browser transport tests");
    assert!(status.success(), "Browser transport checks failed");
}
