use ak820_pro::{Dispatcher, Knob, Output, Panel, Slot, Switches, TextTiming, scan::Rows};
fn keyboard(changes: &[Rows]) -> Vec<[u8; 8]> {
    let mut d = Dispatcher::with_keymap(
        &isycat_ak820_pro::DEFAULT,
        Panel::from_port_b(!2),
        Knob::new(true, true),
        Slot::One,
        TextTiming {
            host: Default::default(),
            key_ms: 2,
            confirm_ms: 100,
            restore_ms: 500,
        },
        0,
    );
    let mut switches = Switches::default();
    let mut reports = vec![];
    for (i, &rows) in changes.iter().enumerate() {
        switches
            .update(rows, &mut d, i as u32, |code, _| {
                panic!("unhandled {code:x}")
            })
            .unwrap();
    }
    for now in 0..250 {
        d.poll(
            now,
            1,
            |out| {
                if let Output::Keyboard(r) = out {
                    reports.push(r)
                }
                true
            },
            |_| panic!("unexpected UART"),
        );
    }
    reports
}

#[test]
fn simultaneous_fn_and_pgup_uses_print_screen_until_released() {
    let held = [0, 0, 1 << 14, 0, 0, 1 << 10];
    let mut pgup = held;
    pgup[5] = 0;
    assert_eq!(
        keyboard(&[held, pgup, [0; 6]]),
        [[0, 0, 0x46, 0, 0, 0, 0, 0], [0; 8]]
    );
}

#[test]
fn repeated_alt_arrows_keep_left_alt_held() {
    let held = [0, 0, 0, 0, 0, 4];
    let mut left = held;
    left[5] |= 1 << 12;
    let mut right = held;
    right[5] |= 1 << 14;
    let frames = keyboard(&[held, left, held, right, held, left, held, [0; 6]]);
    assert_eq!(
        frames.iter().map(|r| (r[0], r[2])).collect::<Vec<_>>(),
        [
            (4, 0),
            (4, 0x50),
            (4, 0),
            (4, 0x4f),
            (4, 0),
            (4, 0x50),
            (4, 0),
            (0, 0)
        ]
    );
}

#[test]
fn simultaneous_altgr_and_a_emits_windows_alt_0229() {
    let frames = keyboard(&[[0, 0, 0, 2, 0, 1 << 9], [0; 6]]);
    assert_eq!(
        frames
            .iter()
            .filter(|r| r[2] != 0)
            .map(|r| (r[0], r[2]))
            .collect::<Vec<_>>(),
        [(4, 0x62), (4, 0x5a), (4, 0x5a), (4, 0x61)]
    );
    assert_eq!(frames.last(), Some(&[0; 8]));
}
