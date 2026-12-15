//! Drop CTRL v1 board definition.
//!
//! Data: board.yaml (hardware), hardware_layout.yaml (keys + LEDs), keymap.yaml
//! (stock keymap), features.yaml (lighting capabilities, USB settings).
//! Code: only the CTRL's own hardware, which no YAML can describe.
//!
//! Firmware crates use it like this:
//!
//! ```ignore
//! keyboard_core::firmware! {
//!     board: drop_ctrl_v1,
//!     keymap: "keymap.yaml",      // optional, else the stock one
//!     features: "features.yaml",  // optional, layered on top of ours
//!     custom: MyStuff,            // optional
//! }
//! ```
#![no_std]

pub mod power;

// Packs the four YAML files into `DEFINITION` and generates `keys::*`,
// `leds::*` (named after hardware_layout.yaml ids), `board::*` constants, `settings::*`
// accessors for features.yaml, `CustomKey`, and `Extras` from board.yaml.
keyboard_core::board_definition! {
    board:    "board.yaml",
    hardware_layout: "hardware_layout.yaml",
    keymap:   "keymap.yaml",
    features: "features.yaml",
    memory:   "memory.x",
    hardware: power::Power,   // built with Power::new(extras); runs under any firmware
}

impl keyboard_core::Behaviour for power::Power {
    fn on_custom(&mut self, cx: &mut keyboard_core::Ctx, key: keyboard_core::CustomKey, pressed: bool) {
        match CustomKey::from(key) {
            CustomKey::UsbExtraPort if pressed => self.toggle_extra_port(cx),
            CustomKey::UsbPowerLimit if pressed => self.toggle_power_limit(cx),
            _ => {}
        }
    }

    fn tick(&mut self, cx: &mut keyboard_core::Ctx) {
        self.tick(cx);
    }
}
