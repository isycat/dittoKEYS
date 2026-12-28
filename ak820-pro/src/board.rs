//! Declarative AK820 Pro inputs and shared keymap. The panel revision changes
//! display initialization only. No code here configures peripheral registers.
pub const BOARD: &str = include_str!("../board.yaml");
pub const LAYOUT: &str = include_str!("../hardware_layout.yaml");
pub const KEYMAP: &str = include_str!("../keymap.yaml");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pin {
    pub port: u8,
    pub bit: u8,
}
impl Pin {
    pub(crate) const fn bank(self) -> sn32f290::Port {
        use sn32f290::Port;
        match self.port {
            b'A' => Port::A,
            b'B' => Port::B,
            b'C' => Port::C,
            b'D' => Port::D,
            _ => panic!("GPIO ports checked at build time"),
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lcd {
    pub madctl: u8,
    pub inversion: bool,
}
include!(concat!(env!("OUT_DIR"), "/wiring.rs"));
#[allow(clippy::large_const_arrays)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/map.rs"));
}
pub use generated::{COLS, KEYS, Map, NAME, PID, RELEASE, ROWS, VID};
pub const ENCODER: [[u16; 2]; generated::ENCODER.len()] =
    crate::legacy::editor_turns(generated::ENCODER);
/// Keep a single copy of the complete map in read-only memory.
pub static DEFAULT: Map = crate::legacy::editor_defaults(generated::DEFAULT);

#[cfg(feature = "via")]
/// Generated geometry for the editor. The original QMK firmware's custom
/// keycodes and menus require its own VIA definition.
pub const VIA_LAYOUT: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));
