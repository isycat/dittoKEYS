#![no_std]
pub const BOARD: &str = include_str!("../board.yaml");
pub const LAYOUT: &str = include_str!("../hardware_layout.yaml");
include!(concat!(env!("OUT_DIR"), "/map.rs"));
pub const FEATURES: &str = include_str!("../features.yaml");
pub mod power;
pub mod wake;

/// The 32 edge LEDs are evenly indexed around the 256-step effect cycle.
pub const fn edge_index(perimeter: u8) -> usize {
    perimeter as usize / 8
}
#[cfg(any(test, target_os = "none"))]
mod frame_timer;
#[cfg(target_os = "none")]
pub use samd51j18a as mcu;
#[cfg(target_os = "none")]
pub mod hardware;
#[cfg(target_os = "none")]
pub mod leds;
