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
                // Standalone personal board crates have their own firmware builds.
                if dir == root.join("isycat") && path.join("Cargo.toml").is_file() {
                    continue;
                }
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

fn artwork(path: &str) -> image::RgbaImage {
    println!("cargo:rerun-if-changed={path}");
    let mut source = image::open(path).expect("read app icon").into_rgba8();
    assert_eq!(source.width(), source.height(), "{path} must be square");
    // Filter coverage and colour together so the edges don't pick up black.
    for pixel in source.pixels_mut() {
        let alpha = pixel[3] as u16;
        for channel in &mut pixel.0[..3] {
            *channel = ((*channel as u16 * alpha + 127) / 255) as u8;
        }
    }
    source
}

fn rgba(source: &image::RgbaImage, size: u32) -> Vec<u8> {
    let mut icon = image::imageops::resize(source, size, size, image::imageops::Lanczos3);
    // Compost and the Windows bitmap resource both take straight alpha.
    for pixel in icon.pixels_mut() {
        let alpha = pixel[3] as u16;
        if alpha != 0 {
            for channel in &mut pixel.0[..3] {
                *channel = ((*channel as u16 * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    icon.into_raw()
}

#[path = "ctrl-helper/build.rs"]
mod helper;

fn main() {
    if env::var_os("CARGO_FEATURE_LOADER_TEST").is_some()
        && (env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
            || env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32"))
    {
        helper::build("ctrl-helper");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mark = artwork("icons/dittoKEYS-transparent.png");
    fs::write(out.join("mark.rgba"), rgba(&mark, 64)).unwrap();
    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("wasm32") {
        let source = artwork("icons/dittoKEYS.png");
        let app = image::imageops::resize(&source, 256, 256, image::imageops::Lanczos3);
        fs::write(out.join("window.rgba"), rgba(&app, 64)).unwrap();
        if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            println!("cargo:rerun-if-changed=windows_icon.rs");
            windows_icon::embed(&app);
        }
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
