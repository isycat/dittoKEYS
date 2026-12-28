use isycat::{DEFAULT, KEYS, SETTINGS};
use keyboard_core::engine::{Engine, Event, Report};
fn key(id: &str) -> usize {
    KEYS.iter().find(|k| k.id == id).unwrap().index
}
fn press(e: &mut Engine<88>, id: &str, down: bool, t: u32) -> Vec<Event> {
    let mut v = vec![];
    e.change(&DEFAULT, key(id), down, t, &mut |event| v.push(event));
    v
}
#[test]
fn bootloader_hold_fires_once_on_release_across_wrap() {
    for duration in [499, 500, 3000] {
        let mut engine = Engine::new(SETTINGS);
        let start = u32::MAX - 250;
        press(&mut engine, "fn", true, start - 1);
        let mut events = press(&mut engine, "b", true, start);
        let end = start.wrapping_add(duration);
        engine.tick(end, false, &mut |event| events.push(event));
        events.extend(press(&mut engine, "fn", false, end));
        let resets = |list: &[Event]| {
            list.iter()
                .filter(|e| matches!(e, Event::Action(0x7c00)))
                .count()
        };
        assert_eq!(resets(&events), 0);
        events.extend(press(&mut engine, "b", false, end));
        events.extend(press(&mut engine, "b", false, end.wrapping_add(1)));
        assert_eq!(resets(&events), usize::from(duration >= 500));
    }
}
#[test]
fn stable_for_full_interval_across_microsecond_wrap() {
    let mut engine = Engine::new(SETTINGS);
    let mut rows = [0; 11];
    let mut events = Vec::new();
    for (delta, bits) in [(0u32, 2), (200, 0), (300, 2), (5299, 2), (5300, 2)] {
        rows[3] = bits;
        engine.scan_micros(
            &DEFAULT,
            &rows,
            8,
            (delta + 995) / 1000,
            (u32::MAX - 2300).wrapping_add(delta),
            |event| events.push((delta, event)),
        );
    }
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, 5300);
}
#[test]
fn debounce_and_wrap() {
    let mut e = Engine::new(SETTINGS);
    let mut m = [0; 11];
    let mut v = vec![];
    for (t, down) in [
        (u32::MAX - 5, true),
        (u32::MAX - 4, false),
        (u32::MAX - 3, true),
        (0, true),
        (1, true),
        (2, false),
        (7, false),
    ] {
        m[3] = if down { 2 } else { 0 };
        e.scan(&DEFAULT, &m, 8, t, |x| v.push((t, x)));
    }
    let mut r = Report::default();
    r.add(4);
    assert_eq!(v, [(1, Event::Hid(r)), (7, Event::Hid(Report::default()))]);
}
#[test]
fn latched_layers_and_explicit_return_to_base() {
    let mut m = DEFAULT;
    let mut e = Engine::new(SETTINGS);
    m.keys[0][25] = isycat::binding(0x5262);
    m.keys[2][25] = isycat::binding(0x5262);
    m.keys[2][26] = isycat::binding(0x5200);
    for (i, expected) in [(25, 2), (25, 0), (25, 2), (26, 0)] {
        for down in [true, false] {
            e.change(&m, i, down, 0, &mut |_| panic!());
        }
        assert_eq!(e.layer, expected);
    }
}
#[test]
fn right_alt_compatibility_and_optional_tap() {
    let mut m = DEFAULT;
    let mut e = Engine::new(SETTINGS);
    m.keys[0][44] = isycat::binding(0xe6);
    e.settings.tap_ralt = true;
    let mut events = Vec::new();
    for down in [true, false] {
        e.change(&m, 44, down, 0, &mut |event| events.push(event));
    }
    assert!(matches!(events[0],Event::Hid(r) if r.mods==64));
    assert_eq!(events[1], Event::TapDelay);
    e.settings.altgr_extra = false;
    e.change(&m, 44, true, 1, &mut |_| panic!());
    e.change(&m, 67, true, 2, &mut |_| {});
    assert_eq!(e.report().boot()[..3], [64, 0, 47]);
    e.change(&m, 67, false, 3, &mut |_| {});
    e.change(&m, 44, false, 4, &mut |event| {
        assert_ne!(event, Event::TapDelay)
    });
    e.settings.plain_ralt = false;
    e.change(&m, 44, true, 5, &mut |_| {});
    assert_eq!(e.layer, 0);
    assert_eq!(e.report().mods, 64);
}
#[test]
fn ordinary_altgr_chord_lasts_until_release() {
    let mut engine = Engine::new(SETTINGS);
    press(&mut engine, "ralt", true, 0);
    for (id, code) in [("s", 22), ("a", 4), ("o", 18), ("s", 22)] {
        assert!(
            press(&mut engine, id, true, 1)
                .iter()
                .all(|e| matches!(e, Event::Hid(_)))
        );
        assert_eq!(engine.report().boot()[..3], [64, 0, code]);
        press(&mut engine, id, false, 2);
        assert_eq!(engine.report().mods, 64);
    }
    press(&mut engine, "ralt", false, 3);
    press(&mut engine, "ralt", true, 4);
    assert!(matches!(
        press(&mut engine, "a", true, 5)[0],
        Event::Text(..)
    ));
}
#[test]
fn layers_and_releases() {
    let mut e = Engine::new(SETTINGS);
    assert!(press(&mut e, "ralt", true, 1).is_empty());
    assert_eq!(
        press(&mut e, "a", true, 2),
        [Event::Text(
            (DEFAULT.keys[1][25].code - 0x7e10) as usize,
            false
        )]
    );
    press(&mut e, "a", false, 3);
    press(&mut e, "s", true, 4);
    assert_eq!(e.report().boot()[..3], [64, 0, 22]);
    press(&mut e, "ralt", false, 5);
    press(&mut e, "s", false, 6);
    assert_eq!(e.report(), Report::default());
}
#[test]
fn nav_and_alt_mask() {
    for (mods, target, keycode) in [
        (&["lctl"][..], 0, 74),
        (&["lalt"], 1, 80),
        (&["lctl", "lalt"], 3, 43),
    ] {
        let mut e = Engine::new(SETTINGS);
        for m in mods {
            press(&mut e, m, true, 0);
        }
        let v = press(&mut e, "left", true, 1);
        if mods.contains(&"lalt") {
            assert!(matches!(v[0],Event::Hid(r) if r.boot()[2]==0x71));
        }
        assert_eq!(e.report().boot()[..3], [target, 0, keycode]);
        press(&mut e, "left", false, 2);
        for m in mods {
            press(&mut e, m, false, 3);
        }
        assert_eq!(e.report(), Report::default());
    }
}
#[test]
fn tap_hold_and_dance() {
    let mut e = Engine::new(SETTINGS);
    press(&mut e, "lgui", true, 0);
    let v = press(&mut e, "lgui", false, 100);
    assert!(matches!(v[1],Event::Hid(r) if r.boot()[..3]==[4,0,0x72]));
    assert_eq!(v[2], Event::TapDelay);
    press(&mut e, "lgui", true, 200);
    press(&mut e, "a", true, 201);
    assert_eq!(e.report().boot()[..3], [8, 0, 4]);
    let mut e = Engine::new(SETTINGS);
    press(&mut e, "paus", true, 0);
    press(&mut e, "paus", false, 20);
    let v = press(&mut e, "paus", true, 230);
    assert!(matches!(v[0],Event::Hid(r) if r.consumer==0xb5));
    assert_eq!(v[1], Event::TapDelay);
}

