use gmmk_pro_rev1::{
    COLS, KEYS, ROWS,
    input::Inputs,
    runtime::{Backpressure, Keyboard, Output, Poll, SETTINGS},
};
use keyboard_core::engine::{Rule, Settings};
use std::{cell::RefCell, rc::Rc};
use stm32f303::{Io, Port};

#[cfg(feature = "via")]
#[path = "storage/mod.rs"]
mod storage;

struct Switches {
    rows: [u16; ROWS],
    rotor: u16,
}
struct Board {
    switches: Rc<RefCell<Switches>>,
    active: u16,
}
impl Io for Board {
    fn pull_up(&mut self, _: Port, _: u16) {}
    fn open_drain(&mut self, _: Port, _: u16) {}
    fn drive_low(&mut self, port: Port, mask: u16) {
        assert_eq!((port, self.active), (Port::B, 0));
        self.active = mask;
    }
    fn release(&mut self, port: Port, mask: u16) {
        assert_eq!((port, mask), (Port::B, self.active));
        self.active = 0;
    }
    fn read(&mut self, port: Port) -> u16 {
        let b = self.switches.borrow();
        match port {
            Port::A => !b.rows[self.active.trailing_zeros() as usize],
            Port::C => ((b.rotor & 1) << 15) | ((b.rotor >> 1) << 14),
            Port::B => panic!("row read"),
        }
    }
}
struct Rig {
    keys: Keyboard,
    switches: Rc<RefCell<Switches>>,
    inputs: Inputs<Board>,
    time: u32,
}
fn index(id: &str) -> usize {
    KEYS.iter().find(|k| k.id == id).unwrap().index
}
fn rig() -> Rig {
    let switches = Rc::new(RefCell::new(Switches {
        rows: [0; ROWS],
        rotor: 3,
    }));
    let inputs = Inputs::new(
        Board {
            switches: switches.clone(),
            active: 0,
        },
        |_| {},
    );
    Rig {
        switches,
        inputs,
        keys: Keyboard::default(),
        time: 0,
    }
}
fn key(mods: u8, first: u8, second: u8) -> Output {
    Output::Keyboard([mods, 0, first, second, 0, 0, 0, 0])
}
fn media(usage: u8) -> Output {
    Output::Consumer([usage, 0])
}
impl Rig {
    fn set(&self, id: &str, down: bool) {
        let i = index(id);
        let pin = 1 << [0, 1, 2, 3, 4, 8, 9, 10][i % COLS];
        let row = &mut self.switches.borrow_mut().rows[i / COLS];
        if down {
            *row |= pin;
        } else {
            *row &= !pin;
        }
    }
    fn scan(&mut self, us: u32) {
        self.time = self.time.wrapping_add(us);
        self.keys
            .scan(&mut self.inputs, |_| {}, || (self.time / 1000, self.time))
            .unwrap();
    }
    fn change(&mut self, id: &str, down: bool) {
        self.set(id, down);
        self.scan(1_000);
        self.scan(5_000);
    }
    fn turn(&mut self, cw: bool) {
        for value in if cw { [2, 0, 1, 3] } else { [1, 0, 2, 3] } {
            self.switches.borrow_mut().rotor = value;
            self.scan(1_000);
        }
    }
    fn expect(&mut self, ms: u32, packet: Output) {
        assert_eq!(
            self.keys.poll(ms, |p| {
                assert_eq!(p, packet);
                true
            }),
            Poll::Sent
        );
    }
    fn idle(&mut self, ms: u32) {
        assert_eq!(
            self.keys.poll(ms, |_| panic!("unexpected packet")),
            Poll::Idle
        );
    }
    #[cfg(feature = "via")]
    fn via(&mut self, request: &[u8]) -> [u8; 32] {
        let mut packet = [0; 32];
        packet[..request.len()].copy_from_slice(request);
        self.keys.via(&mut packet);
        packet
    }
}

