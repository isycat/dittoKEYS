use ak820_pro::{Button, Mode, QueueError, Radio, Slot, State, Transmission};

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
