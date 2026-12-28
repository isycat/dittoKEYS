use gmmk_pro::runtime::{Controls, Output, Poll};
use gmmk_pro_rev1::Board as Rev1;
use isycat_gmmk_pro::{COLS, DEFAULT, KEYS, Map, ORIGINAL, ROWS, SETTINGS, TIMING, keyboard, text};
use keyboard_core::{
    engine::{Engine, Event, Report},
    typing::Typing,
};

type Input = Engine<{ ROWS * COLS }>;
fn index(id: &str) -> usize {
    KEYS.iter().find(|k| k.id == id).unwrap().index
}
fn key(e: &mut Input, map: &Map, id: &str, down: bool, ms: u32) -> Vec<Event> {
    let mut events = vec![];
    e.change(map, index(id), down, ms, &mut |event| events.push(event));
    events
}

#[test]
fn repeated_chords_with_one_modifier_hold() {
    for (held, keys, want) in [
        (&["lctrl"][..], ["pgup", "pgdn"], [(1, 74), (1, 77)]),
        (&["lctrl"], ["left", "right"], [(0, 74), (0, 77)]),
        (&["lctrl", "lshift"], ["left", "right"], [(2, 74), (2, 77)]),
        (&["lalt"], ["left", "right"], [(1, 80), (1, 79)]),
        (&["lalt", "lshift"], ["left", "right"], [(3, 80), (3, 79)]),
        (&["lctrl", "lalt"], ["left", "right"], [(3, 43), (1, 43)]),
        (&["fn"], ["pgup", "end"], [(0, 74), (0, 77)]),
    ] {
        let mut e = Input::new(SETTINGS);
        for id in held {
            key(&mut e, &ORIGINAL, id, true, 0);
        }
        for (i, d) in [0, 0, 1, 1, 0].into_iter().enumerate() {
            let ms = i as u32 * 20 + 10;
            key(&mut e, &ORIGINAL, keys[d], true, ms);
            let (mods, usage) = want[d];
            assert_eq!(
                e.report().boot()[..3],
                [mods, 0, usage],
                "{held:?} {} #{i}",
                keys[d]
            );
            key(&mut e, &ORIGINAL, keys[d], false, ms + 10);
        }
        for id in held {
            key(&mut e, &ORIGINAL, id, false, 120);
        }
        assert_eq!(e.report(), Report::default());
    }
}

#[test]
fn win_tap_and_hold() {
    let mut e = Input::new(SETTINGS);
    key(&mut e, &ORIGINAL, "lgui", true, 0);
    let events = key(&mut e, &ORIGINAL, "lgui", false, 90);
    assert!(
        events
            .iter()
            .any(|ev| matches!(ev,Event::Hid(r) if r.boot()[..3]==[4,0,0x72]))
    );
    key(&mut e, &ORIGINAL, "lgui", true, 100);
    key(&mut e, &ORIGINAL, "a", true, 110);
    assert_eq!(e.report().boot()[..3], [8, 0, 4]);
}

fn digits(s: &str) -> String {
    let mut t = Typing::new(TIMING);
    t.start(s);
    let mut result = String::new();
    for ms in 0..100 {
        t.poll(ms, 1, Report::default(), |r| {
            let k = r.boot()[2];
            if k != 0 {
                assert_eq!(r.mods, 4);
                assert!((89..=98).contains(&k));
                result.push(char::from(b'0' + (k - 88) % 10));
            }
            true
        });
    }
    assert!(!t.busy());
    result
}

