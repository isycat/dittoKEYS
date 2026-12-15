fn main() {
    keyboard_config::settings(drop_ctrl_v1::BOARD, include_str!("features.yaml"));
    keyboard_config::generate(
        drop_ctrl_v1::BOARD,
        drop_ctrl_v1::LAYOUT,
        include_str!("keymap.yaml"),
    );
}
