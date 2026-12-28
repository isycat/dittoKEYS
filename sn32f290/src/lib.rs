//! Peripheral drivers for the SN32F290 family. These routines assume a
//! running 48 MHz peripheral clock established by Clock::start or the caller.
//! No flash erase, programming or bootloader commands are provided.
#![no_std]

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Port {
    A,
    B,
    C,
    D,
}

/// SONiX SN32F290.h register map. DLAB selects the two UART divisor aliases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    PllControl,
    ClockStatus,
    ClockSelect,
    Prescaler,
    FlashTiming,
    TickControl,
    TickReload,
    TickValue,
    AhbClock,
    UartMux,
    SpiMux,
    UartData,
    UartIe,
    UartFifo,
    UartLine,
    UartStatus,
    UartAutoBaud,
    UartFraction,
    UartControl,
    UartHalfDuplex,
    SpiControl(SpiBus),
    SpiFormat(SpiBus),
    SpiDivider(SpiBus),
    SpiStatus(SpiBus),
    SpiIe(SpiBus),
    SpiClear(SpiBus),
    SpiData(SpiBus),
    Input(Port),
    Pull(Port),
    PullHigh(Port),
    Mode(Port),
    Set(Port),
    Clear(Port),
}
use Register::*;

impl Register {
    pub const fn address(self) -> usize {
        match self {
            PllControl => 0x4006_0004,
            ClockStatus => 0x4006_0008,
            ClockSelect => 0x4006_000c,
            Prescaler => 0x4006_0010,
            FlashTiming => 0x4006_2000,
            TickControl => 0xe000_e010,
            TickReload => 0xe000_e014,
            TickValue => 0xe000_e018,
            AhbClock => 0x4005_e000,
            UartMux => 0x4004_2008,
            SpiMux => 0x4004_2010,
            UartData => 0x4005_4000,
            UartIe => 0x4005_4004,
            UartFifo => 0x4005_4008,
            UartLine => 0x4005_400c,
            UartStatus => 0x4005_4014,
            UartAutoBaud => 0x4005_4020,
            UartFraction => 0x4005_4028,
            UartControl => 0x4005_4030,
            UartHalfDuplex => 0x4005_4034,
            SpiControl(bus) => bus.base(),
            SpiFormat(bus) => bus.base() + 0x04,
            SpiDivider(bus) => bus.base() + 0x08,
            SpiStatus(bus) => bus.base() + 0x0c,
            SpiIe(bus) => bus.base() + 0x10,
            SpiClear(bus) => bus.base() + 0x18,
            SpiData(bus) => bus.base() + 0x1c,
            Input(p) => 0x4004_4000 + 0x2000 * p as usize,
            Pull(p) => 0x4004_4008 + 0x2000 * p as usize,
            PullHigh(p) => 0x4004_4030 + 0x2000 * p as usize,
            Mode(p) => 0x4004_4004 + 0x2000 * p as usize,
            Set(p) => 0x4004_4024 + 0x2000 * p as usize,
            Clear(p) => 0x4004_4028 + 0x2000 * p as usize,
        }
    }
}

/// Host tests can supply a simulated peripheral bank.
pub trait Registers {
    fn read(&mut self, reg: Register) -> u32;
    fn write(&mut self, reg: Register, value: u32);
    fn set_bits(&mut self, reg: Register, mask: u32) {
        let current = self.read(reg);
        self.write(reg, current | mask);
    }
}

