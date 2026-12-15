use std::{env, fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-env-changed=DITTOKEYS_BUNDLE");
    println!("cargo:rustc-check-cfg=cfg(bundled)");
    let Some(run) = env::var_os("DITTOKEYS_BUNDLE") else {
        return;
    };
    let dir = PathBuf::from(run)
        .canonicalize()
        .expect("DITTOKEYS_BUNDLE must point to a completed build-check directory");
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
            firmware_image::drop_ctrl_v1::check_binary(&data).expect("invalid firmware image");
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