#[test]
fn repeated_navigation_during_one_modifier_hold() {
    // In each case keep the modifiers down while alternating directions.
    for (keys, chord, expected, codes) in [
        (&["lalt"][..], ["left", "rght"], 1, [80, 79]),
        (&["lalt", "lsft"], ["left", "rght"], 3, [80, 79]),
        (&["lctl"], ["left", "rght"], 0, [74, 77]),
        (&["lctl", "lsft"], ["left", "rght"], 2, [74, 77]),
        (&["lctl"], ["pgup", "pgdn"], 1, [74, 77]),
        (&["lctl", "lalt"], ["pgup", "pgdn"], 5, [74, 77]),
        (&[], ["home", "end"], 1, [74, 77]),
        (&["lsft"], ["home", "end"], 3, [74, 77]),
        (&["lctl", "lalt"], ["left", "rght"], 1, [43, 43]),
    ] {
        let mut e = Engine::new(SETTINGS);
        for m in keys {
            press(&mut e, m, true, 0);
        }
        for (i, d) in [0, 0, 1, 1, 0].into_iter().enumerate() {
            let out = press(&mut e, chord[d], true, 10 + i as u32 * 20);
            let shift = if keys == ["lctl", "lalt"] && chord[d] == "left" {
                2
            } else {
                0
            };
            assert_eq!(
                e.report().boot()[..3],
                [expected | shift, 0, codes[d]],
                "{keys:?} {chord:?} press {i}"
            );
            if i > 0 {
                assert!(
                    !out.iter()
                        .any(|ev| matches!(ev,Event::Hid(r) if r.boot()[2]==0x71))
                );
            }
            press(&mut e, chord[d], false, 20 + i as u32 * 20);
        }
        for m in keys {
            press(&mut e, m, false, 120);
        }
        assert_eq!(e.report(), Report::default());
    }
}

