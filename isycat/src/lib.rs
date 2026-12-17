#![no_std]
pub use drop_ctrl_v1 as board;
include!(concat!(env!("OUT_DIR"), "/map.rs"));

#[cfg(feature = "via")]
pub fn via(map: &mut Map, p: &mut [u8; 32]) {
    keyboard_core::via::handle(map, &DEFAULT, COLS, p)
}

#[cfg(feature = "native")]
pub const fn descriptor(section: u8) -> Option<&'static str> {
    match section {
        0 => Some(board::BOARD),
        1 => Some(board::LAYOUT),
        2 => Some(include_str!("../keymap.yaml")),
        3 => Some(board::FEATURES),
        4 => Some(include_str!("../features.yaml")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn live_v12_via_keymap() {
        // Word-wise FNV over 352 little-endian keycodes read from the live VIA matrix.
        let mut hash = 2166136261u32;
        for l in [0, 2, 3, 4] {
            for (position, b) in DEFAULT.keys[l].iter().enumerate() {
                let old = match (l, position, b.code) {
                    // The saved VIA map alone uses transparent Fn+Esc.
                    (2, 0, 0x7c00) => 1,
                    (_, _, 0x5221) => 0x7e08,
                    (_, _, 0x5222) => 0x5221,
                    (_, _, other) => other,
                };
                hash = (hash ^ u32::from(old)).wrapping_mul(16777619);
            }
        }
        assert_eq!(hash, 3780272035);
        assert_eq!(DEFAULT.keys[2][0].code, 0x7c00);
        assert_eq!(DEFAULT.keys[2][37].code, 0x7e06);
    }
    #[test]
    fn layers() {
        let mut m = DEFAULT;
        assert_eq!(m.resolve(1, 25).unwrap().binding.text(true), Some("Å"));
        assert_eq!(m.resolve(1, 26).unwrap().mods, 64);
        assert_eq!(m.resolve(2, 73).unwrap().mods, 1);
        assert!(m.set_parent(4, 1));
        assert!(!m.set_parent(1, 4));
        assert_eq!(m.resolve(4, 25).unwrap().source, 1);
        m.layers[1].parent = 4;
        assert!(m.resolve(4, 26).is_none());
    }
    #[cfg(feature = "via")]
    #[test]
    fn via_round_trip() {
        let mut m = DEFAULT;
        let mut p = [0; 32];
        p[..6].copy_from_slice(&[5, 0, 3, 1, 0x7e, 0x10]);
        via(&mut m, &mut p);
        assert_eq!(m.resolve(0, 25).unwrap().binding.text(false), Some("ä"));
        p[..4].copy_from_slice(&[0x12, 0, 50, 2]);
        p[4..].fill(0);
        via(&mut m, &mut p);
        assert_eq!(&p[4..6], &[0x7e, 0x10]);
        p[..4].copy_from_slice(&[0x13, 0, 51, 2]);
        p[4..6].copy_from_slice(&[0x11, 0]);
        via(&mut m, &mut p);
        assert_eq!(m.keys[0][25].code, 0x7e11);
        p[..4].copy_from_slice(&[0x13, 0, 0, 29]);
        via(&mut m, &mut p);
        assert_eq!(p[0], 255);
        p[0] = 6;
        via(&mut m, &mut p);
        assert_eq!(m, DEFAULT);
    }
}
pub use keyboard_core::Binding;
#[cfg(feature = "via")]
pub const VIA_DEFINITION: &str = include_str!(concat!(env!("OUT_DIR"), "/via.json"));
include!(concat!(env!("OUT_DIR"), "/settings.rs"));

pub fn handle(map: &mut Map, p: &mut [u8; 32]) {
    #[cfg(feature = "native")]
    if p[0] == 0xd1 {
        let start = u16::from_be_bytes([p[2], p[3]]) as usize;
        let section = descriptor(p[1]).and_then(|s| s.as_bytes().get(start..));
        p[4..].fill(0);
        if let Some(data) = section {
            let n = data.len().min(27);
            p[4] = n as u8;
            p[5..5 + n].copy_from_slice(&data[..n]);
        } else {
            p[4] = 255
        }
        return;
    }
    #[cfg(feature = "via")]
    via(map, p);
    #[cfg(not(feature = "via"))]
    {
        let _ = map;
        p[0] = 255;
    }
}
pub mod game_mode;
pub use keyboard_core::lighting;
pub use keyboard_core::typing;
mod config;
pub mod defaults;
pub mod persistence;
pub use config::*;
pub mod protocol;
#[cfg(feature = "via")]
pub mod via;
#[cfg(feature = "via")]
mod via_macros;
