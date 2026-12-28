use ak820_pro::{
    Dispatcher, Knob, Layers, MUTE, Mode, Output, Panel, QueueError, Report, Slot, State,
    TextTiming, Transmission,
};

fn panel(mode: Mode) -> Panel {
    let contacts = match mode {
        Mode::Usb => 0,
        Mode::Bluetooth => 1 << 12,
        Mode::Dongle => 1 << 13,
    };
    Panel::from_port_b(!(contacts | 2))
}

fn dispatcher(mode: Mode) -> Dispatcher {
    Dispatcher::with_keymap(
        &isycat_ak820_pro::DEFAULT,
        panel(mode),
        Knob::new(true, true),
        Slot::Two,
        TextTiming {
            host: Default::default(),
            key_ms: 2,
            confirm_ms: 100,
            restore_ms: 500,
        },
        0,
    )
}

fn rx(d: &mut Dispatcher, bytes: [u8; 3], now: u32) {
    for b in bytes {
        let _ = d.receive(b, now);
    }
}

fn tick(d: &mut Dispatcher, now: u32) -> Option<Vec<u8>> {
    let mut frame = None;
    let result = d.poll(
        now,
        0,
        |_| panic!("USB leaked"),
        |bytes| {
            assert_eq!(
                bytes[bytes.len() - 1],
                bytes[..bytes.len() - 1]
                    .iter()
                    .copied()
                    .fold(0u8, u8::wrapping_add)
            );
            frame = Some(bytes[..bytes.len() - 1].to_vec());
            true
        },
    );
    if result == Transmission::Sent {
        rx(d, [0x61, 13, 10], now);
    }
    frame
}

fn wireless() -> Dispatcher {
    let mut d = dispatcher(Mode::Bluetooth);
    assert_eq!(tick(&mut d, 0), Some(vec![0xa6, b'2']));
    rx(&mut d, [0x5b, 0x32, 0x8d], 1);
    d
}

fn key(d: &mut Dispatcher, row: u8, col: u8, down: bool, layers: Layers, now: u32) {
    assert_eq!(d.shortcut(row, col, down, layers, now), Ok(true));
}

fn function() -> Layers {
    Layers {
        function: true,
        ..Default::default()
    }
}
fn swedish() -> Layers {
    Layers {
        swedish: true,
        ..Default::default()
    }
}

#[test]
fn fn_q_short_selects_on_press_and_long_pairs_on_matching_release() {
    for duration in [999, 1000] {
        let mut d = wireless();
        key(&mut d, 2, 1, true, function(), 3);
        assert_eq!(tick(&mut d, 3), Some(vec![0xa6, b'1']));
        assert_eq!(d.status().slot, Slot::One);
        key(&mut d, 2, 1, true, function(), 500);
        assert_eq!(tick(&mut d, 500), None);
        key(&mut d, 2, 1, false, Layers::default(), 3 + duration);
        if duration == 999 {
            assert_eq!(tick(&mut d, 3 + duration), None);
            assert_eq!(d.status().state, State::Linking);
        } else {
            assert_eq!(tick(&mut d, 3 + duration), Some(vec![0xa6, 0x51]));
            assert_eq!(d.status().state, State::Pairing);
        }
    }
}

#[test]
fn ten_rapid_swedish_a_presses_while_linking_deliver_alt_0229_after_reconnect() {
    let mut d = wireless();
    rx(&mut d, [0x5b, 0x34, 0x8f], 2);
    for now in 3..13 {
        key(&mut d, 3, 1, true, swedish(), now);
        key(&mut d, 3, 1, false, Layers::default(), now);
        assert_eq!(tick(&mut d, now), None);
    }
    rx(&mut d, [0x5b, 0x32, 0x8d], 13);
    rx(&mut d, [0x5a, 1, 0x5b], 14);
    let reports: Vec<_> = (15..300).filter_map(|now| tick(&mut d, now)).collect();
    let mut expected = Vec::new();
    for _ in 0..10 {
        for k in [0, 0x62, 0, 0x5a, 0, 0x5a, 0, 0x61, 0] {
            expected.push(vec![0xa1, 4, 0, k, 0, 0, 0, 0, 0]);
        }
        expected.push(vec![0xa1, 0, 0, 0, 0, 0, 0, 0, 0]);
    }
    assert_eq!(reports, expected);
}

