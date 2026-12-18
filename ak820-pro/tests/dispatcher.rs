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
    Dispatcher::new(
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
fn unsent_mute_release_survives_slider_change_and_busy_uart() {
    let mut d = wireless();
    key(&mut d, 0, 14, true, Layers::default(), 2);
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
    key(&mut d, 0, 14, true, Layers::default(), 2);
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
