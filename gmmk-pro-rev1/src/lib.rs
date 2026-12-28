//! Physical layout and LED routing for the GMMK Pro rev1 (ANSI by default, ISO with `iso`).
#![no_std]
#![forbid(unsafe_code)]
include!(concat!(env!("OUT_DIR"), "/map.rs"));
pub mod input;
pub mod leds;

#[cfg(feature = "via")]
pub const VIA_DEFINITION: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));

/// STM32 ROM DFU is shared with other devices. This only filters candidates.
/// The WestBerry rev2 must never enter the STM32 update path.
pub const DFU_USB_ID: (u16, u16) = (0x0483, 0xdf11);

gmmk_pro::bind_board!(1);
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matrix_and_knob() {
        let knob = Knob::default();
        assert_eq!(knob.turn(0, false), Some(0xaa));
        assert_eq!(knob.turn(1, true), Some(0xa9));
        assert_eq!(knob.turn(2, true), Some(0xab));
        assert_eq!(knob.turn(2, false), Some(0xac));
        assert_eq!(knob.turn(3, false), None);
        assert_eq!(
            (ROWS, COLS, KEYS.len()),
            (11, 8, 83 + usize::from(cfg!(feature = "iso")))
        );
        assert_eq!((VID, PID), (0x320f, 0x5044));
        assert_eq!(DEFAULT.resolve(0, 11).unwrap().binding.code, 41);
        assert_eq!(DEFAULT.resolve(0, 1).unwrap().binding.name, "Consumer.Mute");
        assert_eq!(
            DEFAULT
                .resolve(2, if cfg!(feature = "iso") { 19 } else { 82 })
                .unwrap()
                .binding
                .name,
            "Bootloader"
        );
        assert_eq!(DEFAULT.resolve(2, 15).unwrap().binding.name, "1");
        assert_eq!(KEYS.iter().find(|k| k.id == "space").unwrap().width, 6.25);
        assert_ne!(DFU_USB_ID, (0x342d, 0xdfa0));
        let enter = KEYS.iter().find(|k| k.id == "enter").unwrap();
        #[cfg(feature = "iso")]
        {
            assert_eq!(enter.height, 2.);
            assert_eq!(enter.secondary, Some([-0.25, 0., 1.5, 1.]));
            assert_eq!(DEFAULT.resolve(0, 19).unwrap().binding.code, 0x64);
            assert_eq!(DEFAULT.resolve(0, 68).unwrap().binding.code, 0x32);
            assert!(!KEYS.iter().any(|k| k.index == 82));
        }
        #[cfg(not(feature = "iso"))]
        {
            assert_eq!(enter.width, 2.25);
            assert!(enter.secondary.is_none());
            assert_eq!(DEFAULT.resolve(0, 82).unwrap().binding.code, 0x31);
        }
    }
    #[test]
    fn every_switch_except_knob_has_one_distinct_rgb_led() {
        assert_eq!(CHIP_SELECT, ["PB13", "PB14"]);
        assert_eq!(LEDS.len(), KEYS.len() + 15);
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
            LEDS.len() * 3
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
