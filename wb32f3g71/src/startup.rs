//! WB32F3G71x9, 12 MHz crystal, 72 MHz main clock, 48 MHz USB.
use super::{Hardware, Registers, enable};
use cortex_m::peripheral::DWT;
use usb_device::bus::{UsbBus, UsbBusAllocator};
pub const CPU_HZ: u32 = 72_000_000;
pub const USB_HZ: u32 = 48_000_000;
const RCC: usize = 0x4001_0c00;
const CACHE: usize = 0x4001_5400;
const PWR: usize = 0x4001_0000;
const ANALOG: usize = 0x4001_0400;
const PA: usize = 0x4000_0000;
const PD: usize = 0x4000_0c00;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Crystal,
    Pll,
    Cache,
}

fn configure(r: &mut impl Registers) -> Result<(), Error> {
    // Start from MHSI and a stopped PLL. PWR protects the analog registers.
    r.write(RCC + 8, 0);
    r.write(RCC + 12, 1);
    r.write(ANALOG + 0x78, 0);
    r.write(RCC + 0x1c, 0x80);
    enable(r, (1 << 15) | (1 << 8));
    // HSE crystal on PD0 and PD1.
    r.write(PD + 0x30, 0xfffc);
    r.write(PD, 15);
    r.write(ANALOG + 0x50, 2);
    r.write(ANALOG + 0x4c, 1);
    if !(0..1_000_000).any(|_| r.read(ANALOG + 0x58) & 1 != 0) {
        return Err(Error::Crystal);
    }
    r.write(CACHE, 0x0300_0012);
    if r.read(CACHE) & 15 != 2 {
        return Err(Error::Cache);
    }
    r.write(RCC + 0x18, 0); // AHB and APB2 at main clock
    r.write(RCC + 0x20, 0x80);
    r.write(RCC + 4, 1); // PLL source HSE
    r.write(RCC, 0x20);
    r.write(RCC, 0x21); // / 2
    r.write(ANALOG + 0x74, 3 << 6); // x12
    r.write(ANALOG + 0x78, 1);
    if !(0..1_000_000).any(|_| r.read(ANALOG + 0x7c) == 3) {
        return Err(Error::Pll);
    }
    r.write(RCC + 8, 2);
    r.write(RCC + 12, 1);
    Ok(())
}

fn disconnect(r: &mut impl Registers) {
    enable(r, (1 << 15) | (1 << 5));
    r.write(PA + 0x30, !0x1800);
    r.write(PA, 0);
    r.write(PA + 8, 0);
    r.write(PA + 12, 0);
    r.write(PA + 0x30, !0x1000);
    r.write(PA + 0x18, 1 << 28);
    r.write(PA + 4, 1 << 12);
    r.write(PA + 0x24, 0);
    r.write(PA, 1 << 24);
}

fn usb_clock(r: &mut impl Registers) {
    r.change(RCC + 0x40, 0, 1 << 8); // SFM
    r.change(RCC + 0x40, 0, 2); // USB
    r.change(RCC + 0x88, 0, 2);
    r.change(RCC + 0x88, 2, 0);
    r.write(RCC + 0x34, 1);
    r.write(RCC + 0x7c, 1);
    r.write(0x4001_4c40, 2); // USB PHY
    r.write(RCC + 0x6c, 1);
    r.write(RCC + 0x14, 8);
    r.write(RCC + 0x14, 12);
    r.write(RCC + 0x14, 13); // PLL / 1.5
}

/// Initialize clocks and USB but leave the data lines detached.
///
/// # Safety
/// Requires a freshly reset WB32F3G71x9, 12 MHz external crystal and
/// exclusive ownership of GPIO, RCC, PWR, ANCTL, cache, SFM, USB, QSPI,
/// the board pins, DCB and DWT.
pub unsafe fn start() -> Result<(Hardware, UsbBusAllocator<impl UsbBus>), Error> {
    // SAFETY: all peripheral ownership is transferred at startup.
    let mut io = unsafe { Hardware::take() };
    let r = &mut io.0;
    r.write(PWR + 0x28, 3);
    r.write(PWR + 0x2c, 12);
    let status = configure(r);
    r.write(PWR + 0x28, 0);
    r.write(PWR + 0x2c, 0);
    status?;
    disconnect(r);
    usb_clock(r);
    let mut core = cortex_m::Peripherals::take().expect("core peripherals in use");
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    delay_us(10000);
    // SAFETY: the single WB32 USB instance was initialized above.
    Ok((io, unsafe { super::usb::allocator() }))
}
pub fn attach(io: &mut Hardware) {
    let r = &mut io.0;
    r.write(PA + 0x30, !0x1800);
    r.write(PA + 0x2c, 15 << 22);
    r.write(PA + 4, 0);
    r.write(PA + 8, 0);
    r.write(PA + 12, 0);
    r.write(PA + 0x24, 0x33000);
    r.write(PA, 10 << 22);
}
pub fn delay_us(us: u16) {
    cortex_m::asm::delay(u32::from(us) * (CPU_HZ / 1_000_000))
}
pub fn cycles() -> u32 {
    DWT::cycle_count()
}