#[test]
fn physical_keys_debounce_wrap_and_preserve_boot_slots() {
    let mut r = rig();
    r.time = u32::MAX - 2000;
    r.set("a", true);
    r.scan(0);
    r.scan(4999);
    r.idle(0);
    r.scan(1);
    r.change("b", true);
    r.change("a", false);
    r.change("b", false);
    for (i, p) in [key(0, 4, 0), key(0, 4, 5), key(0, 0, 5), key(0, 0, 0)]
        .into_iter()
        .enumerate()
    {
        r.expect(20 + i as u32, p);
    }
    r.idle(25);
}

#[test]
fn rejected_encoder_press_and_release_are_retried_in_order() {
    let mut r = rig();
    r.turn(true);
    r.turn(false);
    for t in [10, 100] {
        assert_eq!(
            r.keys.poll(t, |p| {
                assert_eq!(p, media(0xe9));
                false
            }),
            Poll::Blocked
        );
    }
    r.expect(u32::MAX - 2, media(0xe9));
    assert_eq!(r.keys.poll(1, |_| panic!()), Poll::Waiting);
    assert_eq!(
        r.keys.poll(2, |p| {
            assert_eq!(p, media(0));
            false
        }),
        Poll::Blocked
    );
    r.expect(3, media(0));
    r.expect(4, media(0xea));
    r.expect(9, media(0));
    r.idle(9);
}

#[test]
fn fn_layer_controls_knob_and_only_notifies_bootloader_request() {
    let mut r = rig();
    r.change("knob", true);
    r.change("knob", false);
    r.change("fn", true);
    assert_eq!(r.keys.layer(), 2);
    r.turn(false);
    r.turn(true);
    r.change("knob", true);
    r.change("fn", false);
    r.change("knob", false);
    r.change("fn", true);
    r.change(
        if cfg!(feature = "iso") {
            "non_us_backslash"
        } else {
            "backslash"
        },
        true,
    );
    r.change(
        if cfg!(feature = "iso") {
            "non_us_backslash"
        } else {
            "backslash"
        },
        false,
    );
    r.change("fn", false);
    assert_eq!(r.keys.layer(), 0);
    for (i, usage) in [0xe2, 0, 0xb6, 0, 0xb5, 0, 0xcd, 0].into_iter().enumerate() {
        r.expect(100 + i as u32 * 6, media(usage));
    }
    r.expect(160, Output::Action(0x7c00));
    r.idle(161);
}

#[test]
fn remap_rules_preserve_modifier_transitions_across_repeated_left() {
    let mut r = rig();
    r.keys = Keyboard::new(
        Settings {
            groups: 1,
            hide: true,
            rules: &[Rule {
                key: 0x50,
                group: 0,
                need: 1,
                remove: 1,
                forbid: 0,
                send: 0x4a,
            }],
            ..SETTINGS
        },
        5,
    );
    r.change("lctrl", true);
    for _ in 0..2 {
        r.change("left", true);
        r.change("left", false);
    }
    r.change("lctrl", false);
    for p in [
        key(1, 0, 0),
        key(0, 0, 0),
        key(0, 0x4a, 0),
        key(0, 0, 0),
        key(0, 0x4a, 0),
        key(0, 0, 0),
    ] {
        r.expect(40, p);
    }
    r.idle(40);
}

#[test]
fn rollover_recovers_without_stranding_a_key() {
    let mut r = rig();
    for (i, id) in ["a", "b", "c", "d", "e", "f", "g"].into_iter().enumerate() {
        r.change(id, true);
        let mut packet = [0; 8];
        if i == 6 {
            packet[2..].fill(1);
        } else {
            for n in 0..=i {
                packet[2 + n] = 4 + n as u8;
            }
        }
        r.expect(r.time / 1000, Output::Keyboard(packet));
    }
    r.change("a", false);
    r.expect(50, Output::Keyboard([0, 0, 5, 6, 7, 8, 9, 10]));
    for id in ["b", "c", "d", "e", "f", "g"] {
        r.set(id, false);
    }
    r.scan(1000);
    r.scan(5000);
    for _ in 0..5 {
        assert_eq!(r.keys.poll(60, |_| true), Poll::Sent);
    }
    r.expect(60, key(0, 0, 0));
    r.idle(60);
}

