fn main() {
    keyboard_config::hardware(include_str!("board.yaml"));
    keyboard_config::generate(
        include_str!("board.yaml"),
        include_str!("hardware_layout.yaml"),
        include_str!("keymap.yaml"),
    );
}
