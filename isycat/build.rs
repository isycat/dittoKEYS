fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{out}/memory.x"), include_str!("memory.x")).unwrap();
        println!("cargo:rustc-link-search={out}");
        println!("cargo:rustc-link-arg-bin=isycat=-Tlink.x");
        println!("cargo:rustc-link-arg-bin=isycat=-zmax-page-size=512");
    }
    keyboard_config::settings(drop_ctrl_v1::BOARD, include_str!("features.yaml"));
    keyboard_config::generate(
        drop_ctrl_v1::BOARD,
        drop_ctrl_v1::LAYOUT,
        include_str!("keymap.yaml"),
    );
}
