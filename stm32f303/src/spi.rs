//! SPI1 on PA5/6/7, mode 0, MSB first, PCLK2 / 4.
use super::{AHBENR, BSRR, Gpio, MODER, OTYPER, PUPDR, Pins, Port, Registers};

pub type Pin = Pins<1>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Timeout,
    Fault(u32),
}

pub trait Spi1 {
    fn output(&mut self, pin: Pin, high: bool);
    fn set(&mut self, pin: Pin, high: bool);
    fn start(&mut self);
    /// One active-low selection spanning both slices. Always releases CS.
    fn transfer(&mut self, cs: Pin, header: &[u8], data: &[u8]) -> Result<(), Error>;
}

const APB2RSTR: usize = 0x4002_100c;
const APB2ENR: usize = 0x4002_1018;
const SPI1: u32 = 1 << 12;
const CR1: usize = 0x4001_3000;
const CR2: usize = CR1 + 4;
const SR: usize = CR1 + 8;
const RXNE: u32 = 1;
const TXE: u32 = 2;
const BUSY: u32 = 1 << 7;
const ERRORS: u32 = 0x178; // FRE, OVR, MODF, CRCERR, UDR

// The F303 data FIFO packs multiple frames on wider accesses.
trait Data: Registers {
    fn send(&mut self, byte: u8);
    fn discard(&mut self);
}
#[cfg(all(target_arch = "arm", target_os = "none"))]
impl Data for super::hardware::Mmio {
    fn send(&mut self, byte: u8) {
        // Exclusive access is required by Hardware::take.
        unsafe { core::ptr::write_volatile((CR1 + 12) as *mut u8, byte) }
    }
    fn discard(&mut self) {
        unsafe {
            core::ptr::read_volatile((CR1 + 12) as *const u8);
        }
    }
}

fn reset(r: &mut impl Registers) {
    r.change(APB2RSTR, 0, SPI1);
    r.change(APB2RSTR, SPI1, 0);
    let master = (1 << 9) | (1 << 8) | (1 << 3) | (1 << 2); // SSM, SSI, BR=001, MSTR
    r.write(CR1, master);
    r.write(CR2, (1 << 12) | (7 << 8)); // RX threshold one byte, 8-bit data
    r.write(CR1, master | (1 << 6));
}

fn wait(r: &mut impl Registers, mask: u32, expected: u32) -> Result<(), Error> {
    for _ in 0..1024 {
        let sr = r.read(SR);
        if sr & ERRORS != 0 {
            return Err(Error::Fault(sr));
        }
        if sr & mask == expected {
            return Ok(());
        }
    }
    Err(Error::Timeout)
}

