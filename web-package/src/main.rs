use std::{fs, path::Path, process::Command};
mod disk;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = root.join("target");
    let dir = target.join("web");
    fs::create_dir_all(&dir)?;
    disk::prepare(&dir)?;
    let status = Command::new(env!("CARGO"))
        .current_dir(root)
        // Optimize the renderer and its dependencies as well as the app.
        // Keep this setting local to the web build. Firmware optimizes for size.
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "2")
        .args([
            "rustc",
            "--locked",
            "--release",
            "-p",
            "configurator",
            "--target",
            "wasm32-unknown-unknown",
            "--target-dir",
        ])
        .arg(&target)
        // Keep the larger UI stack local to the WASM binary. The firmware
        // linker and cached dependency builds are unaffected.
        .args(["--", "-C", "link-arg=-zstack-size=8388608"])
        .status()?;
    if !status.success() {
        return Err("web build failed".into());
    }
    wasm_bindgen_cli_support::Bindgen::new()
        .input_path(target.join("wasm32-unknown-unknown/release/dittoKEYS.wasm"))
        // Keep the existing web entry point and preview server URLs stable.
        .out_name("configurator")
        .web(true)?
        .typescript(false)
        .generate(&dir)?;
    fs::write(dir.join("index.html"), include_str!("../index.html"))?;
    fs::write(
        dir.join("dittoKEYS.png"),
        include_bytes!("../../configurator/icons/dittoKEYS.png"),
    )?;
    for (name, license) in [
        (
            "Inter",
            include_str!("../../configurator/fonts/Inter-LICENSE"),
        ),
        (
            "JetBrainsMono",
            include_str!("../../configurator/fonts/JetBrainsMono-LICENSE"),
        ),
        (
            "RobotoFlex",
            include_str!("../../configurator/fonts/RobotoFlex-LICENSE"),
        ),
        (
            "SourceCodePro",
            include_str!("../../configurator/fonts/SourceCodePro-LICENSE"),
        ),
    ] {
        fs::write(dir.join(format!("{name}-LICENSE.txt")), license)?;
    }
    println!("Built {}", dir.display());
    Ok(())
}