/// Access to the actual peripheral bank is only available to bare-metal ARM.
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub mod hardware {
    use super::*;

    pub struct Mmio(());
    impl Registers for Mmio {
        fn read(&mut self, reg: Register) -> u32 {
            // SAFETY: the register enum covers only aligned peripheral words
            // on the device required by peripherals().
            unsafe { core::ptr::read_volatile(reg.address() as *const u32) }
        }
        fn write(&mut self, reg: Register, value: u32) {
            // SAFETY: same ownership and address guarantees as read().
            unsafe { core::ptr::write_volatile(reg.address() as *mut u32, value) }
        }
    }

    /// # Safety
    /// Call once on a compatible SN32F290 from reset with IHRC running.
    /// Reserve SysTick, the PLL, clock tree and flash timing register.
    /// Reserve UART2 (P1.7/P1.6), SPI0 (P3.0..2), SPI1 (P0.12, P1.10–11)
    /// and the caller's GPIO
    /// outputs. Exclude concurrent pin mux, mode and clock updates.
    pub unsafe fn peripherals() -> Result<Peripherals, Timeout> {
        Ok(Peripherals {
            clock: Clock::start(Mmio(()))?,
            uart: Uart2::new(Mmio(())),
            spi: Spi0::new(Mmio(())),
            spi1: Spi1::new(Mmio(())),
            gpio: Gpio::new(Mmio(())),
        })
    }

    pub struct Peripherals {
        pub clock: Clock<Mmio>,
        pub uart: Uart2<Mmio>,
        pub spi: Spi0<Mmio>,
        pub spi1: Spi1<Mmio>,
        pub gpio: Gpio<Mmio>,
    }
}

pub struct Clock<R> {
    regs: R,
    ms: u32,
}

impl<R: Registers> Clock<R> {
    /// 12 MHz internal oscillator, PLL x4, AHB /1, core-clock SysTick.
    pub fn start(mut regs: R) -> Result<Self, Timeout> {
        fn ready(regs: &mut impl Registers, reg: Register, mask: u32) -> Result<(), Timeout> {
            for _ in 0..100_000 {
                if regs.read(reg) & mask == 0x40 {
                    return Ok(());
                }
            }
            Err(Timeout)
        }
        regs.write(FlashTiming, 0x5afa_0039);
        regs.write(PllControl, 0x8002);
        ready(&mut regs, ClockStatus, 0x40)?;
        regs.write(ClockSelect, 4);
        ready(&mut regs, ClockSelect, 0x70)?;
        regs.write(Prescaler, 0);
        regs.write(FlashTiming, 0x5afa_0029);
        regs.write(TickControl, 0);
        regs.write(TickReload, 47_999);
        regs.write(TickValue, 0);
        regs.write(TickControl, 5);
        Ok(Self { regs, ms: 0 })
    }

    /// Read at least once per millisecond. COUNTFLAG is cleared on read.
    pub fn millis(&mut self) -> u32 {
        if self.regs.read(TickControl) & (1 << 16) != 0 {
            self.ms = self.ms.wrapping_add(1);
        }
        self.ms
    }

    /// Busy delay for short GPIO settling intervals, at most 999 µs.
    pub fn delay_us(&mut self, us: u16) {
        assert!(us < 1000);
        let start = self.regs.read(TickValue);
        loop {
            let now = self.regs.read(TickValue);
            let elapsed = if start >= now {
                start - now
            } else {
                start + 48_000 - now
            };
            if elapsed >= 48 * u32::from(us) {
                return;
            }
        }
    }
}

pub struct Gpio<R>(R);

impl<R: Registers> Gpio<R> {
    pub fn new(regs: R) -> Self {
        Self(regs)
    }

    pub fn pull_up(&mut self, port: Port, pin: u8) {
        assert!(pin < 20);
        let mode = self.0.read(Mode(port));
        self.0.write(Mode(port), mode & !(1 << pin));
        let reg = if pin < 16 { Pull(port) } else { PullHigh(port) };
        let old = self.0.read(reg);
        self.0.write(reg, old & !(3 << (2 * (pin % 16))));
    }

    pub fn input(&mut self, port: Port) -> u32 {
        self.0.read(Input(port))
    }

    pub fn level(&mut self, port: Port, mask: u32, high: bool) {
        self.0
            .write(if high { Set(port) } else { Clear(port) }, mask);
    }

    pub fn output(&mut self, port: Port, mask: u32, high: bool) {
        self.level(port, mask, high);
        self.0.set_bits(Mode(port), mask);
    }
}

pub struct Uart2<R>(R);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rx {
    Empty,
    Byte(u8),
    /// Overrun, framing error, parity error or break. Discard partial packets.
    Error,
}

