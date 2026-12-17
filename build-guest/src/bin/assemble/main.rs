//! Release engineering only. No project paths or commands from the editor.
#![forbid(unsafe_code)]
#[path = "../../compiler.rs"]
mod compiler;
mod image;
#[cfg(target_os = "linux")]
mod provision;
mod stage;
mod toolchain;
use std::{env, path::Path, process::ExitCode};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, destination] if cmd == "qualify" => {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
            let out = Path::new(destination);
            std::fs::create_dir(out)?;
            // Windows verbatim paths reject the forward slashes appended
            // to OUT_DIR by conventional Cargo build scripts.
            let out = std::path::absolute(out)?;
            let src = out.join("workspace");
            stage::prepare(root, &src)?;
            let home = out.join("cargo");
            std::fs::create_dir(&home)?;
            compiler::qualify(&src, || {
                let mut cmd = std::process::Command::new(env!("CARGO"));
                cmd.env("CARGO_HOME", &home)
                    .env("CARGO_TARGET_DIR", src.join("target"));
                cmd
            })?;
            Ok(())
        }
        [cmd, kind, sysroot, destination] if cmd == "toolchain" => {
            toolchain::prepare(kind, Path::new(sysroot), Path::new(destination))
        }
        [cmd, destination] if cmd == "stage" => {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
            stage::prepare(root, Path::new(destination))
        }
        #[cfg(target_os = "linux")]
        [cmd, kind, kit, root] if cmd == "provision" => {
            provision::prepare(kind, Path::new(kit), Path::new(root))
        }
        [cmd, kind, root, output] if cmd == "pack" => {
            image::pack(kind, Path::new(root), Path::new(output))
        }
        _ => Err(concat!(
            "usage: assemble stage NEW_DIRECTORY | qualify NEW_DIRECTORY | ",
            "toolchain KIND SYSROOT NEW_RUST | provision KIND KIT NEW_ROOT | ",
            "pack KIND PREPARED_ROOT NEW_IMAGE"
        )
        .into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("assemble: {e}");
            ExitCode::FAILURE
        }
    }
}
