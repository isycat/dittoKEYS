#![no_std]

include!(concat!(env!("OUT_DIR"), "/map.rs"));

#[cfg(feature = "via")]
pub const VIA_DEFINITION: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));

#[cfg(test)]
mod tests {
    use super::*;
    use keyboard_core::{Binding, engine::Report};

    #[test]
    fn layout_and_inheritance_follow_the_board_yaml() {
        assert_eq!((ROWS, COLS), (2, 2));
        assert_eq!(KEYS.map(|key| key.index), [1, 0, 2]);
        assert_eq!(DEFAULT.keys[0][3], Binding::NONE);
        assert_eq!(DEFAULT.keys[0][1].code, 4);
        assert_eq!(DEFAULT.keys[0][2].code, 0x5221);
        let letter = DEFAULT.resolve(1, 1).unwrap();
        assert_eq!(letter.binding.text(false), Some("å"));
        assert_eq!(letter.binding.text(true), Some("Å"));
        let enter = DEFAULT.resolve(1, 0).unwrap();
        assert_eq!(enter.source, 0);
        let mut report = Report {
            mods: enter.mods,
            ..Report::default()
        };
        report.add(enter.binding.code);
        assert_eq!(report.boot(), [64, 0, 40, 0, 0, 0, 0, 0]);
    }

    #[cfg(feature = "via")]
    #[test]
    fn via_uses_this_boards_matrix_and_defaults() {
        assert!(VIA_DEFINITION.contains(NAME));
        assert!(VIA_DEFINITION.contains("Type å"));
        let mut map = DEFAULT;
        let mut packet = [0; 32];
        packet[..6].copy_from_slice(&[5, 0, 0, 1, 0, 5]);
        keyboard_core::via::handle(&mut map, &DEFAULT, COLS, &mut packet);
        assert_eq!(map.resolve(0, 1).unwrap().binding.code, 5);
        packet[0] = 6;
        keyboard_core::via::handle(&mut map, &DEFAULT, COLS, &mut packet);
        assert_eq!(map, DEFAULT);
    }
}