#[test]
fn suppressed_modifiers_return_for_other_keys() {
    for (m, mods) in [("lctl", 1), ("lalt", 4)] {
        let mut e = Engine::new(SETTINGS);
        press(&mut e, m, true, 0);
        press(&mut e, "left", true, 1);
        press(&mut e, "left", false, 2);
        press(&mut e, "a", true, 3);
        assert_eq!(e.report().boot()[..3], [mods, 0, 4]);
        press(&mut e, "a", false, 4);
        press(&mut e, "left", true, 5);
        press(&mut e, m, false, 6);
        press(&mut e, "left", false, 7);
        press(&mut e, "a", true, 8);
        assert_eq!(e.report().boot()[..3], [0, 0, 4]);
    }
}

#[test]
fn navigation_modifier_matrix() {
    // All Ctrl, Shift, Alt and GUI states, including shortcuts v12 passes
    // through unchanged. Each physical chord is held across twelve taps.
    for mods in 0u8..16 {
        let mut engine = Engine::new(SETTINGS);
        for (i, key) in ["lctl", "lsft", "lalt", "app"].iter().enumerate() {
            if mods & (1 << i) != 0 {
                press(&mut engine, key, true, i as u32);
            }
        }
        let physical = (mods & 7) | ((mods & 8) << 4);
        let mut now = 10;
        for (key, usage) in [
            ("left", 80),
            ("rght", 79),
            ("pgup", 75),
            ("pgdn", 78),
            ("home", 74),
            ("end", 77),
        ] {
            let edge = if matches!(usage, 80 | 75 | 74) {
                74
            } else {
                77
            };
            let (flags, code) = match usage {
                75 | 78 if mods & 1 != 0 => (physical, edge),
                74 | 77 => (physical | 1, usage),
                79 | 80 if mods & 13 == 1 => (physical & !1, edge),
                79 | 80 if mods & 13 == 4 => ((physical & !4) | 1, usage),
                79 | 80 if mods == 5 => (if usage == 80 { 3 } else { 1 }, 43),
                _ => (physical, usage),
            };
            for _ in 0..2 {
                press(&mut engine, key, true, now);
                assert_eq!(
                    engine.report().boot(),
                    [flags, 0, code, 0, 0, 0, 0, 0],
                    "{mods:04b} + {key}"
                );
                press(&mut engine, key, false, now + 1);
                now += 2;
            }
        }
        for key in ["lalt", "app", "lsft", "lctl"] {
            press(&mut engine, key, false, now);
        }
        assert_eq!(engine.report(), Report::default());
    }
}

#[test]
fn altgr_space_never_carries_right_alt() {
    let space = [0, 0, 0x2c, 0, 0, 0, 0, 0];
    let mut e = Engine::new(SETTINGS);
    press(&mut e, "ralt", true, 0);
    press(&mut e, "spc", true, 1);
    assert_eq!(e.report().boot(), space);
    press(&mut e, "spc", false, 2);
    assert_eq!(e.report(), Report::default());

    // An ordinary AltGr chord in the same hold leaves Right Alt pressed.
    press(&mut e, "s", true, 3);
    assert_eq!(e.report().boot(), [64, 0, 0x16, 0, 0, 0, 0, 0]);
    press(&mut e, "s", false, 4);
    assert_eq!(e.report().boot()[0], 64);
    let events = press(&mut e, "spc", true, 5);
    assert_eq!(events.first(), Some(&Event::Hid(Report::default())));
    for event in &events {
        if let Event::Hid(r) = event
            && r.boot()[2] == 0x2c
        {
            assert_eq!(r.mods, 0);
        }
    }
    assert_eq!(e.report().boot(), space);
    press(&mut e, "spc", false, 6);

    // The next ordinary chord holds Right Alt again, and Shift still applies.
    press(&mut e, "s", true, 7);
    assert_eq!(e.report().boot(), [64, 0, 0x16, 0, 0, 0, 0, 0]);
    press(&mut e, "s", false, 8);
    press(&mut e, "lsft", true, 9);
    press(&mut e, "spc", true, 10);
    assert_eq!(e.report().boot(), [2, 0, 0x2c, 0, 0, 0, 0, 0]);
    for id in ["spc", "lsft", "ralt"] {
        press(&mut e, id, false, 11);
    }
    assert_eq!(e.report(), Report::default());

    // Space switched back to inherited is an ordinary chord.
    let mut map = DEFAULT;
    map.keys[1][key("spc")] = keyboard_core::Binding::TRANSPARENT;
    for id in ["ralt", "spc"] {
        e.change(&map, key(id), true, 12, &mut |_| {});
    }
    assert_eq!(e.report().boot(), [64, 0, 0x2c, 0, 0, 0, 0, 0]);
}
