use gmmk_pro_rev2::{
    input::Inputs,
    leds::Leds,
    runtime::{Keyboard, Output, Poll},
    *,
};
use wb32f3g71::{
    Io, Port,
    qspi::{Error, Pin, Qspi},
};

#[derive(Default)]
struct Controller {
    row: u16,
    pressed: [u16; ROWS],
    encoder: u16,
    high: u16,
    pages: Vec<(Pin, Vec<u8>)>,
}
impl Io for Controller {
    fn pull_up(&mut self, port: Port, mask: u16) {
        assert!(matches!((port, mask), (Port::A, 0x71f) | (Port::C, 0xc000)));
    }
    fn open_drain(&mut self, port: Port, mask: u16) {
        assert_eq!((port, mask), (Port::B, 0x7ff))
    }
    fn drive_low(&mut self, port: Port, mask: u16) {
        assert_eq!((port, self.row, mask.count_ones()), (Port::B, 0, 1));
        self.row = mask;
    }
    fn release(&mut self, port: Port, mask: u16) {
        assert_eq!((port, mask), (Port::B, self.row));
        self.row = 0;
    }
    fn read(&mut self, port: Port) -> u16 {
        match port {
            Port::A => !self.pressed[self.row.trailing_zeros() as usize],
            Port::C => self.encoder,
            _ => panic!(),
        }
    }
}
impl Qspi for Controller {
    fn output(&mut self, pin: Pin, high: bool) {
        if pin.port == Port::B {
            assert!(high);
            self.high |= pin.mask;
        } else {
            assert_eq!((pin, high), (Pin::new(Port::C, [13]), false))
        }
    }
    fn start(&mut self) {
        assert_eq!(
            self.high, 0x7000,
            "external flash and both LED drivers must be idle"
        )
    }
    fn set(&mut self, pin: Pin, high: bool) {
        assert_eq!((pin, high), (Pin::new(Port::C, [13]), true))
    }
    fn transfer(&mut self, cs: Pin, h: &[u8], data: &[u8]) -> Result<(), Error> {
        assert_eq!(cs.port, Port::B);
        assert!(
            matches!(cs.mask, 0x2000 | 0x4000),
            "must never select external flash"
        );
        if h == [0xa2, 0] {
            self.pages.push((cs, data.to_vec()));
        }
        Ok(())
    }
}

#[test]
fn revision_and_plate_are_distinct() {
    assert_eq!(DFU_USB_ID, (0x342d, 0xdfa0));
    assert_eq!((VID, PID), (0x320f, 0x5044));
    assert_eq!((ROWS, COLS), (11, 8));
    let iso = cfg!(feature = "iso");
    assert_eq!(KEYS.len(), 83 + usize::from(iso));
    assert_eq!(LEDS.len(), 98 + usize::from(iso));
    assert_eq!(LEDS.iter().filter(|l| l.key.is_none()).count(), 16);
    assert_eq!(KEYS.iter().any(|k| k.index == 82), !iso);
    assert_eq!(KEYS.iter().any(|k| k.index == 19), iso);
    assert_eq!(KEYS.iter().any(|k| k.index == 68), iso);
    for key in KEYS {
        assert_eq!(
            LEDS.iter().filter(|led| led.key == Some(key.index)).count(),
            usize::from(key.id != "knob")
        );
    }
    #[cfg(feature = "via")]
    assert!(VIA_DEFINITION.contains(NAME));
}

#[test]
fn every_switch_is_scannable_while_both_led_drivers_share_qspi() {
    let mut pins = Inputs::new(Controller::default(), |us| assert_eq!(us, 100));
    let mut leds = Leds::init(pins.led_bus(), |us| assert_eq!(us, 2000), 255).unwrap();
    let mut expected = [0; ROWS];
    for key in KEYS {
        let (r, c) = (key.index / COLS, key.index % COLS);
        pins.led_bus().pressed[r] |= 1 << [0, 1, 2, 3, 4, 8, 9, 10][c];
        expected[r] |= 1 << c;
        assert_eq!(pins.scan(|_| {}), expected);
    }
    let lit = frames(|_| [1, 2, 3]);
    leds.flush(pins.led_bus(), &lit).unwrap();
    leds.flush(pins.led_bus(), &lit).unwrap();
    let pages = &pins.led_bus().pages;
    assert_eq!(pages.len(), 2);
    assert_eq!(
        pages.iter().flat_map(|p| &p.1).filter(|v| **v != 0).count(),
        3 * LEDS.len()
    );
}

#[test]
fn escape_queues_a_report_and_a_full_encoder_cycle_controls_volume() {
    let mut pins = Inputs::new(Controller::default(), |_| {});
    let mut keyboard = Keyboard::default();
    let mut reports = Vec::new();
    for (ms, encoder) in [
        0, 0, 0, 0, 0, 0, 0, 0x8000, 0xc000, 0x4000, 0, 0, 0, 0, 0, 0, 0,
    ]
    .into_iter()
    .enumerate()
    {
        pins.led_bus().pressed[1] = if ms < 7 { 8 } else { 0 };
        pins.led_bus().encoder = encoder;
        let time = ms as u32;
        keyboard
            .scan(&mut pins, |_| {}, || (time, time * 1000))
            .unwrap();
        while keyboard.poll(time, |o| {
            reports.push(o);
            true
        }) == Poll::Sent
        {}
    }
    assert!(reports.contains(&Output::Keyboard([0, 0, 41, 0, 0, 0, 0, 0])));
    assert!(reports.contains(&Output::Keyboard([0; 8])));
    assert!(reports.contains(&Output::Consumer([0xe9, 0])));
    assert!(reports.contains(&Output::Consumer([0, 0])));
}
