//! WestBerry QSPI in single-lane, eight-bit, full-duplex SPI mode 0.
use super::{APB1RSTR, Gpio, Io, Mode, Pins, Port, Registers, configure, enable};

pub type Pin = Pins<1>;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Timeout,
}

pub trait Qspi {
    fn output(&mut self, pin: Pin, high: bool);
    fn set(&mut self, pin: Pin, high: bool);
    fn start(&mut self);
    /// One active-low selection spanning both slices. Always releases CS.
    fn transfer(&mut self, cs: Pin, header: &[u8], data: &[u8]) -> Result<(), Error>;
}

const CLOCK: u32 = 1 << 12;
const CR0: usize = 0x4000_3000;
const SPIENR: usize = CR0 + 8;
const SER: usize = CR0 + 0x10;
const BAUDR: usize = CR0 + 0x14;
const SR: usize = CR0 + 0x28;
const IER: usize = CR0 + 0x2c;
const ICR: usize = CR0 + 0x48;
const DR: usize = CR0 + 0x60;
const BUSY: u32 = 1;
const TFE: u32 = 4;
const RFNE: u32 = 8;

fn reset(reg: &mut impl Registers) {
    reg.change(APB1RSTR, 0, CLOCK);
    reg.change(APB1RSTR, CLOCK, 0);
    let _ = reg.read(APB1RSTR);
    reg.write(CR0, 7);
    // QMK's WB32 port scales the AW20216S divisor by four.
    reg.write(BAUDR, 4 << 2);
    reg.write(SER, 1);
    reg.write(IER, 0);
    let _ = reg.read(ICR);
    reg.write(SPIENR, 1);
}

fn wait(reg: &mut impl Registers, mask: u32, value: u32) -> Result<(), Error> {
    for _ in 0..4096 {
        if reg.read(SR) & mask == value {
            return Ok(());
        }
    }
    Err(Error::Timeout)
}
fn send(reg: &mut impl Registers, header: &[u8], data: &[u8]) -> Result<(), Error> {
    for &byte in header.iter().chain(data) {
        wait(reg, TFE, TFE)?;
        reg.write(DR, u32::from(byte));
        wait(reg, RFNE, RFNE)?;
        let _ = reg.read(DR);
    }
    wait(reg, BUSY | TFE, TFE)
}

impl<R: Registers> Qspi for Gpio<R> {
    fn output(&mut self, pin: Pin, high: bool) {
        configure(&mut self.0, pin.port, pin.mask, Mode::PushPull(high))
    }
    fn set(&mut self, pin: Pin, high: bool) {
        if high {
            self.release(pin.port, pin.mask)
        } else {
            self.drive_low(pin.port, pin.mask)
        }
    }
    fn start(&mut self) {
        enable(&mut self.0, CLOCK);
        reset(&mut self.0);
        configure(&mut self.0, Port::A, 1 << 5, Mode::Qspi { clock: true });
        configure(
            &mut self.0,
            Port::A,
            (1 << 6) | (1 << 7),
            Mode::Qspi { clock: false },
        );
    }
    fn transfer(&mut self, cs: Pin, header: &[u8], data: &[u8]) -> Result<(), Error> {
        self.set(cs, false);
        let result = send(&mut self.0, header, data);
        self.set(cs, true);
        if result.is_err() {
            // Recover only after deselection. No stale receive byte or
            // queued TX data can become the next transaction's prefix.
            reset(&mut self.0);
        }
        result
    }
}
