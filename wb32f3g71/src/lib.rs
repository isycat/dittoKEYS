//! GPIO ports A–C on WB32F3G71. Each sample reads the whole port once.
#![cfg_attr(not(feature = "build"), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(feature = "build")]
mod build;
#[cfg(feature = "build")]
pub use build::generate_inputs;
#[cfg(all(feature = "usb", target_arch = "arm", target_os = "none"))]
pub mod bootloader;
pub mod qspi;
#[cfg(all(feature = "usb", target_arch = "arm", target_os = "none"))]
pub mod startup;
#[cfg(all(feature = "usb", target_arch = "arm", target_os = "none"))]
mod usb;
/// WB32 DFU bootloader VID/PID shared across boards. Never use as board identity.
pub const DFU_USB_ID: (u16, u16) = (0x342d, 0xdfa0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Port {
    A,
    B,
    C,
}

/// A group of pins on the same GPIO port, in board order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Pins<const N: usize> {
    pub port: Port,
    bits: [u16; N],
    pub mask: u16,
}

impl<const N: usize> Pins<N> {
    pub const fn new(port: Port, numbers: [u8; N]) -> Self {
        assert!(N > 0 && N <= 16);
        let mut bits = [0; N];
        let mut mask = 0;
        let mut i = 0;
        while i < N {
            assert!(numbers[i] < 16);
            let bit = 1 << numbers[i];
            assert!(mask & bit == 0);
            mask |= bit;
            bits[i] = bit;
            i += 1;
        }
        Self { port, bits, mask }
    }

    pub fn bit(self, i: usize) -> u16 {
        self.bits[i]
    }

    pub fn levels(&self, port: u16) -> u16 {
        let mut result = 0;
        for (i, bit) in self.bits.iter().enumerate() {
            result |= u16::from(port & bit != 0) << i;
        }
        result
    }
}

pub trait Io {
    fn pull_up(&mut self, port: Port, mask: u16);
    fn open_drain(&mut self, port: Port, mask: u16);
    fn drive_low(&mut self, port: Port, mask: u16);
    fn release(&mut self, port: Port, mask: u16);
    fn read(&mut self, port: Port) -> u16;
}

// WestBerry WB32F3G71xx GPIO_TypeDef and RCC_TypeDef.
const APB1ENR: usize = 0x4001_0c48;
const APB1RSTR: usize = 0x4001_0c90;
const IDR: usize = 0x10;
const BSRR: usize = 0x18;
impl Port {
    const fn base(self) -> usize {
        0x4000_0000 + (self as usize) * 0x400
    }
}
pub struct Gpio<R>(R);
trait Registers {
    fn read(&mut self, address: usize) -> u32;
    fn write(&mut self, address: usize, value: u32);
    fn change(&mut self, address: usize, clear: u32, set: u32) {
        let old = self.read(address);
        self.write(address, (old & !clear) | set);
    }
}

#[cfg(all(target_arch = "arm", target_os = "none"))]
mod hardware {
    use super::*;
    pub struct Mmio(());
    impl Gpio<Mmio> {
        /// # Safety
        /// Run only on a WB32F3G71. The caller must exclusively own GPIO A–C,
        /// RCC APB1ENR and APB1RSTR, the selected pins and QSPI if used.
        pub unsafe fn take() -> Self {
            Gpio(Mmio(()))
        }
    }
    impl Registers for Mmio {
        fn read(&mut self, address: usize) -> u32 {
            // Only the private peripheral implementations supply addresses.
            unsafe { core::ptr::read_volatile(address as *const u32) }
        }
        fn write(&mut self, address: usize, value: u32) {
            unsafe { core::ptr::write_volatile(address as *mut u32, value) }
        }
    }
}
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub type Hardware = Gpio<hardware::Mmio>;

fn enable(reg: &mut impl Registers, bits: u32) {
    reg.change(APB1ENR, 0, bits);
    let _ = reg.read(APB1ENR);
}

