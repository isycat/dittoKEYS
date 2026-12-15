use std::{fs, path::Path, process::Command};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = root.join("target");
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "-p",
            "configurator",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        .status()?;
    if !status.success() {
        return Err("web build failed".into());
    }
    let dir = target.join("web");
    fs::create_dir_all(&dir)?;
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(target.join("wasm32-unknown-unknown/debug/configurator.wasm"))
        .web(true)?
        .typescript(false)
        .generate(&dir)?;
    fs::write(dir.join("index.html"), include_str!("../index.html"))?;
    println!("Built {}", dir.display());
    Ok(())
}
