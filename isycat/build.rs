fn main() {
    keyboard_config::generate(
        drop_ctrl_v1::BOARD,
        drop_ctrl_v1::LAYOUT,
        include_str!("keymap.yaml"),
    );
}
