//! Personal Drop CTRL v1 firmware.
//!
//! The board (hardware, layout, LEDs, USB ports, power) comes from the
//! drop-ctrl-v1 crate. This crate adds:
//!   keymap.yaml    my keymap, including the AltGr layer (å ä ö — – ¿ ¡)
//!   features.yaml  typing text, remaps, Pause tap dance, Tap/Hold keys,
//!                  Scroll Lock mic LED, underglow, paint, game mode settings
//!   game_mode.rs   the one bit that needs code
#![no_std]
#![no_main]

use panic_reset as _;

mod game_mode;

// Builds the firmware: drop_ctrl_v1::DEFINITION + my YAML on top, my
// Behaviour next to the board's own hardware code, `#[entry] fn main()`.
// Also generates `settings::*` and `CustomKey` for my features.yaml.
keyboard_core::firmware! {
    board:    drop_ctrl_v1,
    keymap:   "keymap.yaml",
    features: "features.yaml",
    custom:   game_mode::GameMode,
}
