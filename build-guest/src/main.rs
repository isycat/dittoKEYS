//! Install only inside the Linux image. Never compile user input in the host app.
#![forbid(unsafe_code)]
#[cfg(target_os = "linux")]
mod compiler;
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use std::{fs, path::Path, process::Command};
    let root = Path::new("/work/dittoKEYS");
    let cargo = || {
        let mut cmd = Command::new("/opt/rust/bin/cargo");
        cmd.env_clear()
            .env("HOME", "/work")
            .env("PATH", "/opt/rust/bin:/usr/bin:/bin")
            .env("CARGO_HOME", "/work/cargo");
        cmd
    };
    if std::env::args().nth(1).as_deref() == Some("--warm") {
        // Release builder only. Use the same command, environment and paths
        // as a live build, with only the fixed release edit and no editor input.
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
        compiler::qualify(root, cargo)?;
        return fs::write("/work/.ditto-prepared", build_guest::prepared_marker(host));
    }
    let compile = |source: &str, via: bool| {
        fs::write("/work/dittoKEYS/isycat/src/game_mode.rs", source).map_err(|e| e.to_string())?;
        compiler::compile(root, &mut cargo(), via)
    };
    if std::env::args().nth(1).as_deref() == Some("--browser") {
        use std::io::Read;
        // Read one byte past the maximum so a truncated oversized request
        // cannot be mistaken for valid source.
        let mut request = Vec::new();
        fs::File::open("/input/request")?
            .take(build_guest::BROWSER_REQUEST_LIMIT as u64 + 1)
            .read_to_end(&mut request)?;
        let reply =
            build_guest::browser_handle(&request, compile).map_err(std::io::Error::other)?;
        fs::write("/output/response", reply)
    } else {
        let port = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/virtio-ports/ditto.build")?;
        build_vm::guest::serve(port, |input| {
            build_guest::response(
                build_guest::parse(input).and_then(|(src, via)| compile(src, via)),
            )
        })
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This worker runs inside the Linux build image.");
    std::process::exit(1);
}
