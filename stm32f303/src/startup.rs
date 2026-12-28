//! Clock tree and USB pins for STM32F303xC with an 8 MHz HSE crystal.
#[cfg(any(test, all(target_arch = "arm", target_os = "none")))]
use super::{AHBENR, BSRR, MODER, OTYPER, PUPDR, Port, Registers};

pub const CPU_HZ: u32 = 72_000_000;
pub const APB_HZ: u32 = 36_000_000;
pub const USB_HZ: u32 = 48_000_000;
#[cfg(any(test, all(target_arch = "arm", target_os = "none")))]
mod controller {
    use super::*;
    const CR: usize = 0x4002_1000;
    const CFGR: usize = CR + 4;
    const CFGR2: usize = CR + 0x2c;
    const APB1RSTR: usize = CR + 0x10;
    const APB1ENR: usize = CR + 0x1c;
    const FLASH_ACR: usize = 0x4002_2000;
    const USB: u32 = 1 << 23;
    const HSE_ON: u32 = 1 << 16;
    const PLL_ON: u32 = 1 << 24;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Error {
        UnexpectedClock,
        FlashLatency,
        Crystal,
        Pll,
        Switch,
    }

    fn ready(r: &mut impl Registers, address: usize, mask: u32, value: u32) -> bool {
        (0..1_000_000).any(|_| r.read(address) & mask == value)
    }

    /// Called on a clean reset with HSI selected. Never raise SYSCLK until
    /// the flash wait states and both APB dividers are in effect.
    fn clocks(r: &mut impl Registers) -> Result<(), Error> {
        if r.read(CFGR) & 15 != 0 || r.read(CR) & (HSE_ON | PLL_ON | (1 << 18)) != 0 {
            return Err(Error::UnexpectedClock);
        }
        r.change(CR, 0, HSE_ON);
        if !ready(r, CR, 1 << 17, 1 << 17) {
            return Err(Error::Crystal);
        }
        r.change(FLASH_ACR, 7, 0x12);
        if !ready(r, FLASH_ACR, 7, 2) {
            return Err(Error::FlashLatency);
        }
        r.change(CFGR2, 15, 0);
        // HSE / 1 * 9, AHB / 1, APB1 and APB2 / 2, USB / 1.5.
        r.change(CFGR, 0x007f_3ff0, 0x001d_2400);
        r.change(CR, 0, PLL_ON);
        if !ready(r, CR, 1 << 25, 1 << 25) {
            return Err(Error::Pll);
        }
        r.change(CFGR, 3, 2);
        if !ready(r, CFGR, 12, 8) {
            return Err(Error::Switch);
        }
        Ok(())
    }

    fn disconnect(r: &mut impl Registers) {
        let a = Port::A.base();
        r.change(AHBENR, 0, 1 << 17);
        let _ = r.read(AHBENR);
        // The F303xC uses an external pull-up. Drive D+ low until USB is ready.
        r.write(a + BSRR, 1 << 28);
        r.change(a + OTYPER, 3 << 11, 0);
        r.change(a + PUPDR, 15 << 22, 0);
        r.change(a + MODER, 15 << 22, 1 << 24);
        r.change(a + 0x24, 0xff << 12, 0xee << 12);
        r.change(APB1ENR, 0, USB);
        let _ = r.read(APB1ENR);
        r.change(APB1RSTR, 0, USB);
        r.change(APB1RSTR, USB, 0);
        let _ = r.read(APB1RSTR);
    }
    fn connect(r: &mut impl Registers) {
        r.change(Port::A.base() + MODER, 15 << 22, 10 << 22);
    }

    #[cfg(all(target_arch = "arm", target_os = "none"))]
    mod hardware {
        use super::*;
        use crate::Hardware;
        use cortex_m::peripheral::DWT;
        use stm32_usbd::{MemoryAccess, UsbPeripheral};
        use usb_device::bus::{UsbBus, UsbBusAllocator};

        struct Usb;
        // SAFETY: USB and the spaced 16-bit packet RAM are exclusively owned
        // by the single F303xC board startup. No embedded pull-up on this part.
        unsafe impl UsbPeripheral for Usb {
            const REGISTERS: *const () = 0x4000_5c00 as _;
            const DP_PULL_UP_FEATURE: bool = false;
            const EP_MEMORY: *const () = 0x4000_6000 as _;
            const EP_MEMORY_SIZE: usize = 512;
            const EP_MEMORY_ACCESS: MemoryAccess = MemoryAccess::Word16x1;
            fn enable() {} // Already clocked and reset by disconnect().
            fn startup_delay() {
                cortex_m::asm::delay(72)
            }
        }