#[test]
fn altgr_sends_windows_numpad_reports() {
    for (id, lower, upper) in [
        ("a", "0229", "0197"),
        ("o", "0246", "0214"),
        ("e", "0228", "0196"),
        ("lbracket", "0229", "0197"),
        ("semicolon", "0246", "0214"),
        ("quote", "0228", "0196"),
        ("minus", "0151", "0150"),
    ] {
        for (shift, expected) in [(false, lower), (true, upper)] {
            let mut e = Input::new(SETTINGS);
            key(&mut e, &DEFAULT, "ralt", true, 0);
            if shift {
                key(&mut e, &DEFAULT, "lshift", true, 1);
            }
            let ev = key(&mut e, &DEFAULT, id, true, 2);
            let s = ev
                .into_iter()
                .find_map(|event| match event {
                    Event::Text(slot, shifted) => text(slot, shifted),
                    _ => None,
                })
                .unwrap();
            assert_eq!(digits(s), expected, "{id} with shift {shift}");
        }
    }
    let mut e = Input::new(SETTINGS);
    key(&mut e, &ORIGINAL, "ralt", true, 0);
    key(&mut e, &ORIGINAL, "minus", true, 1);
    assert_eq!(e.report().boot()[..3], [64, 0, 45]);
}

#[test]
fn bootloader_is_only_a_local_event() {
    for (map, id, boot) in [
        (&ORIGINAL, "esc", false),
        (&DEFAULT, "esc", true),
        (&ORIGINAL, "backslash", true),
        (&ORIGINAL, "non_us_backslash", false),
    ] {
        let mut e = Input::new(SETTINGS);
        key(&mut e, map, "fn", true, 0);
        let ev = key(&mut e, map, id, true, 1);
        assert_eq!(ev.contains(&Event::Action(0x7c00)), boot);
    }
}

#[derive(Default)]
struct Matrix {
    rows: [u32; ROWS],
    turn: Option<bool>,
}
impl Controls for Matrix {
    fn scan(&mut self, _: impl FnMut(u16)) -> [u32; ROWS] {
        self.rows
    }
    fn detent(&mut self) -> Option<bool> {
        self.turn.take()
    }
    fn reset_rotation(&mut self) {
        self.turn = None;
    }
}

fn sample<const DASH: bool>(
    app: &mut isycat_gmmk_pro::Session<Rev1, DASH>,
    ids: &[&str],
    start: u32,
    duration: u32,
) -> Vec<(Report, bool)> {
    let mut m = Matrix::default();
    for id in ids {
        let i = index(id);
        m.rows[i / COLS] |= 1 << (i % COLS);
    }
    let mut reports = vec![];
    for n in 0..duration {
        let ms = start.wrapping_add(n);
        app.scan(
            &mut m,
            |_| {},
            || (ms, ms.wrapping_mul(1000)),
            &gmmk_pro_rev1::LEDS,
        )
        .unwrap();
        let mut busy = ms % 3 == 0;
        assert!(!app.poll(
            ms,
            1,
            |r, nkro| {
                if busy {
                    return false;
                }
                busy = true;
                reports.push((r, nkro));
                true
            },
            |_| panic!("unexpected media report")
        ));
    }
    reports
}

#[test]
fn session_types_under_backpressure_then_restores_shift() {
    let mut app = isycat_gmmk_pro::Session::<Rev1, true>::default();
    sample(&mut app, &["lshift", "ralt"], 0, 20);
    let out = sample(&mut app, &["lshift", "ralt", "minus"], 20, 110);
    let digits: String = out
        .iter()
        .filter_map(|(r, _)| {
            let k = r.boot()[2];
            if k == 0 {
                return None;
            }
            assert_eq!(r.mods, 4);
            assert!((89..=98).contains(&k));
            Some(char::from(b'0' + (k - 88) % 10))
        })
        .collect();
    assert_eq!(digits, "0150");
    assert_eq!(out.last().unwrap().0.mods, 2);
    let release = sample(&mut app, &[], 130, 15);
    assert_eq!(release.last().unwrap().0, Report::default());
}

