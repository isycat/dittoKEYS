use std::{fs, path::Path, process::Command};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = root.join("target");
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "rustc",
            "--locked",
            "-p",
            "configurator",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        .args(if cfg!(feature = "loader-test") {
            &["--features", "loader-test"][..]
        } else {
            &[]
        })
        // Keep the larger UI stack local to the WASM binary. The firmware
        // linker and cached dependency builds are unaffected.
        .args(["--", "-C", "link-arg=-zstack-size=8388608", "-C", "opt-level=1"])
        .status()?;
    if !status.success() {
        return Err("web build failed".into());
    }
    let dir = target.join(if cfg!(feature = "loader-test") {
        "loader-test/web"
    } else {
        "web"
    });
    fs::create_dir_all(&dir)?;
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(target.join("wasm32-unknown-unknown/debug/dittoKEYS.wasm"))
        // Keep the existing web entry point and preview server URLs stable.
        .out_name("configurator")
        .web(true)?
        .typescript(false)
        .generate(&dir)?;
    fs::write(dir.join("index.html"), include_str!("../index.html"))?;
    println!("Built {}", dir.display());
    Ok(())
}