impl<R: Registers> Uart2<R> {
    /// P1.7 TX and P1.6 RX. 48 MHz / (16 * 26) = 115384.6 baud.
    pub fn new(mut regs: R) -> Self {
        regs.set_bits(AhbClock, 1 << 18);
        regs.write(UartControl, 0);
        regs.set_bits(UartMux, 0xf00);
        regs.write(UartLine, 0x83); // DLAB, 8N1
        regs.write(UartFraction, 0x10); // 16x, multiplier 1, addend 0
        regs.write(UartIe, 0); // DLM
        regs.write(UartData, 26); // DLL
        regs.write(UartLine, 3);
        regs.write(UartAutoBaud, 0);
        regs.write(UartHalfDuplex, 0);
        regs.write(UartFifo, 7); // enable and clear both FIFOs
        regs.write(UartIe, 0);
        regs.write(UartControl, 0xc1); // RX, TX, enable
        Self(regs)
    }

    /// Sample LS once because reading it clears error flags. Consume at
    /// most one byte per direction. The bool indicates that TX accepted it.
    pub fn step(&mut self, tx: Option<u8>) -> (Rx, bool) {
        let ls = self.0.read(UartStatus);
        let byte = (ls & 1 != 0).then(|| self.0.read(UartData) as u8);
        let rx = if ls & 0x1e != 0 {
            Rx::Error
        } else {
            byte.map_or(Rx::Empty, Rx::Byte)
        };
        if let Some(b) = tx
            && ls & (1 << 5) != 0
        {
            self.0.write(UartData, b.into());
            return (rx, true);
        }
        (rx, false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpiBus {
    Zero,
    One,
}

impl SpiBus {
    const fn base(self) -> usize {
        match self {
            Self::Zero => 0x4001_c000,
            Self::One => 0x4005_8000,
        }
    }
}

pub struct Spi<R, const SECOND: bool> {
    pub pins: Gpio<R>,
}

pub type Spi0<R> = Spi<R, false>;
pub type Spi1<R> = Spi<R, true>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeout;

impl<R: Registers, const SECOND: bool> Spi<R, SECOND> {
    const BUS: SpiBus = if SECOND { SpiBus::One } else { SpiBus::Zero };

    /// SPI0 uses P3.0 SCK, P3.1 MISO and P3.2 MOSI. SPI1 uses P0.12 SCK,
    /// P1.10 MISO and P1.11 MOSI. Mode 0, MSB first, manual CS.
    pub fn new(mut regs: R) -> Self {
        let bus = Self::BUS;
        if SECOND {
            regs.set_bits(AhbClock, 1 << 13);
            let mux = regs.read(SpiMux);
            regs.write(SpiMux, (mux & !0xff00) | 0x7500);
        } else {
            regs.set_bits(AhbClock, 1 << 12);
            regs.set_bits(SpiMux, 0x3f);
        }
        regs.write(SpiControl(bus), 0);
        regs.write(SpiFormat(bus), 0);
        regs.write(SpiDivider(bus), 0); // 48 MHz / 2
        regs.write(SpiIe(bus), 0);
        regs.write(SpiClear(bus), 15);
        regs.write(SpiControl(bus), (1 << 18) | (7 << 8) | 1);
        Self {
            pins: Gpio::new(regs),
        }
    }

    fn wait(&mut self, mask: u32) -> Result<(), Timeout> {
        for _ in 0..256 {
            if self.pins.0.read(SpiStatus(Self::BUS)) & mask == 0 {
                return Ok(());
            }
        }
        Err(Timeout)
    }

    fn exchange(&mut self, byte: u8) -> Result<u8, Timeout> {
        self.wait(1 << 1)?; // TX full
        self.pins.0.write(SpiData(Self::BUS), byte.into());
        self.wait(1 << 2)?; // RX empty
        Ok(self.pins.0.read(SpiData(Self::BUS)) as u8)
    }

    /// Drain the received byte even on a write-only device. Wait for the
    /// last clock edge before the caller can toggle CS or D/C.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), Timeout> {
        for &b in bytes {
            self.exchange(b)?;
        }
        self.wait(1 << 4) // busy
    }

    pub fn read(&mut self, bytes: &mut [u8]) -> Result<(), Timeout> {
        for b in bytes {
            *b = self.exchange(0xff)?;
        }
        self.wait(1 << 4)
    }
}
