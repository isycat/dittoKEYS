fn main() {
    if std::env::var_os("CARGO_FEATURE_FIRMWARE").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none")
    {
        assert_eq!(
            std::env::var("TARGET").unwrap(),
            "thumbv7em-none-eabihf",
            "GMMK Pro rev1 requires STM32F303xC"
        );
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        std::fs::write(out.join("memory.x"), include_bytes!("memory.x")).unwrap();
        println!("cargo:rustc-link-search={}", out.display());
        println!("cargo:rustc-link-arg-examples=-Tlink.x");
    }
    #[cfg(feature = "iso")]
    let (board, layout, map) = (
        include_str!("iso/board.yaml"),
        gmmk_pro::ISO_LAYOUT,
        gmmk_pro::ISO_KEYMAP,
    );
    #[cfg(not(feature = "iso"))]
    let (board, layout, map) = (
        include_str!("board.yaml"),
        gmmk_pro::ANSI_LAYOUT,
        gmmk_pro::ANSI_KEYMAP,
    );
    stm32f303::generate_inputs(board);
    keyboard_config::generate(board, layout, map);
}
