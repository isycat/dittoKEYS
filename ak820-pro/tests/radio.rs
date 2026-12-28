use ak820_pro::{
    Button, Knob, MUTE, Mode, Panel, Platform, QueueError, Radio, Slot, State, Transmission, Turn,
};

const ACK: [u8; 3] = [0x61, 13, 10];

fn rx(r: &mut Radio, now: u32, bytes: &[u8]) -> usize {
    let mut replies = 0;
    for &byte in bytes {
        if let Some(reply) = r.receive(byte, now) {
            assert_eq!(reply, ACK);
            replies += 1;
        }
    }
    replies
}

fn send(r: &mut Radio, now: u32, expected: &[u8]) {
    assert_eq!(
        r.poll(now, |bytes| {
            assert_eq!(bytes, expected);
            true
        }),
        Transmission::Sent
    );
}

fn deliver(r: &mut Radio, now: u32, expected: &[u8]) {
    send(r, now, expected);
    assert_eq!(rx(r, now, &ACK), 0);
}

fn bluetooth(now: u32) -> Radio {
    let mut r = Radio::new(Slot::One, now);
    r.mode(Mode::Bluetooth, now);
    deliver(&mut r, now, &[0xa6, 0x31, 0xd7]);
    r
}

#[test]
fn restored_slot_uses_the_ch582f_profile_byte_on_cold_boot() {
    for saved in 0..=u8::MAX {
        let expected = match saved {
            0x31..=0x33 => saved,
            _ => 0x31,
        };
        let mut r = Radio::new(Slot::from_profile(saved), 0);
        r.mode(Mode::Bluetooth, 0);
        deliver(&mut r, 1, &[0xa6, expected, 0xa6 + expected]);
        r.mode(Mode::Dongle, 2);
        assert_eq!(r.status().slot.profile(), expected);
    }
}

#[test]
fn both_slider_contacts_are_sampled_together_and_slot_survives_usb() {
    let mut r = Radio::new(Slot::Three, 0);
    let bt = 1 << 12;
    let dongle = 1 << 13;
    r.mode(Panel::from_port_b(!bt).mode, 0);
    deliver(&mut r, 1, &[0xa6, 0x33, 0xd9]);
    rx(&mut r, 2, &[0x5b, 0x32, 0x8d]);
    r.mode(Panel::from_port_b(!(bt | dongle)).mode, 3);
    assert_eq!(r.status().state, State::Connected);
    assert_eq!(r.poll(3, |_| panic!()), Transmission::Idle);
    r.consumer_tap(MUTE).unwrap();
    r.mode(Panel::from_port_b(!dongle).mode, 4);
    deliver(&mut r, 5, &[0xa6, 0x30, 0xd6]);
    assert_eq!(r.poll(6, |_| panic!()), Transmission::Idle);
    r.mode(Panel::from_port_b(u32::MAX).mode, 7);
    assert_eq!(r.consumer_tap(MUTE), Err(QueueError::Usb));
    r.mode(Panel::from_port_b(!bt).mode, 8);
    deliver(&mut r, 9, &[0xa6, 0x33, 0xd9]);
}

#[test]
fn charging_indicator_tracks_pins_not_battery_or_platform() {
    let mut r = Radio::new(Slot::Two, 0);
    deliver(&mut r, 5000, &[0xa6, 0x53, 0xf9]);
    assert_eq!(rx(&mut r, 5001, &[0x5c, 77, 0xa9]), 1);
    for (chrg, standby, charging) in [(0, 0, false), (0, 1, true), (1, 0, false), (1, 1, false)] {
        let pins = (chrg << 16) | (standby << 17) | (3 << 12);
        for (switch, platform) in [(0, Platform::Windows), (2, Platform::Mac)] {
            let panel = Panel::from_port_b(pins | switch);
            assert_eq!(
                panel,
                Panel {
                    mode: Mode::Usb,
                    platform,
                    charging
                }
            );
            r.mode(panel.mode, 5002);
            assert_eq!(r.status().battery_percent, Some(77));
        }
    }
}

