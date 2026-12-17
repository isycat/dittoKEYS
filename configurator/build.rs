use std::{
    env, fs,
    path::{Path, PathBuf},
};

// A bundled image and the host's protocol implementation must be from the
// same sources. Compare both trees so added and deleted inputs count too.
fn inputs(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, root: &Path, files: &mut Vec<PathBuf>) {
        for item in fs::read_dir(dir).unwrap() {
            let entry = item.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() && entry.file_name() != "target" {
                visit(&path, root, files);
            } else if kind.is_file()
                && matches!(
                    path.extension().and_then(|v| v.to_str()),
                    Some("rs" | "toml" | "yaml" | "x")
                )
            {
                files.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    let mut files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("Cargo.lock")];
    for name in [
        "keyboard-core",
        "keyboard-config",
        "is31fl3733",
        "usb2422",
        "samd51j18a",
        "drop-ctrl-v1",
        "isycat",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(name).display());
        visit(&root.join(name), root, &mut files);
    }
    files.sort();
    files
}

fn check_sources(staged: &Path) {
    let current = Path::new("..");
    let files = inputs(current);
    assert_eq!(
        files,
        inputs(staged),
        "Firmware files changed. Run build-check again."
    );
    for file in files {
        for dir in [current, staged] {
            println!("cargo:rerun-if-changed={}", dir.join(&file).display());
        }
        assert!(
            fs::read(current.join(&file)).unwrap() == fs::read(staged.join(&file)).unwrap(),
            "Stale firmware input {}. Run build-check again.",
            file.display()
        );
    }
}
mod windows_icon;

fn build_ctrl_helper() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=ctrl-helper/main.rs");
    println!("cargo:rerun-if-changed=ctrl-helper/layout.x");
    for (name, read_only) in [("ctrl-read.bin", true), ("ctrl-write.bin", false)] {
        let out = dir.join(name);
        let mut cmd = std::process::Command::new(env::var_os("RUSTC").unwrap());
        if read_only {
            cmd.args(["--cfg", "read_only"]);
        }
        let status = cmd
            .args([
                "--edition",
                "2024",
                "--target",
                "thumbv7em-none-eabihf",
                "-C",
                "panic=abort",
                "-C",
                "opt-level=s",
                "-C",
                "link-arg=-Tctrl-helper/layout.x",
                "-C",
                "link-arg=--oformat=binary",
                "ctrl-helper/main.rs",
                "-o",
            ])
            .arg(&out)
            .status()
            .unwrap();
        assert!(status.success(), "Drop CTRL RAM helper build failed");
        let bytes = fs::read(out).unwrap();
        let entry = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        assert_eq!(bytes[..4], 0x2001c610u32.to_le_bytes());
        assert!(
            bytes.len() <= 4096
                && entry & 1 == 1
                && (0x20018064..0x20018000 + bytes.len() as u32).contains(&entry)
        );
    }
}

fn main() {
    if env::var_os("CARGO_FEATURE_LOADER_TEST").is_some()
        && (env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
            || env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32"))
    {
        build_ctrl_helper();
    }
    println!("cargo:rerun-if-changed=src/keyboard_icon.rs");
    println!("cargo:rerun-if-changed=windows_icon.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_icon::embed();
    }
    println!("cargo:rerun-if-env-changed=DITTOKEYS_BUNDLE");
    println!("cargo:rustc-check-cfg=cfg(bundled)");
    let Some(run) = env::var_os("DITTOKEYS_BUNDLE") else {
        return;
    };
    let dir = PathBuf::from(run)
        .canonicalize()
        .expect("DITTOKEYS_BUNDLE must point to a completed build-check directory");
    check_sources(&dir.join("source"));
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let via_definition = dir.join("via/via.json");
    println!("cargo:rerun-if-changed={}", via_definition.display());
    for name in [
        "native/isycat.bin",
        "via/isycat.bin",
        "both/isycat.bin",
        "both/via.json",
    ] {
        let path = dir.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let data = fs::read(&path).unwrap_or_else(|e| panic!("{} {e}", path.display()));
        if name.ends_with(".bin") {
            let restored = path.parent().unwrap().join("restore/isycat.bin");
            println!("cargo:rerun-if-changed={}", restored.display());
            assert!(
                fs::read(restored).expect("missing restore check") == data,
                "firmware differs from restored build"
            );
            let elf = path.with_extension("elf");
            println!("cargo:rerun-if-changed={}", elf.display());
            let image = firmware_image::drop_ctrl_v1::from_elf(
                &fs::read(elf).expect("missing linked firmware"),
            )
            .expect("invalid linked firmware");
            assert!(image.bytes == data, "binary does not match linked firmware");
        } else {
            assert!(
                !data.is_empty()
                    && fs::read(&via_definition).expect("missing VIA-only definition") == data,
                "VIA-only and combined builds need the same generated definition"
            );
        }
        fs::write(out.join(name.replace('/', "-")), data).unwrap();
    }
    println!("cargo:rustc-cfg=bundled");
}
