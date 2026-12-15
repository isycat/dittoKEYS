//! Install only inside the Linux image. Never compile user input in the host app.
#![forbid(unsafe_code)]
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::{
        fs,
        io::Read,
        process::{Command, Stdio},
    };
    fn compile(via: bool) -> Result<Vec<u8>, String> {
        let root = std::path::Path::new("/work/dittoKEYS");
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
    if std::env::args().nth(1).as_deref() == Some("--warm") {
        // Release builder only. Use the same command, environment and paths
        // as a live build, without any editor input or source replacement.
        use std::os::unix::fs::MetadataExt;
        if fs::metadata("/work")?.uid() != 1000 || fs::metadata("/work")?.gid() != 1000 {
            return Err(std::io::Error::other("expected /work owned by 1000:1000"));
        }
        let host = match std::env::consts::ARCH {
            "x86" => "i686-unknown-linux-gnu",
            "x86_64" => "x86_64-unknown-linux-gnu",
            "aarch64" => "aarch64-unknown-linux-gnu",
            _ => return Err(std::io::Error::other("unsupported guest architecture")),
        };
        if std::path::Path::new("/work/.ditto-prepared").try_exists()? {
            return Err(std::io::Error::other("expected a fresh guest workspace"));
        }
        for via in [false, true] {
            let image = compile(via).map_err(std::io::Error::other)?;
            println!(
                "Verified {host}, VIA {via}, {} application bytes",
                image.len()
            );
        }
        return fs::write("/work/.ditto-prepared", host);
    }
    let handle = |input: &[u8]| {
        build_guest::response(build_guest::parse(input).and_then(|(source, via)| {
            fs::write("/work/dittoKEYS/isycat/src/game_mode.rs", source)
                .map_err(|e| e.to_string())?;
            compile(via)
        }))
    };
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