        /// Initialize once immediately after reset. Build all USB classes and
        /// the device before reconnecting the D+ line with [attach].
        ///
        /// # Safety
        /// Requires a reset-state STM32F303xC with an 8 MHz external crystal.
        /// The caller relinquishes RCC, flash latency, GPIO A–C, SPI1, USB,
        /// PA11/PA12, DCB and DWT to these drivers for the rest of the boot.
        pub unsafe fn start() -> Result<(Hardware, UsbBusAllocator<impl UsbBus>), Error> {
            // SAFETY: exclusive peripheral ownership is required by start.
            let mut io = unsafe { Hardware::take() };
            clocks(&mut io.0)?;
            disconnect(&mut io.0);
            let mut core = cortex_m::Peripherals::take().expect("core peripherals in use");
            core.DCB.enable_trace();
            core.DWT.enable_cycle_counter();
            delay_us(10_000);
            Ok((io, stm32_usbd::UsbBus::new(Usb)))
        }
        pub fn attach(io: &mut Hardware) {
            connect(&mut io.0)
        }
        pub fn delay_us(us: u16) {
            cortex_m::asm::delay(u32::from(us) * (CPU_HZ / 1_000_000))
        }
        pub fn cycles() -> u32 {
            DWT::cycle_count()
        }
    }
    #[cfg(all(target_arch = "arm", target_os = "none"))]
    pub use hardware::*;

    #[cfg(test)]
    mod tests {
        use super::*;
        extern crate std;
        use std::collections::BTreeMap;

        #[derive(Default)]
        struct Chip {
            regs: BTreeMap<usize, u32>,
            fault: Option<Error>,
        }
        impl Registers for Chip {
            fn read(&mut self, addr: usize) -> u32 {
                self.regs.get(&addr).copied().unwrap_or_default()
            }
            fn write(&mut self, addr: usize, mut value: u32) {
                if addr == CR {
                    if value & HSE_ON != 0 && self.fault != Some(Error::Crystal) {
                        value |= 1 << 17;
                    }
                    if value & PLL_ON != 0 && self.fault != Some(Error::Pll) {
                        value |= 1 << 25;
                    }
                }
                if addr == FLASH_ACR && self.fault == Some(Error::FlashLatency) {
                    value = 0;
                }
                if addr == CFGR && value & 3 == 2 {
                    assert_eq!(self.read(CR) & 0x0202_0000, 0x0202_0000);
                    assert_eq!(self.read(FLASH_ACR) & 7, 2);
                    assert_eq!(value & 0x007f_3ff0, 0x001d_2400);
                    if self.fault != Some(Error::Switch) {
                        value |= 8;
                    }
                }
                self.regs.insert(addr, value);
            }
        }

        #[test]
        fn crystal_pll_prescalers_and_usb_sequence() {
            let mut chip = Chip::default();
            chip.regs.insert(CFGR, 0x007f_3ff0);
            chip.regs.insert(CFGR2, 15);
            clocks(&mut chip).unwrap();
            assert_eq!(chip.read(CFGR2), 0);
            assert_eq!(chip.read(CFGR), 0x001d_240a);
            assert_eq!(clocks(&mut chip), Err(Error::UnexpectedClock));
            chip.regs.insert(0x4800_0000, 0xffff_ffff);
            disconnect(&mut chip);
            assert_eq!(chip.read(0x4800_0018), 1 << 28);
            assert_eq!(chip.read(0x4800_0000) & (15 << 22), 1 << 24);
            assert_eq!(chip.read(0x4800_0024), 0xee000);
            assert_eq!(chip.read(APB1ENR), 1 << 23);
            assert_eq!(chip.read(APB1RSTR), 0);
            connect(&mut chip);
            assert_eq!(chip.read(0x4800_0000), 0xfebf_ffff);
        }
        #[test]
        fn faults_stop_before_attaching() {
            for e in [
                Error::FlashLatency,
                Error::Crystal,
                Error::Pll,
                Error::Switch,
            ] {
                let mut chip = Chip {
                    fault: Some(e),
                    ..Default::default()
                };
                assert_eq!(clocks(&mut chip), Err(e));
                assert_eq!(chip.read(APB1ENR), 0);
            }
        }
    }
}
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub use controller::*;