#[test]
fn two_edges_per_detent_emit_volume_and_release_during_reconnect() {
    let mut r = bluetooth(0);
    let mut k = Knob::new(true, true);
    for (a, b) in [(true, true), (false, true), (true, true), (false, true)] {
        assert_eq!(k.sample(a, b), None);
    }
    for (i, (a, b, turn)) in [
        (false, false, Some(Turn::Clockwise)),
        (true, false, None),
        (true, true, Some(Turn::Clockwise)),
        (true, false, None),
        (false, false, Some(Turn::Counterclockwise)),
        (true, true, None), // two bits changed simultaneously
    ]
    .into_iter()
    .enumerate()
    {
        let step = k.sample(a, b);
        assert_eq!(step, turn);
        if let Some(step) = step {
            r.consumer_tap(step.default_usage()).unwrap();
            let expected = match turn.unwrap() {
                Turn::Clockwise => [0xa3, 0xe9, 0, 0x8c],
                Turn::Counterclockwise => [0xa3, 0xea, 0, 0x8d],
            };
            deliver(&mut r, i as u32 * 2, &expected);
            deliver(&mut r, i as u32 * 2 + 1, &[0xa3, 0, 0, 0xa3]);
        }
    }
}

#[test]
fn skipped_knob_edge_discards_only_partial_travel() {
    let mut knob = Knob::new(true, true);
    assert_eq!(knob.sample(false, true), None);
    assert_eq!(knob.sample(true, false), None);
    assert_eq!(knob.sample(true, true), None);
    assert_eq!(knob.sample(true, true), None);
    assert_eq!(knob.sample(false, true), Some(Turn::Clockwise));
}

#[test]
fn no_partial_knob_tap_when_only_one_queue_slot_remains() {
    let mut r = bluetooth(0);
    for _ in 0..22 {
        r.consumer(0).unwrap();
    }
    assert_eq!(r.consumer_tap(MUTE), Err(QueueError::Full));
    deliver(&mut r, 1, &[0xa3, 0, 0, 0xa3]);
    r.consumer_tap(MUTE).unwrap();
    for i in 2..=22 {
        deliver(&mut r, i, &[0xa3, 0, 0, 0xa3]);
    }
    deliver(&mut r, 23, &[0xa3, 0xe2, 0, 0x85]);
    deliver(&mut r, 24, &[0xa3, 0, 0, 0xa3]);
    assert_eq!(r.poll(25, |_| panic!()), Transmission::Idle);
}

#[test]
fn keyboard_and_consumer_taps_include_release_while_linking() {
    let mut r = bluetooth(0);
    assert_eq!(r.status().state, State::Linking);
    r.keyboard(0x82, [4, 5, 6, 7, 8, 9]).unwrap();
    r.keyboard(0, [0; 6]).unwrap();
    r.consumer(0x0223).unwrap();
    r.consumer(0).unwrap();
    deliver(&mut r, 1, &[0xa1, 0x82, 0, 4, 5, 6, 7, 8, 9, 0x4a]);
    deliver(&mut r, 2, &[0xa1, 0, 0, 0, 0, 0, 0, 0, 0, 0xa1]);
    deliver(&mut r, 3, &[0xa3, 0x23, 2, 0xc8]);
    deliver(&mut r, 4, &[0xa3, 0, 0, 0xa3]);
    assert_eq!(r.poll(5, |_| panic!()), Transmission::Idle);
}

#[test]
fn slots_and_long_release_pair_current_slot_only() {
    let mut r = bluetooth(0);
    for (i, slot) in [Slot::Three, Slot::Two, Slot::One].into_iter().enumerate() {
        let t = i as u32 * 1100;
        let key = Button::Select(slot);
        r.button(key, true, t).unwrap();
        deliver(&mut r, t, &[0xa6, 0x30 + slot as u8, 0xd6 + slot as u8]);
        r.button(key, false, t + 999).unwrap();
        assert_eq!(r.poll(t + 999, |_| panic!()), Transmission::Idle);
        assert_eq!(rx(&mut r, t + 999, &[0x5b, 0x32, 0x8d]), 1);
        assert_eq!(r.status().state, State::Connected);
        assert_eq!(r.status().slot, slot);
    }
    r.button(Button::Select(Slot::Three), true, 3300).unwrap();
    deliver(&mut r, 3300, &[0xa6, 0x33, 0xd9]);
    r.button(Button::Select(Slot::Two), false, 4300).unwrap();
    assert_eq!(r.poll(4300, |_| panic!()), Transmission::Idle);
    r.button(Button::Select(Slot::Three), false, 4300).unwrap();
    deliver(&mut r, 4300, &[0xa6, 0x51, 0xf7]);
    assert_eq!(r.poll(4699, |_| panic!()), Transmission::Idle);
    deliver(&mut r, 4700, &[0xa6, 0x51, 0xf7]);
    assert_eq!(rx(&mut r, 4701, &[0x5b, 0x31, 0x8c]), 1);
    assert_eq!(r.status().state, State::Pairing);
    deliver(&mut r, 5100, &[0xa6, 0x53, 0xf9]);
    assert_eq!(r.poll(5101, |_| panic!()), Transmission::Idle);
}

