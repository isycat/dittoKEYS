//! SAMD51J18A support for keyboard-core (256 KiB flash, 192 KiB RAM, the CTRL's MCU).
//!
//! This crate is glue: it maps `atsamd-hal`, `usb-device` and `usbd-hid` onto
//! the core traits (`Matrix`, `HidLink`, `Storage`, `Clock`, `Bootloader`) and
//! hands out the buses (I2C, SPI, ADC) that board crates give to their chip
//! drivers. Chip-level fixes live here, once, for every board using this MCU.
//!
//! A board crate normally doesn't call any of this by hand: `keyboard_core::board!`
//! sees `chip: samd51j18a` and the pin names in board.yaml and generates the
//! calls. It is all public so unusual boards can still wire things manually.
#![no_std]

pub mod adc;
pub mod bootloader;
pub mod clocks;
pub mod i2c;
pub mod matrix;
pub mod spi;
pub mod storage;
pub mod time;
pub mod usb;

pub use atsamd_hal as hal;

use hal::pac;

/// Everything the board!() macro needs, built from the chip's peripherals.
pub struct Chip {
    pub clocks: clocks::Clocks,
    pub pins: hal::gpio::Pins,
    pub dma: hal::dmac::DmaController,
    pub clock: time::RtcClock,
    pub storage: storage::NvmStorage,
    pub boot: bootloader::Bootloader,
    // Raw peripherals the board config claims (SERCOMs, ADCs, USB).
    pub periph: Peripherals,
}

pub struct Peripherals {
    pub usb: pac::Usb,
    pub sercom0: pac::Sercom0,
    pub sercom1: pac::Sercom1,
    pub sercom2: pac::Sercom2,
    pub sercom3: pac::Sercom3,
    pub adc0: pac::Adc0,
    pub adc1: pac::Adc1,
}

/// Bring the chip up: 120 MHz CPU from the 32 kHz crystal (DPLL0), 48 MHz
/// USB clock from DFLL in USB clock-recovery mode, RTC tick for `Instant`.
pub fn init(cfg: clocks::Config) -> Chip {
    let mut dp = pac::Peripherals::take().unwrap();
    let cp = pac::CorePeripherals::take().unwrap();
    let clocks = clocks::Clocks::init(&cfg, &mut dp, cp);
    let pins = hal::gpio::Pins::new(dp.port);
    let dma = hal::dmac::DmaController::init(dp.dmac, &mut dp.pm);

    Chip {
        clock: time::RtcClock::start(dp.rtc, &clocks),
        storage: storage::NvmStorage::new(dp.nvmctrl),
        boot: bootloader::Bootloader::new(dp.wdt),
        pins,
        dma,
        periph: Peripherals {
            usb: dp.usb, sercom0: dp.sercom0, sercom1: dp.sercom1,
            sercom2: dp.sercom2, sercom3: dp.sercom3, adc0: dp.adc0, adc1: dp.adc1,
        },
        clocks,
    }
}
