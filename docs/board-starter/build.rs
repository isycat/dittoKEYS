fn main() {
    let board = include_str!("board.yaml");
    stm32f303::generate_inputs(board);
    keyboard_config::generate(
        board,
        include_str!("hardware_layout.yaml"),
        include_str!("keymap.yaml"),
    );
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("none") {
        let out = std::env::var("OUT_DIR").unwrap();
        std::fs::write(format!("{out}/memory.x"), include_str!("memory.x")).unwrap();
        println!("cargo:rustc-link-search={out}");
        println!("cargo:rustc-link-arg-bins=-Tlink.x");
    }
}
