fn main() {
    stm32f303::generate_inputs(include_str!("board.yaml"));
    keyboard_config::generate(
        include_str!("board.yaml"),
        include_str!("hardware_layout.yaml"),
        include_str!("keymap.yaml"),
    );
}