#[test]
fn usb_busy_switch_holds_releases_and_discards_unsent_consumer_pulse() {
    let mut d = dispatcher(Mode::Usb);
    let mut held = Report::default();
    held.add(0xe0);
    held.add(4);
    held.consumer = MUTE;
    d.report(held).unwrap();
    d.tap(0xe9).unwrap();
    let mut wired = Vec::new();
    for now in 0..2 {
        d.poll(
            now,
            1,
            |o| {
                wired.push(o);
                true
            },
            |_| panic!(),
        );
    }
    assert_eq!(
        wired,
        [Output::Keyboard(held.boot()), Output::Consumer(MUTE)]
    );
    d.set_panel(panel(Mode::Dongle));
    d.poll(
        2,
        1,
        |o| {
            assert_eq!(o, Output::Keyboard([0; 8]));
            false
        },
        |_| panic!(),
    );
    assert_eq!(d.status().mode, Mode::Usb);
    for now in 3..5 {
        d.poll(
            now,
            1,
            |o| {
                wired.push(o);
                true
            },
            |_| panic!(),
        );
    }
    assert_eq!(
        &wired[2..],
        &[Output::Keyboard([0; 8]), Output::Consumer(0)]
    );
    assert_eq!(tick(&mut d, 5), Some(vec![0xa6, b'0']));
    rx(&mut d, [0x5b, 0x32, 0x8d], 6);
    let mut extra = held;
    extra.add(5);
    d.report(extra).unwrap();
    d.report(Report::default()).unwrap();
    d.report(held).unwrap();
    let reports: Vec<_> = (7..20).filter_map(|now| tick(&mut d, now)).collect();
    assert_eq!(
        reports,
        [
            vec![0xa1, 0, 0, 5, 0, 0, 0, 0, 0],
            vec![0xa1, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0xa1, 1, 0, 4, 0, 0, 0, 0, 0],
            vec![0xa3, MUTE as u8, 0],
        ]
    );
}