#[test]
fn partial_corrupt_and_back_to_back_frames() {
    let mut r = bluetooth(0);
    assert_eq!(
        rx(&mut r, 20, &[0x01, 0x5b, 0x32, 0x8c, 0x5c, 80, 0xac, 0x5b]),
        1
    );
    assert_eq!(r.status().battery_percent, Some(80));
    assert_eq!(r.status().state, State::Linking);
    assert_eq!(rx(&mut r, 21, &[0x32, 0x8d, 0x5a, 2, 0x5c]), 1);
    assert_eq!(r.status().host_leds, 2);
    // The consumed LED checksum must not start a spurious battery frame.
    assert_eq!(
        rx(&mut r, 22, &[100, 0xc0, 0x5c, 101, 0xc1, 0x5a, 32, 0x7a]),
        1
    );
    assert_eq!(r.status().battery_percent, Some(80));
    assert_eq!(r.status().host_leds, 2);
    assert_eq!(rx(&mut r, 23, &[0x5b, 0x23, 0x7e]), 1);
    assert_eq!(r.status().state, State::Connected);
    for (code, state) in [
        (0x36, State::Rejected),
        (0x34, State::Linking),
        (0x33, State::Linking),
    ] {
        assert_eq!(rx(&mut r, 24, &[0x5b, code, 0x5b + code]), 1);
        assert_eq!(r.status().state, state);
        assert_eq!(r.status().host_leds, 0);
    }
    assert_eq!(rx(&mut r, 3023, &[0x5a, 1, 0x5b]), 0);
    assert_eq!(r.status().state, State::Linking);
    assert_eq!(rx(&mut r, 3024, &[0x5a, 1, 0x5b]), 0);
    assert_eq!(r.status().state, State::Connected);
    assert_eq!(r.status().host_leds, 1);
}

#[test]
fn startup_retry_stops_on_ack_and_timer_wraps() {
    let start = u32::MAX - 15;
    let mut r = Radio::new(Slot::Two, start);
    r.mode(Mode::Bluetooth, start);
    let select = [0xa6, 0x32, 0xd8];
    assert_eq!(r.poll(start, |_| false), Transmission::Busy);
    send(&mut r, start, &select);
    for retry in 1..=8 {
        let now = start.wrapping_add(retry * 10);
        assert_eq!(r.poll(now - 1, |_| panic!()), Transmission::Waiting);
        send(&mut r, now, &select);
    }
    let Transmission::Expired(frame) = r.poll(74, |_| panic!()) else {
        panic!()
    };
    assert_eq!(frame.bytes(), select);
    assert_eq!(r.poll(483, |_| panic!()), Transmission::Idle);
    deliver(&mut r, 484, &select);
    assert_eq!(r.poll(984, |_| panic!()), Transmission::Idle);
    assert_eq!(r.status().state, State::Linking);
}

#[test]
fn advertising_reselect_and_usb_do_not_replay_typed_data() {
    let mut r = bluetooth(0);
    rx(&mut r, 1, &[0x5b, 0x31, 0x8c]);
    let key = Button::Select(Slot::One);
    r.button(key, true, 2).unwrap();
    deliver(&mut r, 2, &[0xa6, 0x32, 0xd8]);
    assert_eq!(
        r.keyboard(0, [4, 0, 0, 0, 0, 0]),
        Err(QueueError::Switching)
    );
    rx(&mut r, 3, &[0x5b, 0x32, 0x8d]);
    assert_eq!(r.status().state, State::Linking);
    r.button(key, false, 101).unwrap();
    assert_eq!(r.poll(701, |_| panic!()), Transmission::Idle);
    deliver(&mut r, 702, &[0xa6, 0x31, 0xd7]);
    r.keyboard(0, [4, 0, 0, 0, 0, 0]).unwrap();
    r.button(Button::Pair, true, 703).unwrap();
    r.mode(Mode::Usb, 704);
    r.button(Button::Pair, false, 1800).unwrap();
    assert_eq!(rx(&mut r, 1801, &[0x5b, 0x32, 0x8d]), 1);
    assert_eq!(r.status().state, State::Idle);
    assert_eq!(r.keyboard(0, [0; 6]), Err(QueueError::Usb));
    assert_eq!(r.consumer(0xe9), Err(QueueError::Usb));
    assert_eq!(r.poll(1801, |_| panic!()), Transmission::Idle);
    r.mode(Mode::Dongle, 1802);
    r.button(Button::Select(Slot::Three), true, 1803).unwrap();
    deliver(&mut r, 1804, &[0xa6, 0x30, 0xd6]);
    r.mode(Mode::Bluetooth, 1805);
    deliver(&mut r, 1806, &[0xa6, 0x31, 0xd7]);
}

