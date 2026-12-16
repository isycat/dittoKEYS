//! CTRL v12 custom values. The session owns persistence and live host LED synchronization.
use crate::Config;

include!(concat!(env!("OUT_DIR"), "/via_ids.rs"));

/// Return false for commands belonging to other handlers. Invalid custom
/// commands reply with VIA's unhandled status without changing settings.
pub fn custom(c: &mut Config, p: &mut [u8; 32]) -> bool {
    let write = match p[0] {
        7 => true,
        8 => false,
        9 if matches!(p[1], 0 | 3) => return true,
        9 => {
            p[0] = 255;
            return true;
        }
        _ => return false,
    };
    let (channel, id) = (p[1], p[2]);
    let value = &mut p[3..5];
    if !transfer(c, channel, id, value, write) {
        p[0] = 255;
    }
    true
}

fn transfer(c: &mut Config, channel: u8, id: u8, v: &mut [u8], write: bool) -> bool {
    let byte = |x: &mut u8, v: &mut [u8]| if write { *x = v[0] } else { v[0] = *x };
    let flag = |x: &mut bool, v: &mut [u8]| {
        if write {
            *x = v[0] != 0
        } else {
            v[0] = *x as u8
        }
    };
    let code = |x: &mut u16, v: &mut [u8]| {
        if write {
            *x = u16::from_be_bytes([v[0], v[1]])
        } else {
            v.copy_from_slice(&x.to_be_bytes())
        }
    };
    let colour = |x: &mut [u8; 3], v: &mut [u8]| {
        if write {
            x[..2].copy_from_slice(v)
        } else {
            v.copy_from_slice(&x[..2])
        }
    };
    let term = |x: &mut u32, v: &mut [u8], min: u8| {
        if write {
            *x = u32::from(v[0].max(min)) * 10
        } else {
            v[0] = (*x / 10) as u8
        }
    };
    let l = &mut c.light;
    if channel == 3 {
        match id {
            1 => byte(&mut l.hsv[2], v),
            // Effect zero switches off zones, preserving Scroll Lock and the previous effect.
            2 if !write => {
                v[0] = if l.zone == 3 {
                    0
                } else {
                    EFFECTS[l.effect as usize]
                }
            }
            2 if v[0] == 0 => l.zone = 3,
            2 => {
                let Some(i) = EFFECTS.iter().position(|&n| n == v[0]) else {
                    return false;
                };
                if l.zone == 3 {
                    l.zone = 0;
                }
                l.effect = i as u8;
            }
            3 => byte(&mut l.speed, v),
            4 => colour(&mut l.hsv, v),
            _ => return false,
        }
        return true;
    }
    if channel != 0 {
        return false;
    }
    let s = &mut c.settings;
    if let Some(i) = GROUPS.iter().position(|&n| n == id) {
        let bit = 1 << i;
        if write {
            s.groups = (s.groups & !bit) | if v[0] == 0 { 0 } else { bit };
        } else {
            v[0] = u8::from(s.groups & bit != 0);
        }
        return true;
    }
    match id {
        1 if !write || v[0] < 4 => byte(&mut l.zone, v),
        2 if !write => v[0] = l.scroll.is_some() as u8,
        2 if v[0] == 0 => {
            if let Some(hsv) = l.scroll.take() {
                c.scroll_hsv = hsv
            }
        }
        2 => {
            l.scroll.get_or_insert(c.scroll_hsv);
        }
        3 | 4 => {
            let hsv = l.scroll.as_mut().unwrap_or(&mut c.scroll_hsv);
            if id == 3 {
                colour(hsv, v)
            } else {
                byte(&mut hsv[2], v)
            }
        }
        6 => flag(&mut s.altgr_enabled, v),
        7 => term(&mut s.dance_ms, v, 10),
        11 => flag(&mut s.plain_ralt, v),
        12 => flag(&mut s.altgr_extra, v),
        13 if write && v[0] >= 5 => l.under = 0,
        13 => byte(&mut l.under, v),
        14 => colour(&mut l.under_hsv, v),
        15 => byte(&mut l.under_hsv[2], v),
        16 => flag(&mut c.paint_mode, v),
        17 if write && v[0] > 15 => c.brush = 0,
        17 => byte(&mut c.brush, v),
        18 if c.brush == 0 => {
            if !write {
                v.fill(0)
            }
        }
        19 => flag(&mut l.show_paint, v),
        20 if !write => v[0] = 0,
        20 => {
            let brush = match v[0] {
                1 => 0,
                2 => c.brush,
                _ => return false,
            };
            c.paint_slots.fill(brush);
            c.paint
                .fill(brush.checked_sub(1).map(|i| c.palette[i as usize]));
        }
        18 | 21..=50 => {
            let i = match id {
                18 => c.brush - 1,
                21..=35 => id - 21,
                _ => id - 36,
            };
            let hsv = &mut c.palette[i as usize];
            if id < 36 {
                colour(hsv, v)
            } else {
                byte(&mut hsv[2], v)
            }
            if write {
                for (paint, &slot) in c.paint.iter_mut().zip(&c.paint_slots) {
                    if slot == i + 1 {
                        *paint = Some(*hsv)
                    }
                }
            }
        }
        51..=54 => code(&mut s.tap_hold[usize::from(id - 51)].0, v),
        55..=58 => code(&mut s.tap_hold[usize::from(id - 55)].1, v),
        59 => term(&mut s.hold_ms, v, 5),
        60 => flag(&mut c.game.active, v),
        61 => flag(&mut c.game.swap, v),
        62 => code(&mut c.game.target, v),
        63 => flag(&mut c.game.bypass, v),
        64 => flag(&mut c.game.led, v),
        65 => flag(&mut c.game.follow, v),
        69 if !write => v[0] = c.timing.host as u8,
        69 => {
            use keyboard_core::typing::Host;
            c.timing.host = match v[0] {
                0 => Host::Windows,
                1 => Host::Linux,
                2 => Host::Mac,
                _ => return false,
            };
        }
        70 => flag(&mut s.tap_ralt, v),
        71 if !write || (10..=100).contains(&v[0]) => byte(&mut c.fps, v),
        72 => flag(&mut c.extra_port, v),
        73 => flag(&mut c.power_limit, v),
        74 => flag(&mut c.nkro, v),
        66 | 67 => {
            let mut hsv = l.game.unwrap_or(crate::GAME_HSV);
            if id == 66 {
                colour(&mut hsv, v)
            } else {
                byte(&mut hsv[2], v)
            }
            if write {
                l.game = Some(hsv)
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn command(c: &mut Config, command: [u8; 5]) -> [u8; 5] {
        let mut p = [0; 32];
        p[..5].copy_from_slice(&command);
        assert!(custom(c, &mut p));
        p[..5].try_into().unwrap()
    }

    #[test]
    fn v12_table_and_rejection() {
        let mut c = Config::default();
        let before = c.clone();
        for id in 0..=255 {
            let supported = matches!(id, 1..=74) || GROUPS.contains(&id);
            assert_eq!(
                command(&mut c, [8, 0, id, 0, 0])[0] == 8,
                supported,
                "field {id}"
            );
            if !supported {
                assert_eq!(command(&mut c, [7, 0, id, 1, 1])[0], 255)
            }
        }
        assert_eq!(command(&mut c, [7, 3, 2, 255, 0])[0], 255);
        assert_eq!(command(&mut c, [7, 1, 1, 0, 0])[0], 255);
        for channel in [0, 3] {
            assert_eq!(command(&mut c, [9, channel, 0, 0, 0])[0], 9)
        }
        assert_eq!(c, before);
        assert!(!custom(&mut c, &mut [4; 32]));
        assert!(crate::VIA_DEFINITION.contains("id_isycat_68"));
        assert!(crate::VIA_DEFINITION.contains("id_qmk_rgb_matrix_effect"));
    }

    #[test]
    fn via_extensions_survive_native_round_trip() {
        let mut c = Config::default();
        for (id, value) in [(69, 2), (70, 1), (71, 55), (72, 1), (73, 0), (74, 1)] {
            assert_eq!(command(&mut c, [7, 0, id, value, 0])[0], 7);
            assert!(crate::VIA_DEFINITION.contains(match id {
                69 => "id_isycat_69",
                70 => "id_isycat_70",
                71 => "id_isycat_71",
                72 => "id_isycat_72",
                73 => "id_isycat_73",
                _ => "id_isycat_74",
            }));
            let mut read = Config::decode(&c.encode().unwrap()).unwrap();
            assert_eq!(command(&mut read, [8, 0, id, 0, 0])[3], value);
        }
        let saved = c.clone();
        for (id, value) in [(69, 3), (71, 9), (71, 101)] {
            assert_eq!(command(&mut c, [7, 0, id, value, 0])[0], 255);
        }
        assert_eq!(c, saved);
    }

    #[test]
    fn big_endian_keycodes_timing_and_remaps() {
        let mut c = Config::default();
        for id in [51, 54, 55, 58, 62] {
            command(&mut c, [7, 0, id, 0x04, 0x72]);
            assert_eq!(command(&mut c, [8, 0, id, 0, 0]), [8, 0, id, 0x04, 0x72]);
        }
        assert_eq!(c.settings.tap_hold[3], (0x0472, 0x0472));
        command(&mut c, [7, 0, 59, 1, 0]);
        command(&mut c, [7, 0, 7, 0, 0]);
        assert_eq!((c.settings.hold_ms, c.settings.dance_ms), (50, 100));
        command(&mut c, [7, 0, 68, 0, 0]);
        assert_eq!(c.settings.groups, crate::SETTINGS.groups & !2);
    }

    #[test]
    fn zone_off_keeps_indicators_and_underlying_effect() {
        let mut c = Config::default();
        for &id in EFFECTS {
            command(&mut c, [7, 3, 2, id, 0]);
            assert_eq!(command(&mut c, [8, 3, 2, 0, 0])[3], id);
            let effect = c.light.effect;
            command(&mut c, [7, 3, 2, 0, 0]);
            assert_eq!((c.light.zone, c.light.effect), (3, effect));
            assert!(c.light.scroll.is_some());
        }
        command(&mut c, [7, 0, 3, 12, 34]);
        command(&mut c, [7, 0, 2, 0, 0]);
        command(&mut c, [7, 0, 4, 56, 0]);
        let mut c = Config::decode(&c.encode().unwrap()).unwrap();
        assert_eq!(c.light.scroll, None);
        command(&mut c, [7, 0, 2, 1, 0]);
        assert_eq!(c.light.scroll, Some([12, 34, 56]));
    }

    #[test]
    fn palette_links_survive_save_and_clear() {
        let mut c = Config::default();
        command(&mut c, [7, 0, 17, 15, 0]);
        command(&mut c, [7, 0, 20, 2, 0]);
        let mut c = Config::decode(&c.encode().unwrap()).unwrap();
        command(&mut c, [7, 0, 35, 111, 222]);
        command(&mut c, [7, 0, 50, 128, 0]);
        assert_eq!(c.paint, [Some([111, 222, 128]); 88]);
        command(&mut c, [7, 0, 20, 1, 0]);
        assert_eq!(c.paint, [None; 88]);
        assert_eq!(c.paint_slots, [0; 88]);
    }
}
