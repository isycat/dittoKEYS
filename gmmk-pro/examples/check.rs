//! Build and replay the default keyboard examples locally, without hardware.
use std::{env, path::Path, process::Command};

fn cargo(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO"));
    cmd.current_dir(root)
        .env("RUSTFLAGS", "-D warnings")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("CARGO_TARGET_DIR", root.join("target/gmmk-check"));
    cmd
}

fn run(cmd: &mut Command) {
    let result = cmd.status().expect("failed to start Cargo");
    assert!(result.success(), "{cmd:?} returned {result}");
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let common = ["--offline", "--locked", "--quiet", "--manifest-path"];
    for (revision, triple) in [(1, "thumbv7em-none-eabihf"), (2, "thumbv7m-none-eabi")] {
        let manifest = format!("gmmk-pro-rev{revision}/Cargo.toml");
        let elf = format!("target/gmmk-check/{triple}/release/examples/keyboard");
        for iso in [false, true] {
            for via in [false, true] {
                let mut features = String::from("firmware");
                let mut flags = Vec::new();
                if revision == 2 {
                    flags.push("--rev2")
                }
                if iso {
                    features.push_str(",iso");
                    flags.push("--iso")
                }
                if via {
                    features.push_str(",via");
                    flags.push("--via")
                }
                let mut build = cargo(root);
                if revision == 2
                    && let Some(path) = env::var_os("GMMK_REV2_SYSROOT")
                {
                    let sysroot = std::fs::canonicalize(path).expect("invalid GMMK_REV2_SYSROOT");
                    build.env(
                        "CARGO_ENCODED_RUSTFLAGS",
                        format!("-D\u{1f}warnings\u{1f}--sysroot={}", sysroot.display()),
                    );
                }
                run(build
                    .args([
                        "build",
                        "--release",
                        "--example",
                        "keyboard",
                        "--target",
                        triple,
                        "--features",
                        &features,
                    ])
                    .args(common)
                    .arg(&manifest));
                run(cargo(root)
                    .args(["run", "--release", "--example", "gmmk_pro"])
                    .args(common)
                    .args(["emulator/Cargo.toml", "--", &elf])
                    .args(flags));
            }
        }
    }
}
