//! Physical layout and LED routing for the GMMK Pro rev2 (ANSI by default, ISO with `iso`).
#![no_std]
#![forbid(unsafe_code)]
include!(concat!(env!("OUT_DIR"), "/map.rs"));
pub mod input;
pub mod leds;

#[cfg(feature = "via")]
pub const VIA_DEFINITION: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));

/// WestBerry DFU is distinct from STM32 ROM DFU. This ID only filters candidates.
pub const DFU_USB_ID: (u16, u16) = wb32f3g71::DFU_USB_ID;
gmmk_pro::bind_board!(2);
