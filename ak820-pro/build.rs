#[path = "src/pins.rs"]
mod pins;

fn main() {
    let board = include_str!("board.yaml");
    let layout = include_str!("hardware_layout.yaml");
    let wiring = pins::generate(board, layout).expect("AK820 Pro board wiring");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("wiring.rs"), wiring).unwrap();
    keyboard_config::generate(board, layout, include_str!("keymap.yaml"));
}
