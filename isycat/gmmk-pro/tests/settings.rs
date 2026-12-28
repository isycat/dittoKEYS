#![cfg(feature = "via")]
use gmmk_pro_rev1::{Board, LEDS};
use isycat_gmmk_pro::{Session, lighting::ScrollTarget};
type App = Session<Board>;
fn packet(app: &mut App, data: [u8; 5]) -> [u8; 5] {
    let mut p = [0; 32];
    p[..5].copy_from_slice(&data);
    app.via(0, &mut p, |_| false);
    p[..5].try_into().unwrap()
}

#[test]
fn all_original_fields_write_and_read_back() {
    let mut app = App::default();
    for id in 1..=60 {
        let value = match id {
            1 => [2, 0],
            2 | 5 | 6 | 8..=12 | 16 | 19 => [0, 0],
            3 | 14 | 21..=35 => [145, 68],
            4 | 15 | 36..=50 => [194, 0],
            7 | 59 => [43, 0],
            13 => [4, 0],
            17 => [15, 0],
            18 | 20 => continue,
            51..=58 => [4, 0x71],
            60 => [2, 0],
            _ => unreachable!(),
        };
        let [a, b] = value;
        assert_eq!(packet(&mut app, [7, 0, id, a, b])[0], 7, "write id {id}");
        assert_eq!(
            packet(&mut app, [8, 0, id, 0, 0]),
            [8, 0, id, a, b],
            "read id {id}"
        );
    }
    let s = *app.keyboard.settings_mut();
    assert_eq!(s.groups, 0);
    assert_eq!(s.tap_hold, [(0x471, 0x471); 4]);
    assert_eq!((s.hold_ms, s.dance_ms), (430, 430));
    assert!(!s.altgr_extra && !s.plain_ralt && !s.altgr_enabled);
    assert_eq!(app.lights.target, ScrollTarget::Both);
    assert_eq!(app.lights.light.scroll, None);
    packet(&mut app, [7, 0, 2, 1, 0]);
    assert_eq!(app.lights.light.scroll, Some([145, 68, 194]));
    assert_eq!(app.lights.light.under_hsv, [145, 68, 194]);
    assert_eq!(app.lights.palette, [[145, 68, 194]; 15]);
    for (id, a, b) in [(1, 81, 0), (3, 110, 0), (4, 160, 91)] {
        assert_eq!(packet(&mut app, [7, 3, id, a, b])[0], 7);
        assert_eq!(packet(&mut app, [8, 3, id, 0, 0]), [8, 3, id, a, b]);
    }
    for id in [0, 1, 5, 12, 13, 14, 15, 19, 23, 34, 41] {
        assert_eq!(packet(&mut app, [7, 3, 2, id, 0])[0], 7);
        assert_eq!(packet(&mut app, [8, 3, 2, 0, 0])[3], id);
    }
}

#[test]
fn palette_edits_recolour_every_key_using_that_slot() {
    let mut app = App::default();
    for cmd in [
        [7, 0, 17, 15, 0],
        [7, 0, 20, 2, 0],
        [7, 0, 35, 85, 255],
        [7, 0, 50, 255, 0],
    ] {
        assert_eq!(packet(&mut app, cmd)[0], 7);
    }
    for key in LEDS.iter().filter_map(|led| led.key) {
        assert_eq!(app.lights.painted(key), Some([85, 255, 255]));
    }
    packet(&mut app, [7, 0, 20, 1, 0]);
    for key in LEDS.iter().filter_map(|led| led.key) {
        assert_eq!(app.lights.painted(key), None);
    }
}

#[test]
fn reject_bad_values_and_do_not_acknowledge_unsaved_edits() {
    let mut app = App::default();
    for cmd in [
        [7, 0, 1, 4, 0],
        [7, 0, 13, 5, 0],
        [7, 0, 17, 16, 0],
        [7, 0, 20, 3, 0],
        [7, 0, 51, 0x7c, 0],
        [7, 0, 59, 4, 0],
        [7, 0, 60, 3, 0],
        [7, 0, 7, 9, 0],
        [7, 3, 2, 44, 0],
        [7, 1, 3, 1, 0],
    ] {
        let read = [8, cmd[1], cmd[2], 0, 0];
        let before = packet(&mut app, read);
        assert_eq!(packet(&mut app, cmd)[0], 255, "{cmd:?}");
        assert_eq!(packet(&mut app, read), before);
    }
    for channel in [0, 3] {
        assert_eq!(packet(&mut app, [9, channel, 0, 0, 0])[0], 255);
        let mut p = [0; 32];
        p[..2].copy_from_slice(&[9, channel]);
        app.via(0, &mut p, |_| true);
        assert_eq!(p[0], 9);
    }
}
