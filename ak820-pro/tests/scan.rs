use ak820_pro::{
    Mode,
    board::{READ, STROBE},
    scan::{Rows, Scanner},
};
use sn32f290::{Gpio, Port, Register, Register::*, Registers};
use std::cell::RefCell;

struct Circuit {
    row: Option<usize>,
    pressed: Rows,
    panel: u32,
    charging: bool,
}

struct Sim<'a>(&'a RefCell<Circuit>);

impl Registers for Sim<'_> {
    fn read(&mut self, reg: Register) -> u32 {
        let c = self.0.borrow();
        match reg {
            Input(Port::B) => c.panel,
            Input(port) => {
                let mut high = u32::MAX;
                if let Some(row) = c.row {
                    for (col, pin) in READ.iter().enumerate() {
                        if pin.port == b'A' + port as u8 && c.pressed[row] & (1 << col) != 0 {
                            high &= !(1 << pin.bit);
                        }
                    }
                }
                high
            }
            Mode(_) | Pull(_) | PullHigh(_) => u32::MAX,
            _ => panic!("unexpected read {reg:?}"),
        }
    }
    fn write(&mut self, reg: Register, value: u32) {
        let mut c = self.0.borrow_mut();
        if let Set(port) | Clear(port) = reg {
            if port == Port::B && value == 1 << 18 {
                c.charging = reg == Set(port);
                return;
            }
            let row = STROBE
                .iter()
                .position(|p| p.port == b'A' + port as u8 && value == 1 << p.bit)
                .unwrap();
            if reg == Clear(port) {
                assert!(c.row.replace(row).is_none());
            } else if let Some(selected) = c.row.take() {
                assert_eq!(row, selected);
            }
        }
    }
}

#[test]
fn samples_every_switch_and_debounces_contacts_across_wrap() {
    let circuit = RefCell::new(Circuit {
        row: None,
        pressed: [0; 6],
        panel: u32::MAX,
        charging: false,
    });
    let mut scanner = Scanner::new(Gpio::new(Sim(&circuit)));
    assert_eq!(scanner.panel().mode, Mode::Usb);
    let keys = [0x7fff, 0x1111, 0x4444, 0x5555, 0x2222, 0x3333];
    circuit.borrow_mut().pressed = keys;
    circuit.borrow_mut().panel &= !((1 << 12) | (1 << 16));
    let mut waits = vec![];
    assert_eq!(scanner.scan(u32::MAX - 2, |us| waits.push(us)), [0; 6]);
    assert_eq!(waits, [1, 30].repeat(6));
    assert_eq!(scanner.scan(1, |_| {}), [0; 6]);
    assert_eq!(scanner.panel().mode, Mode::Usb);
    assert_eq!(scanner.scan(2, |_| {}), keys);
    assert_eq!(scanner.panel().mode, Mode::Bluetooth);
    assert!(circuit.borrow().charging);
    assert!(circuit.borrow().row.is_none());
    circuit.borrow_mut().pressed[0] = 0;
    assert_eq!(scanner.scan(3, |_| {}), keys);
    circuit.borrow_mut().pressed[0] = keys[0];
    assert_eq!(scanner.scan(6, |_| {}), keys);
    assert_eq!(scanner.scan(11, |_| {}), keys);
}
