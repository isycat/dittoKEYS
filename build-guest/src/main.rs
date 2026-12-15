//! Install only inside the Linux image. Never compile user input in the host app.
#![forbid(unsafe_code)]
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::{
        fs,
        io::Read,
        process::{Command, Stdio},
    };
    fn compile(payload: &[u8]) -> Result<Vec<u8>, String> {
        let (source, via) = build_guest::parse(payload)?;
        let root = std::path::Path::new("/work/dittoKEYS");
        fs::write(root.join("isycat/src/game_mode.rs"), source).map_err(|e| e.to_string())?;
        let mut cargo = Command::new("/opt/rust/bin/cargo")
            .current_dir(root)
            .env_clear()
            .env("HOME", "/work")
            .env("PATH", "/opt/rust/bin:/usr/bin:/bin")
            .env("CARGO_HOME", "/work/cargo")
            .args([
                "build",
                "--offline",
                "--locked",
                "--release",
                "--target",
                "thumbv7em-none-eabihf",
                "-p",
                "isycat",
                "--bin",
                "isycat",
                "--no-default-features",
                "--features",
                if via { "native,via" } else { "native" },
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut log = Vec::new();
        let mut stderr = cargo.stderr.take().unwrap();
        stderr
            .by_ref()
            .take(build_guest::LIMIT as u64)
            .read_to_end(&mut log)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut stderr, &mut std::io::sink()).map_err(|e| e.to_string())?;
        if !cargo.wait().map_err(|e| e.to_string())?.success() {
            return Err(String::from_utf8_lossy(&log).into_owned());
        }
        let elf = fs::read(root.join("target/thumbv7em-none-eabihf/release/isycat"))
            .map_err(|e| e.to_string())?;
        firmware_image::drop_ctrl_v1::from_elf(&elf)
            .map(|i| i.bytes)
            .map_err(|e| e.to_string())
    }
    let handle = |input: &[u8]| build_guest::response(compile(input));
    if std::env::args().nth(1).as_deref() == Some("--browser") {
        let request = fs::read("/input/request")?;
        fs::write("/output/response", handle(&request))
    } else {
        let port = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/virtio-ports/ditto.build")?;
        build_vm::guest::serve(port, handle)
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This worker runs inside the Linux build image.");
    std::process::exit(1);
}