enum Mode {
    PullUp,
    OpenDrain,
    PushPull(bool),
    Qspi { clock: bool },
}
fn configure(reg: &mut impl Registers, port: Port, mask: u16, mode: Mode) {
    enable(reg, 1 << (5 + port as usize));
    let base = port.base();
    let (function, open, pull, af, current, initial) = match mode {
        Mode::PullUp => (0, 0, 1, 0, 0, None),
        Mode::OpenDrain => (1, u32::MAX, 0, 0, 0, Some(true)),
        Mode::PushPull(high) => (1, 0, 0, 0, 0, Some(high)),
        Mode::Qspi { clock } => (2, 0, 0, 5, if clock { 3 } else { 0 }, None),
    };
    if let Some(high) = initial {
        reg.write(base + BSRR, u32::from(mask) << if high { 0 } else { 16 });
    }
    // CFGMSK blocks writes for pins outside this group. Configure the
    // output latch and electrical characteristics before switching mode.
    let pair = 0x5555_5555;
    reg.write(base + 0x30, !u32::from(mask));
    reg.write(base + 4, open);
    reg.write(base + 8, 0);
    reg.write(base + 0xc, pull * pair);
    reg.write(base + 0x2c, current * pair);
    reg.write(base + 0x20, af * 0x1111_1111);
    reg.write(base + 0x24, af * 0x1111_1111);
    reg.write(base, function * pair);
}
impl<R: Registers> Io for Gpio<R> {
    fn pull_up(&mut self, port: Port, mask: u16) {
        configure(&mut self.0, port, mask, Mode::PullUp);
    }
    fn open_drain(&mut self, port: Port, mask: u16) {
        configure(&mut self.0, port, mask, Mode::OpenDrain);
    }
    fn drive_low(&mut self, port: Port, mask: u16) {
        self.0.write(port.base() + BSRR, u32::from(mask) << 16);
    }
    fn release(&mut self, port: Port, mask: u16) {
        self.0.write(port.base() + BSRR, mask.into());
    }
    fn read(&mut self, port: Port) -> u16 {
        self.0.read(port.base() + IDR) as u16
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::qspi::Qspi;
    extern crate std;
    use std::{collections::BTreeMap, vec::Vec};

    #[derive(Default)]
    struct Mock {
        regs: BTreeMap<usize, u32>,
        writes: Vec<(usize, u32)>,
        rx_reads: usize,
        stall: bool,
    }
    impl Registers for Mock {
        fn read(&mut self, addr: usize) -> u32 {
            match addr {
                0x4000_3028 if !self.stall => 4 | 8,
                0x4000_3060 => {
                    self.rx_reads += 1;
                    0
                }
                _ => self.regs.get(&addr).copied().unwrap_or_default(),
            }
        }
        fn write(&mut self, addr: usize, value: u32) {
            self.writes.push((addr, value));
            self.regs.insert(addr, value);
        }
    }
    #[test]
    fn port_mask_precedes_configuration_and_rows_start_high() {
        let mut gpio = Gpio(Mock::default());
        gpio.pull_up(Port::A, 0x71f);
        gpio.open_drain(Port::B, 0x7ff);
        gpio.pull_up(Port::C, 0xc000);
        let regs = &gpio.0.regs;
        assert_eq!(regs[&0x4001_0c48], 0xe0);
        assert_eq!(regs[&0x4000_0030], !0x71fu32);
        assert_eq!(regs[&0x4000_000c], 0x5555_5555);
        assert_eq!(regs[&0x4000_0830], !0xc000u32);
        assert_eq!(regs[&0x4000_0404], u32::MAX);
        let index = |addr| gpio.0.writes.iter().position(|v| v.0 == addr).unwrap();
        assert!(index(0x4000_0418) < index(0x4000_0400));
        assert!(index(0x4000_0430) < index(0x4000_0404));
        gpio.drive_low(Port::B, 4);
        assert_eq!(gpio.0.regs[&0x4000_0418], 4 << 16);
        gpio.0.regs.insert(0x4000_0010, 0x71f);
        assert_eq!(gpio.read(Port::A), 0x71f);
        gpio.release(Port::B, 4);
        assert_eq!(gpio.0.regs[&0x4000_0418], 4);
    }
    #[test]
    fn qspi_drains_each_byte_and_releases_cs_even_on_timeout() {
        let mut gpio = Gpio(Mock::default());
        let cs = Pins::new(Port::B, [13]);
        gpio.output(cs, true);
        gpio.start();
        assert_eq!(gpio.0.regs[&0x4000_3000], 7);
        assert_eq!(gpio.0.regs[&0x4000_3014], 16);
        assert_eq!(gpio.0.regs[&0x4000_0020], 0x5555_5555);
        assert_eq!(gpio.0.regs[&0x4000_3008], 1);
        gpio.0.writes.clear();
        gpio.transfer(cs, &[0xa2, 0], &[7, 9]).unwrap();
        assert_eq!(gpio.0.rx_reads, 4);
        assert_eq!(
            gpio.0.writes,
            [
                (0x4000_0418, 1 << 29),
                (0x4000_3060, 0xa2),
                (0x4000_3060, 0),
                (0x4000_3060, 7),
                (0x4000_3060, 9),
                (0x4000_0418, 1 << 13)
            ]
        );
        gpio.0.writes.clear();
        gpio.0.stall = true;
        assert_eq!(gpio.transfer(cs, &[1], &[]), Err(qspi::Error::Timeout));
        assert_eq!(gpio.0.writes[1], (0x4000_0418, 1 << 13));
        assert_eq!(gpio.0.writes[2], (0x4001_0c90, 1 << 12));
        gpio.0.stall = false;
        gpio.transfer(cs, &[2], &[]).unwrap();
        assert_eq!(gpio.0.rx_reads, 5);
    }
}
