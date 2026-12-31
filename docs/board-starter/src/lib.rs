#![no_std]
include!(concat!(env!("OUT_DIR"), "/map.rs"));
include!(concat!(env!("OUT_DIR"), "/inputs.rs"));

use keyboard_core::engine::Settings;
use stm32f303::Io;

pub const SETTINGS: Settings = Settings {
    debounce: 5,
    altgr_enabled: true,
    plain_ralt: true,
    altgr_extra: true,
    tap_ralt: true,
    extra_keys: &[],
    hold_ms: 200,
    interrupt_hold: true,
    dance_ms: 200,
    dance: [0; 2],
    tap_hold: [(0, 0); 4],
    rules: &[],
    groups: 0,
    mask: 0x71,
    hide: false,
    add_first: false,
};

pub fn prepare(pins: &mut impl Io) {
    pins.pull_up(INPUTS.port, INPUTS.mask);
    pins.open_drain(STROBES.port, STROBES.mask);
}

/// One bit per column, set while the switch is down.
pub fn scan(pins: &mut impl Io, mut delay_us: impl FnMut(u16)) -> [u32; ROWS] {
    core::array::from_fn(|row| {
        let strobe = STROBES.bit(row);
        pins.drive_low(STROBES.port, strobe);
        delay_us(SETTLE_US);
        let levels = pins.read(INPUTS.port);
        pins.release(STROBES.port, strobe);
        delay_us(RELEASE_US);
        u32::from(INPUTS.levels(!levels))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyboard_core::engine::{Engine, Event};

    fn press(rows: [u32; ROWS]) -> [u8; 8] {
        let mut engine = Engine::new(SETTINGS);
        let mut report = [0; 8];
        for now in [0, 5] {
            engine.scan(&DEFAULT, &rows, COLS, now, |event| {
                if let Event::Hid(r) = event {
                    report = r.boot()
                }
            });
        }
        report
    }

    #[test]
    fn keys_type_what_the_keymap_says() {
        assert_eq!(press([0b01, 0]), [0, 0, 4, 0, 0, 0, 0, 0]); // A
        assert_eq!(press([0b10, 0]), [0, 0, 40, 0, 0, 0, 0, 0]); // Enter
    }

    #[test]
    fn unset_keys_use_the_parent_layer() {
        let fn_layer = DEFAULT.layers.iter().position(|l| l.name == "fn").unwrap();
        assert_eq!(
            DEFAULT.resolve(fn_layer, 0).unwrap().binding.name,
            "Consumer.PlayPause"
        );
        assert_eq!(DEFAULT.resolve(fn_layer, 3).unwrap().source, 0);
    }
}