#[test]
fn fn_n_toggles_complete_bitmaps_past_boot_rollover() {
    let mut app = isycat_gmmk_pro::Session::<Rev1>::default();
    sample(&mut app, &["fn"], 0, 20);
    sample(&mut app, &["fn", "n"], 20, 20);
    assert!(app.nkro);
    sample(&mut app, &[], 40, 20);
    let keys = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut expected = Report::default();
    for (n, count) in [6, 7, 8, 7, 6, 0].into_iter().enumerate() {
        let held = &keys[..count];
        let out = sample(&mut app, held, 60 + n as u32 * 30, 30);
        expected.keys.fill(0);
        for &id in held {
            expected.add(ORIGINAL.keys[0][index(id)].code);
        }
        assert_eq!(out.last(), Some(&(expected, true)));
    }
}

#[cfg(feature = "via")]
#[test]
fn press_to_paint_is_silent_and_swallows_held_keys_past_timeout() {
    let mut app = isycat_gmmk_pro::Session::<Rev1>::default();
    let start = u32::MAX - 1000;
    for cmd in [[7, 0, 17, 3], [7, 0, 16, 1]] {
        let mut p = [0; 32];
        p[..4].copy_from_slice(&cmd);
        app.via(start, &mut p, |_| false);
        assert_eq!(p[0], 7);
    }
    let press = start.wrapping_add(59_000);
    assert!(sample(&mut app, &["a"], press, 20).is_empty());
    assert_eq!(app.lights.painted(index("a")), Some(app.lights.palette[2]));
    assert!(app.lights.painting(press + 59999));
    assert!(!app.lights.painting(press + 60000));
    assert!(sample(&mut app, &["a"], press + 60000, 20).is_empty());
    assert!(sample(&mut app, &[], press + 60020, 20).is_empty());
    let reports = sample(&mut app, &["a"], press + 60040, 20);
    assert_eq!(reports.last().unwrap().0.boot()[2], 4);
}

#[test]
fn matrix_and_encoder_share_the_selected_layer() {
    scan_turns::<Rev1>();
    scan_turns::<gmmk_pro_rev2::Board>();
}

fn scan_turns<B: gmmk_pro::Board<3>>() {
    let mut kbd = keyboard::<B, false>();
    let mut m = Matrix::default();
    let mut ms = 0;
    let mut scan = |ids: &[&str], turn: Option<bool>, wait: u32| {
        m.rows.fill(0);
        for id in ids {
            let i = index(id);
            m.rows[i / COLS] |= 1 << (i % COLS);
        }
        let mut events = vec![];
        for elapsed in 0..=wait {
            if elapsed == SETTINGS.debounce {
                m.turn = turn;
            }
            kbd.scan(&mut m, |_| {}, || (ms, ms * 1000)).unwrap();
            while kbd.poll(ms, |out| {
                events.push(out);
                true
            }) == Poll::Sent
            {}
            ms += 1;
        }
        events
    };
    for (ids, ccw, cw) in [(&[][..], 0xeau16, 0xe9u16), (&["fn"][..], 0xb6, 0xb5)] {
        for (direction, code) in [(false, ccw), (true, cw)] {
            assert_eq!(
                scan(ids, Some(direction), 15),
                [
                    Output::Consumer(code.to_le_bytes()),
                    Output::Consumer([0, 0])
                ]
            );
        }
    }
    scan(&[], None, 10);
    assert_eq!(scan(&["knob"], None, 15), [Output::Consumer([0xe2, 0])]);
    scan(&[], None, 10);
    scan(&["fn"], None, 10);
    assert!(scan(&["fn", "knob"], None, 10).is_empty());
    assert_eq!(
        scan(&["fn"], None, SETTINGS.dance_ms + 20),
        [Output::Consumer([0xcd, 0]), Output::Consumer([0, 0])]
    );
    scan(&["fn", "knob"], None, 10);
    scan(&["fn"], None, 10);
    assert_eq!(
        scan(&["fn", "knob"], None, 15),
        [Output::Consumer([0xb5, 0]), Output::Consumer([0, 0])]
    );
}