impl<R: Data> Spi1 for Gpio<R> {
    fn output(&mut self, pin: Pin, high: bool) {
        self.0.change(AHBENR, 0, 1 << (17 + pin.port as usize));
        let _ = self.0.read(AHBENR);
        let b = pin.port.base();
        let field = 1 << (2 * pin.bit(0).trailing_zeros());
        self.set(pin, high);
        self.0.change(b + OTYPER, pin.bit(0).into(), 0);
        self.0.change(b + PUPDR, field * 3, 0);
        self.0.change(b + MODER, field * 3, field);
    }
    fn set(&mut self, pin: Pin, high: bool) {
        self.0.write(
            pin.port.base() + BSRR,
            u32::from(pin.bit(0)) << if high { 0 } else { 16 },
        );
    }
    fn start(&mut self) {
        let r = &mut self.0;
        r.change(AHBENR, 0, 1 << 17);
        r.change(APB2ENR, 0, SPI1);
        let _ = r.read(APB2ENR);
        let a = Port::A.base();
        r.change(a + OTYPER, 0xe0, 0);
        r.change(a + 8, 0, 0xfc00); // high speed on PA5..7
        r.change(a + PUPDR, 0xfc00, 0);
        r.change(a + 32, 0xfff0_0000, 0x5550_0000); // AFRL
        r.change(a + MODER, 0xfc00, 0xa800);
        reset(r);
    }
    fn transfer(&mut self, cs: Pin, header: &[u8], data: &[u8]) -> Result<(), Error> {
        self.set(cs, false);
        let result = (|| {
            let r = &mut self.0;
            for &byte in header.iter().chain(data) {
                wait(r, TXE, TXE)?;
                r.send(byte);
                wait(r, RXNE, RXNE)?;
                r.discard();
            }
            wait(r, TXE | BUSY, TXE)
        })();
        self.set(cs, true);
        if result.is_err() {
            reset(&mut self.0);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::{collections::BTreeMap, vec::Vec};
    #[derive(Default)]
    struct Mock {
        regs: BTreeMap<usize, u32>,
        tx: Vec<u8>,
        rx: bool,
        cs: Vec<u32>,
        status: u32,
        stuck_rx: bool,
    }
    impl Registers for Mock {
        fn read(&mut self, a: usize) -> u32 {
            if a == SR {
                return self.status | u32::from(self.rx && !self.stuck_rx);
            }
            *self.regs.get(&a).unwrap_or(&0)
        }
        fn write(&mut self, a: usize, v: u32) {
            if a == Port::B.base() + BSRR {
                self.cs.push(v);
            }
            if a == APB2RSTR && v & SPI1 != 0 {
                self.rx = false;
            }
            self.regs.insert(a, v);
        }
    }
    impl Data for Mock {
        fn send(&mut self, b: u8) {
            assert!(!self.rx);
            self.rx = true;
            self.tx.push(b);
        }
        fn discard(&mut self) {
            assert!(self.rx);
            self.rx = false;
        }
    }
    const CS: Pin = Pin::new(Port::B, [13]);
    #[test]
    fn af5_and_mode_preserve_other_pins() {
        let mut io = Gpio(Mock::default());
        let a = Port::A.base();
        for addr in [a, a + 4, a + 8, a + 12, a + 32] {
            io.0.regs.insert(addr, u32::MAX);
        }
        io.0.regs.insert(APB2RSTR, 1);
        io.0.regs.insert(APB2ENR, 1);
        io.output(CS, true);
        io.start();
        let r = &io.0.regs;
        assert_eq!(r[&a], 0xffff_abff);
        assert_eq!(r[&(a + 4)], 0xffff_ff1f);
        assert_eq!(r[&(a + 12)], 0xffff_03ff);
        assert_eq!(r[&(a + 32)], 0x555f_ffff);
        assert_eq!(r[&AHBENR], 0x60000);
        assert_eq!(r[&APB2RSTR], 1);
        assert_eq!(r[&APB2ENR], 0x1001);
        assert_eq!(r[&CR1], 0x34c);
        assert_eq!(r[&CR2], 0x1700);
        assert_eq!(io.0.cs, [1 << 13]);
    }
    #[test]
    fn faults_release_cs_and_flush_fifo_before_retry() {
        for (sr, stuck, err) in [
            (0, false, Error::Timeout),
            (2, true, Error::Timeout),
            (0x82, false, Error::Timeout),
            (0x42, false, Error::Fault(0x42)),
        ] {
            let mut io = Gpio(Mock {
                status: sr,
                stuck_rx: stuck,
                ..Mock::default()
            });
            assert_eq!(io.transfer(CS, &[0xa2, 0], &[1]), Err(err));
            assert_eq!(io.0.cs, [1 << 29, 1 << 13]);
            assert!(!io.0.rx);
            io.0.tx.clear();
            io.0.status = TXE;
            io.0.stuck_rx = false;
            io.transfer(CS, &[0xa2, 0], &[1, 2, 3]).unwrap();
            assert_eq!(io.0.tx, [0xa2, 0, 1, 2, 3]);
            assert_eq!(io.0.cs, [1 << 29, 1 << 13, 1 << 29, 1 << 13]);
            assert!(!io.0.rx);
        }
    }
}