#[test]
fn altgr_fallback_uses_held_modifier_until_its_release() {
    let mut r = rig();
    r.change("ralt", true);
    assert_eq!(r.keys.layer(), 1);
    r.change("a", true);
    r.change("a", false);
    r.change("ralt", false);
    for p in [key(64, 0, 0), key(64, 4, 0), key(64, 0, 0), key(0, 0, 0)] {
        r.expect(30, p);
    }
    r.idle(30);
}

#[test]
fn saturated_output_pauses_before_sampling_and_recovers() {
    let mut r = rig();
    for n in 0..33 {
        r.change("a", n % 2 == 0);
    }
    r.set("a", false);
    assert_eq!(
        r.keys.scan(&mut r.inputs, |_| panic!(), || panic!()),
        Err(Backpressure)
    );
    for n in 0..33 {
        r.expect(300 + n, key(0, if n % 2 == 0 { 4 } else { 0 }, 0));
    }
    r.change("a", false);
    r.expect(340, key(0, 0, 0));
    r.idle(341);
}

#[cfg(feature = "via")]
#[test]
fn via_edits_rebind_future_presses_and_complete_turns() {
    let mut r = rig();
    let i = index("a");
    let (row, col) = ((i / COLS) as u8, (i % COLS) as u8);
    assert_eq!(&r.via(&[1])[..3], &[1, 0, 12]);
    r.change("a", true);
    assert_eq!(r.via(&[5, 0, row, col, 0, 5])[0], 5);
    assert_eq!(&r.via(&[4, 0, row, col])[4..6], &[0, 5]);
    r.change("a", false);
    r.change("a", true);
    assert_eq!(r.via(&[0x15, 0, 0, 1, 1, 6])[0], 0x15);
    r.turn(true); // Ctrl+C while B is held.
    r.change("a", false);
    assert_eq!(r.via(&[6])[0], 6);
    r.turn(true);
    r.change("a", true);
    for (n, p) in [
        key(0, 4, 0),
        key(0, 0, 0),
        key(0, 5, 0),
        key(1, 5, 0),
        key(1, 5, 6),
        key(1, 5, 0),
        key(0, 5, 0),
        key(0, 0, 0),
        media(0xe9),
        media(0),
        key(0, 4, 0),
    ]
    .into_iter()
    .enumerate()
    {
        r.expect(100 + n as u32 * 6, p);
    }
    r.idle(170);
}

#[cfg(feature = "via")]
#[test]
fn disconnect_drops_backlog_and_preserves_live_bindings() {
    let mut r = rig();
    assert_eq!(r.via(&[0x15, 0, 0, 1, 0, 0xab])[0], 0x15);
    r.turn(true);
    r.change("fn", true);
    for level in [2, 0, 1] {
        r.switches.borrow_mut().rotor = level;
        r.scan(1000);
    }
    r.keys.disconnect(&mut r.inputs);
    r.set("fn", false);
    assert_eq!(r.keys.layer(), 0);
    r.idle(20);
    r.switches.borrow_mut().rotor = 3;
    r.scan(1000);
    r.idle(21);
    r.turn(true);
    r.expect(30, media(0xb5));
    r.expect(35, media(0));
    r.idle(40);
}

#[cfg(feature = "via")]
#[test]
fn invalid_bulk_or_rotary_writes_change_nothing() {
    let mut r = rig();
    assert_eq!(r.via(&[0x15, 0, 0, 1, 0x7c, 0])[0], 255);
    assert_eq!(&r.via(&[0x14, 0, 0, 1])[4..6], &[0, 0xa9]);
    let original = r.via(&[0x12, 0, 2, 4]);
    assert_eq!(r.via(&[0x13, 0, 3, 3, 4, 0x52, 0x3f])[0], 255);
    assert_eq!(r.via(&[0x12, 0, 2, 4]), original);
    assert_eq!(r.via(&[0x13, 0, 3, 1, 4])[0], 0x13);
    r.change("knob", true);
    r.expect(10, key(0, 4, 0));
}
