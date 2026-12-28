//! GPIO ports A–C on STM32F303. Each sample reads the whole port once.
#![cfg_attr(not(feature = "build"), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

#[cfg(feature = "build")]
mod build;
#[cfg(feature = "build")]
pub use build::generate_inputs;
#[cfg(all(feature = "usb", target_arch = "arm", target_os = "none"))]
pub mod bootloader;
pub mod spi;
#[cfg(feature = "usb")]
pub mod startup;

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

// Offsets from ST's STM32F303xC GPIO_TypeDef and RCC_TypeDef.
const AHBENR: usize = 0x4002_1014;
const MODER: usize = 0;
const OTYPER: usize = 4;
const PUPDR: usize = 12;
const IDR: usize = 16;
const BSRR: usize = 24;
impl Port {
    const fn base(self) -> usize {
        0x4800_0000 + (self as usize) * 0x400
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
        /// Run only on an STM32F303 with exclusive access to GPIO A–C and
        /// RCC AHBENR. Using SPI also requires exclusive access to SPI1,
        /// RCC APB2ENR and APB2RSTR. Reserve all selected pins for this driver.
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

fn configure(reg: &mut impl Registers, port: Port, mask: u16, output: bool) {
    reg.change(AHBENR, 0, 1 << (17 + port as usize));
    let _ = reg.read(AHBENR);
    let base = port.base();
    let mut fields = 0;
    for i in 0..16 {
        if mask & (1 << i) != 0 {
            fields |= 1 << (2 * i);
        }
    }
    if output {
        // Release all row lines before enabling their output drivers.
        reg.write(base + BSRR, mask.into());
        reg.change(base + OTYPER, 0, mask.into());
    }
    reg.change(base + PUPDR, fields * 3, fields);
    reg.change(base + MODER, fields * 3, if output { fields } else { 0 });
}

impl<R: Registers> Io for Gpio<R> {
    fn pull_up(&mut self, port: Port, mask: u16) {
        configure(&mut self.0, port, mask, false);
    }
    fn open_drain(&mut self, port: Port, mask: u16) {
        configure(&mut self.0, port, mask, true);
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
    extern crate std;
    use std::collections::BTreeMap;

    impl Registers for BTreeMap<usize, u32> {
        fn read(&mut self, address: usize) -> u32 {
            *self.get(&address).unwrap_or(&0)
        }
        fn write(&mut self, address: usize, value: u32) {
            self.insert(address, value);
        }
    }

    #[test]
    fn masks_keep_unrelated_peripherals_and_swd_intact() {
        let mut gpio = Gpio(BTreeMap::from([
            (AHBENR, 0x41),
            (0x4800_0000, u32::MAX),
            (0x4800_000c, u32::MAX),
            (0x4800_0010, 0x5555),
        ]));
        gpio.pull_up(Port::A, 0x071f);
        gpio.open_drain(Port::B, 0x7ff);
        gpio.pull_up(Port::C, 0xc000);
        assert_eq!(gpio.0[&AHBENR], 0xe0041);
        assert_eq!(gpio.0[&0x4800_0000], 0xffc0_fc00);
        assert_eq!(gpio.0[&0x4800_000c], 0xffd5_fd55);
        assert_eq!(gpio.read(Port::A), 0x5555);
        assert_eq!(gpio.0[&0x4800_0404], 0x7ff);
        assert_eq!(gpio.0[&0x4800_0400], 0x15_5555);
        assert_eq!(gpio.0[&0x4800_0418], 0x7ff);
        assert_eq!(gpio.0[&0x4800_080c], 0x5000_0000);
        gpio.drive_low(Port::B, 1 << 10);
        assert_eq!(gpio.0[&0x4800_0418], 1 << 26);
        gpio.release(Port::B, 1 << 10);
        assert_eq!(gpio.0[&0x4800_0418], 1 << 10);
    }
}
