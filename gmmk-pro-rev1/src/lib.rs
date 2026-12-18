//! Physical layout and LED routing for the original ANSI board only.
#![no_std]
#![forbid(unsafe_code)]
include!(concat!(env!("OUT_DIR"), "/map.rs"));
pub mod input;
pub mod leds;
pub mod runtime;

#[cfg(feature = "via")]
pub const VIA_DEFINITION: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));

/// STM32 ROM DFU is shared with other devices. This only filters candidates.
/// The WestBerry rev2 must never enter the STM32 update path.
pub const DFU_USB_ID: (u16, u16) = (0x0483, 0xdf11);

/// VIA encoder commands address the two directions separately. A press
/// remains an ordinary matrix switch on row 0, column 1.
#[derive(Clone, Copy)]
pub struct Knob([[u16; 2]; ENCODER.len()]);

impl Default for Knob {
    fn default() -> Self {
        Self(ENCODER)
    }
}

impl Knob {
    pub fn turn(&self, layer: usize, clockwise: bool) -> Option<u16> {
        self.resolve(&DEFAULT, layer, clockwise)
    }

    /// Respect the user's current layer parents, including edits after boot.
    pub fn resolve(&self, map: &Map, mut layer: usize, clockwise: bool) -> Option<u16> {
        for _ in 0..ENCODER.len() {
            let code = self.0.get(layer)?[usize::from(clockwise)];
            if code != 1 {
                return (code != 0).then_some(code);
            }
            layer = map.layers[layer].parent;
        }
        None
    }

    #[cfg(feature = "via")]
    pub fn via(&mut self, map: &mut Map, packet: &mut [u8; 32]) {
        match packet[0] {
            0x14 | 0x15 => {
                let [layer, index, direction] = [packet[1], packet[2], packet[3]].map(usize::from);
                if index != 0 || direction > 1 || layer >= self.0.len() {
                    packet[0] = 0xff;
                    return;
                }
                let code = &mut self.0[layer][direction];
                if packet[0] == 0x14 {
                    packet[4..6].copy_from_slice(&code.to_be_bytes());
                } else {
                    *code = u16::from_be_bytes([packet[4], packet[5]]);
                }
            }
            _ => {
                if packet[0] == 6 {
                    *self = Self::default();
                }
                keyboard_core::via::handle(map, &DEFAULT, COLS, packet);
            }
        }
    }
}

pub fn frames(
    mut color: impl FnMut(&aw20216s::Led) -> [u8; 3],
) -> [aw20216s::Frame; CHIP_SELECT.len()] {
    let mut frames = [aw20216s::Frame::OFF; CHIP_SELECT.len()];
    for led in &LEDS {
        frames[led.chip].set(led.channels, color(led));
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ansi_matrix_and_knob() {
        let knob = Knob::default();
        assert_eq!(knob.turn(0, false), Some(0xaa));
        assert_eq!(knob.turn(1, true), Some(0xa9));
        assert_eq!(knob.turn(2, true), Some(0xab));
        assert_eq!(knob.turn(2, false), Some(0xac));
        assert_eq!(knob.turn(3, false), None);
        assert_eq!((ROWS, COLS, KEYS.len()), (11, 8, 83));
        assert_eq!((VID, PID), (0x320f, 0x5044));
        assert_eq!(DEFAULT.resolve(0, 11).unwrap().binding.code, 41);
        assert_eq!(DEFAULT.resolve(0, 1).unwrap().binding.name, "Consumer.Mute");
        assert_eq!(DEFAULT.resolve(2, 82).unwrap().binding.name, "Bootloader");
        assert_eq!(DEFAULT.resolve(2, 15).unwrap().binding.name, "1");
        assert_eq!(KEYS.iter().find(|k| k.id == "space").unwrap().width, 6.25);
        assert_ne!(DFU_USB_ID, (0x342d, 0xdfa0));
    }
    #[test]
    fn every_switch_except_knob_has_one_distinct_rgb_led() {
        assert_eq!(CHIP_SELECT, ["PB13", "PB14"]);
        assert_eq!(LEDS.len(), 98);
        assert_eq!(LEDS.iter().filter(|l| l.key.is_none()).count(), 16);
        for key in KEYS {
            assert_eq!(
                LEDS.iter().filter(|l| l.key == Some(key.index)).count(),
                usize::from(key.id != "knob")
            );
        }
        let [a, b] = frames(|led| {
            if led.key == Some(11) {
                [5, 7, 9]
            } else {
                [1, 1, 1]
            }
        });
        assert_eq!(&a.pwm()[..3], &[5, 7, 9]);
        assert_eq!(
            a.pwm().iter().chain(b.pwm()).filter(|v| **v != 0).count(),
            294
        );
    }
    #[cfg(feature = "via")]
    #[test]
    fn via_layout_and_knob_press() {
        assert!(VIA_DEFINITION.contains(r#"0,1\n\n\n\n\n\n\n\n\ne0"#));
        assert!(VIA_DEFINITION.contains(NAME));
        assert!(VIA_DEFINITION.contains("0x5044"));
        let mut map = DEFAULT;
        let mut knob = Knob::default();
        let mut edit = [0; 32];
        edit[..6].copy_from_slice(&[0x15, 0, 0, 1, 0, 0xa8]);
        knob.via(&mut map, &mut edit);
        assert_eq!(knob.turn(1, true), Some(0xa8));
        assert_eq!(knob.turn(0, false), Some(0xaa));
        edit[0] = 0x14;
        edit[5] = 0;
        knob.via(&mut map, &mut edit);
        assert_eq!(edit[5], 0xa8);
        for invalid in [[0x15, 3, 0, 1], [0x15, 0, 1, 1], [0x15, 0, 0, 2]] {
            edit[..4].copy_from_slice(&invalid);
            knob.via(&mut map, &mut edit);
            assert_eq!(edit[0], 0xff);
        }
        edit[0] = 6;
        knob.via(&mut map, &mut edit);
        assert_eq!(knob.turn(0, true), Some(0xa9));
        let mut packet = [0; 32];
        packet[..6].copy_from_slice(&[5, 0, 0, 1, 0, 4]);
        keyboard_core::via::handle(&mut map, &DEFAULT, COLS, &mut packet);
        assert_eq!(map.resolve(0, 1).unwrap().binding.code, 4);
        assert_eq!(map.resolve(0, 11).unwrap().binding.code, 41);
    }
}