#[test]
fn profile_change_waits_for_inflight_key_and_uses_physical_hold_duration() {
    let mut d = wireless();
    let mut r = Report::default();
    r.add(4);
    d.report(r).unwrap();
    assert_eq!(d.poll(2, 0, |_| panic!(), |_| true), Transmission::Sent);
    key(&mut d, 2, 1, true, function(), 3);
    assert_eq!(
        d.poll(4, 0, |_| panic!(), |_| panic!()),
        Transmission::Waiting
    );
    key(&mut d, 2, 1, false, Layers::default(), 1003);
    rx(&mut d, [0x61, 13, 10], 1004);
    assert_eq!(tick(&mut d, 1005), Some(vec![0xa1, 0, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(tick(&mut d, 1006), Some(vec![0xa6, b'1']));
    assert_eq!(tick(&mut d, 1007), Some(vec![0xa6, 0x51]));
}

#[test]
fn delayed_same_slot_selection_keeps_the_physical_pair_hold() {
    let mut d = wireless();
    rx(&mut d, [0x5b, 0x31, 0x8c], 2);
    // Fn+W selects the current slot while advertising. Both physical
    // edges arrive before the dispatcher can send its first command.
    key(&mut d, 2, 2, true, function(), 3);
    key(&mut d, 2, 2, false, Layers::default(), 1003);
    assert_eq!(tick(&mut d, 1100), Some(vec![0xa6, b'1']));
    assert_eq!(tick(&mut d, 1799), None);
    assert_eq!(tick(&mut d, 1800), Some(vec![0xa6, b'2']));
    assert_eq!(tick(&mut d, 1801), Some(vec![0xa6, 0x51]));
    assert_eq!(d.status().state, State::Pairing);
}

#[test]
fn unsent_mute_release_survives_slider_change_and_busy_uart() {
    let mut d = wireless();
    key(&mut d, 0, 14, true, function(), 2);
    assert_eq!(tick(&mut d, 2), Some(vec![0xa3, 0xe2, 0]));
    key(&mut d, 0, 14, false, Layers::default(), 3);
    assert_eq!(d.poll(3, 0, |_| panic!(), |_| false), Transmission::Busy);
    d.set_panel(panel(Mode::Usb));
    assert_eq!(tick(&mut d, 4), Some(vec![0xa3, 0, 0]));
    assert_eq!(tick(&mut d, 5), None);
    assert_eq!(d.status().mode, Mode::Usb);
}

#[test]
fn knob_backpressure_preserves_both_edges_and_restores_held_mute() {
    let mut d = wireless();
    key(&mut d, 0, 14, true, function(), 2);
    for _ in 0..15 {
        d.tap(0xea).unwrap();
    }
    d.knob(false, true).unwrap();
    assert_eq!(d.knob(false, false), Err(QueueError::Full));
    assert_eq!(tick(&mut d, 3), Some(vec![0xa3, 0xe2, 0]));
    d.knob(false, false).unwrap();
    assert_eq!(
        d.shortcut(0, 14, false, Layers::default(), 4),
        Err(QueueError::Full)
    );
    let reports: Vec<_> = (4..36).filter_map(|now| tick(&mut d, now)).collect();
    assert_eq!(reports.len(), 32);
    for pair in reports[..30].as_chunks::<2>().0 {
        assert_eq!(pair, &[vec![0xa3, 0xea, 0], vec![0xa3, 0xe2, 0]]);
    }
    assert_eq!(reports[30..], [vec![0xa3, 0xe9, 0], vec![0xa3, 0xe2, 0]]);
    key(&mut d, 0, 14, false, Layers::default(), 36);
    assert_eq!(tick(&mut d, 36), Some(vec![0xa3, 0, 0]));
}

#[test]
fn expired_release_is_recovered_before_new_input() {
    let mut d = wireless();
    d.timing().retries = 0;
    d.tap(0xe9).unwrap();
    assert_eq!(tick(&mut d, 3), Some(vec![0xa3, 0xe9, 0]));
    assert_eq!(d.poll(4, 0, |_| panic!(), |_| true), Transmission::Sent);
    assert!(matches!(
        d.poll(14, 0, |_| panic!(), |_| panic!()),
        Transmission::Expired(_)
    ));
    d.tap(0xea).unwrap();
    rx(&mut d, [0x5b, 0x33, 0x8e], 15);
    assert_eq!(tick(&mut d, 16), None);
    rx(&mut d, [0x5b, 0x32, 0x8d], 17);
    assert_eq!(tick(&mut d, 18), Some(vec![0xa3, 0, 0]));
    assert_eq!(tick(&mut d, 19), Some(vec![0xa3, 0xea, 0]));
    assert_eq!(tick(&mut d, 20), Some(vec![0xa3, 0, 0]));
}

#[test]
fn switching_mid_alt_sequence_releases_alt_without_moving_digits_to_usb() {
    let mut d = wireless();
    rx(&mut d, [0x5a, 1, 0x5b], 1);
    key(&mut d, 3, 1, true, swedish(), 2);
    let initial: Vec<_> = (2..5).filter_map(|now| tick(&mut d, now)).collect();
    assert_eq!(initial, [vec![0xa1, 4, 0, 0, 0, 0, 0, 0, 0]]);
    d.set_panel(panel(Mode::Usb));
    key(&mut d, 3, 1, false, Layers::default(), 5);
    assert_eq!(tick(&mut d, 5), Some(vec![0xa1, 0, 0, 0, 0, 0, 0, 0, 0]));
    for now in 6..25 {
        assert_eq!(tick(&mut d, now), None);
    }
    assert_eq!(d.status().mode, Mode::Usb);
}

#[test]
fn wired_swedish_text_borrows_then_restores_num_lock() {
    let mut d = dispatcher(Mode::Usb);
    key(&mut d, 3, 1, true, swedish(), 0);
    key(&mut d, 3, 1, false, Layers::default(), 1);
    let mut reports = Vec::new();
    let mut locks = 0;
    for now in 2..600 {
        d.poll(
            now,
            locks,
            |out| {
                let Output::Keyboard(k) = out else { panic!() };
                reports.push((k[0], k[2]));
                if k[2] == 0x53 {
                    locks ^= 1;
                }
                true
            },
            |_| panic!(),
        );
    }
    assert_eq!(
        reports,
        [
            (0, 0x53),
            (0, 0),
            (4, 0),
            (4, 0x62),
            (4, 0),
            (4, 0x5a),
            (4, 0),
            (4, 0x5a),
            (4, 0),
            (4, 0x61),
            (4, 0),
            (0, 0),
            (0, 0x53),
            (0, 0)
        ]
    );
    assert_eq!(locks, 0);
}

#[test]
fn unplugged_usb_cannot_block_a_new_radio_route() {
    let mut d = dispatcher(Mode::Usb);
    d.tap(0xe9).unwrap();
    d.poll(0, 0, |_| true, |_| panic!());
    d.set_panel(panel(Mode::Bluetooth));
    d.usb_detached();
    assert_eq!(tick(&mut d, 1), Some(vec![0xa6, b'2']));
    d.set_panel(panel(Mode::Dongle));
    d.set_panel(panel(Mode::Bluetooth));
    assert_eq!(tick(&mut d, 2), Some(vec![0xa6, b'2']));
}

fn press_knob(d: &mut Dispatcher, now: u32) {
    key(d, 0, 14, true, Layers::default(), now);
    key(d, 0, 14, false, Layers::default(), now.wrapping_add(1));
}

#[test]
fn windows_knob_starts_on_press_and_fires_once_even_when_held() {
    let mut d = wireless();
    assert_eq!(d.play_next_window(), 30);
    key(&mut d, 0, 14, true, Layers::default(), 10);
    key(&mut d, 0, 14, true, Layers::default(), 110);
    assert_eq!(tick(&mut d, 309), None);
    assert_eq!(tick(&mut d, 310), Some(vec![0xa3, 0xcd, 0]));
    assert_eq!(tick(&mut d, 311), Some(vec![0xa3, 0, 0]));
    key(&mut d, 0, 14, false, function(), 500);
    assert_eq!(tick(&mut d, 900), None);
}

#[test]
fn second_tap_is_immediate_next_track_and_third_starts_over() {
    let mut d = wireless();
    press_knob(&mut d, 5);
    press_knob(&mut d, 304);
    assert_eq!(tick(&mut d, 304), Some(vec![0xa3, 0xb5, 0]));
    assert_eq!(tick(&mut d, 305), Some(vec![0xa3, 0, 0]));
    press_knob(&mut d, 306);
    assert_eq!(tick(&mut d, 605), None);
    assert_eq!(tick(&mut d, 606), Some(vec![0xa3, 0xcd, 0]));
    assert_eq!(tick(&mut d, 607), Some(vec![0xa3, 0, 0]));
}

#[test]
fn via_window_limits_and_timer_wrap_on_wired_knob() {
    let mut d = dispatcher(Mode::Usb);
    assert!(d.set_play_next_window(100));
    assert!(!d.set_play_next_window(101));
    assert_eq!(d.play_next_window(), 100);
    assert!(d.set_play_next_window(10));
    assert!(!d.set_play_next_window(9));
    assert_eq!(d.play_next_window(), 10);
    press_knob(&mut d, u32::MAX - 49);
    d.poll(49, 0, |_| panic!(), |_| panic!());
    // At exactly the deadline these are two singles, even between polls.
    press_knob(&mut d, 50);
    d.poll(
        51,
        0,
        |o| {
            assert_eq!(o, Output::Consumer(0xcd));
            false
        },
        |_| panic!(),
    );
    let mut frames = Vec::new();
    for now in 52..152 {
        d.poll(
            now,
            0,
            |o| {
                frames.push(o);
                true
            },
            |_| panic!(),
        );
    }
    assert_eq!(
        frames,
        [
            Output::Consumer(0xcd),
            Output::Consumer(0),
            Output::Consumer(0xcd),
            Output::Consumer(0)
        ]
    );
}

#[test]
fn windows_fn_mac_and_mac_fn_mute_on_press_and_release_without_delay() {
    for (mac, func) in [(false, true), (true, false), (true, true)] {
        let mut d = wireless();
        if mac {
            d.set_panel(Panel::from_port_b(!(1 << 12)));
        }
        key(
            &mut d,
            0,
            14,
            true,
            Layers {
                function: func,
                ..Default::default()
            },
            4,
        );
        assert_eq!(tick(&mut d, 4), Some(vec![0xa3, 0xe2, 0]));
        d.set_panel(panel(Mode::Bluetooth));
        key(&mut d, 0, 14, false, Layers::default(), 6);
        assert_eq!(tick(&mut d, 6), Some(vec![0xa3, 0, 0]));
        assert_eq!(tick(&mut d, 900), None);
    }
}

#[test]
fn pending_knob_pulses_reserve_two_slots_and_survive_reconnection() {
    for double in [false, true] {
        let mut d = wireless();
        rx(&mut d, [0x5b, 0x33, 0x8e], 2);
        for _ in 0..16 {
            d.tap(0xe9).unwrap();
        }
        assert_eq!(
            d.shortcut(0, 14, true, Layers::default(), 3),
            Err(QueueError::Full)
        );
        rx(&mut d, [0x5b, 0x32, 0x8d], 4);
        assert_eq!(tick(&mut d, 4), Some(vec![0xa3, 0xe9, 0]));
        assert_eq!(
            d.shortcut(0, 14, true, Layers::default(), 5),
            Err(QueueError::Full)
        );
        assert_eq!(tick(&mut d, 5), Some(vec![0xa3, 0, 0]));
        rx(&mut d, [0x5b, 0x34, 0x8f], 6);
        press_knob(&mut d, 7);
        assert_eq!(d.text('a'), Err(QueueError::Full));
        if double {
            press_knob(&mut d, 9);
        }
        assert_eq!(tick(&mut d, 307), None);
        rx(&mut d, [0x5b, 0x32, 0x8d], 308);
        for now in 308..338 {
            assert_eq!(
                tick(&mut d, now),
                Some(vec![0xa3, if now % 2 == 0 { 0xe9 } else { 0 }, 0])
            );
        }
        assert_eq!(
            tick(&mut d, 338),
            Some(vec![0xa3, if double { 0xb5 } else { 0xcd }, 0])
        );
        assert_eq!(tick(&mut d, 339), Some(vec![0xa3, 0, 0]));
        assert_eq!(tick(&mut d, 340), None);
    }
}

#[test]
fn pending_single_does_not_follow_the_slider_or_a_new_profile() {
    for slider in [true, false] {
        let mut d = wireless();
        press_knob(&mut d, 4);
        if slider {
            d.set_panel(panel(Mode::Dongle));
        } else {
            key(&mut d, 2, 1, true, function(), 6);
        }
        assert_eq!(
            tick(&mut d, 6),
            Some(vec![0xa6, if slider { b'0' } else { b'1' }])
        );
        rx(&mut d, [0x5b, 0x32, 0x8d], 7);
        assert_eq!(tick(&mut d, 500), None);
    }
}