#[test]
fn same_slot_wait_begins_when_the_temporary_profile_reaches_uart() {
    let start = u32::MAX - 1000;
    let mut r = bluetooth(start);
    rx(&mut r, start + 1, &[0x5b, 0x31, 0x8c]);
    let key = Button::Select(Slot::One);
    r.button(key, true, start + 2).unwrap();
    assert_eq!(r.poll(start + 2, |_| false), Transmission::Busy);
    r.button(key, false, start + 10).unwrap();
    // Busy for longer than the entire interval. The temporary profile
    // must still go out first, then remain selected across timer wrap.
    let sent = start + 800;
    send(&mut r, sent, &[0xa6, 0x32, 0xd8]);
    deliver(&mut r, sent + 10, &[0xa6, 0x32, 0xd8]);
    rx(&mut r, sent + 11, &[0x5b, 0x32, 0x8d]);
    assert_eq!(r.status().state, State::Linking);
    assert_eq!(
        r.poll(sent.wrapping_add(699), |_| panic!()),
        Transmission::Idle
    );
    assert_eq!(r.consumer(0xe9), Err(QueueError::Switching));
    deliver(&mut r, sent.wrapping_add(700), &[0xa6, 0x31, 0xd7]);
}

#[test]
fn backpressure_never_silently_drops_the_release() {
    let mut r = bluetooth(0);
    for n in 1..=23 {
        r.consumer(n).unwrap();
    }
    assert_eq!(r.consumer(0), Err(QueueError::Full));
    rx(&mut r, 1, &ACK); // no frame sent yet
    assert_eq!(r.consumer(0), Err(QueueError::Full));
    deliver(&mut r, 2, &[0xa3, 1, 0, 0xa4]);
    r.consumer(0).unwrap();
    for n in 2..=23 {
        deliver(&mut r, n as u32 + 1, &[0xa3, n, 0, 0xa3 + n]);
    }
    deliver(&mut r, 25, &[0xa3, 0, 0, 0xa3]);
}

#[test]
fn ten_alt_codes_straddling_reconnect_retain_all_one_hundred_reports() {
    // Owner's reconnect case from FLASHING.md. Generate the same Alt+0229
    // key sequence as the keyboard, without relying on a host OS or Num Lock.
    let mut r = bluetooth(0);
    rx(&mut r, 1, &[0x5b, 0x34, 0x8f]);
    let mut reports = Vec::new();
    for _ in 0..10 {
        reports.push((4, 0));
        for digit in [0x62, 0x5a, 0x5a, 0x61] {
            reports.push((4, digit));
            reports.push((4, 0));
        }
        reports.push((0, 0));
    }
    let mut queued = 0;
    for (i, &(mods, key)) in reports.iter().enumerate() {
        while let Some(&(m, k)) = reports.get(queued) {
            match r.keyboard(m, [k, 0, 0, 0, 0, 0]) {
                Ok(()) => queued += 1,
                Err(QueueError::Full) => break,
                _ => panic!("unexpected mode change"),
            }
        }
        let now = 2 + i as u32 * 2;
        if i == 3 {
            assert_eq!(rx(&mut r, now, &[0x5b, 0x32, 0x8d]), 1);
        }
        let checksum = 0xa1u8.wrapping_add(mods).wrapping_add(key);
        deliver(&mut r, now, &[0xa1, mods, 0, key, 0, 0, 0, 0, 0, checksum]);
    }
    assert_eq!(queued, 100);
    assert_eq!(r.status().state, State::Connected);
    assert_eq!(r.poll(202, |_| panic!()), Transmission::Idle);
}

#[test]
fn pairing_attempts_stop_at_configured_limit_even_without_status() {
    let mut r = bluetooth(0);
    r.timing.pair_hold_ms = 700;
    r.timing.pair_retries = 2;
    r.button(Button::Pair, true, 10).unwrap();
    r.button(Button::Pair, false, 710).unwrap();
    for now in [710, 1110, 1510] {
        deliver(&mut r, now, &[0xa6, 0x51, 0xf7]);
    }
    assert_eq!(r.poll(1910, |_| panic!()), Transmission::Idle);
}
