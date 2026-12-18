use crate::{COLS, ROWS};
use samd51j18a::{
    Matrix, cortex_m,
    embedded_hal::{delay::DelayNs, digital::OutputPin},
    hal::{
        self,
        clock::{ClockGenId, ClockSource, GenericClockController},
        gpio::{DynPin, Pins},
        pac,
        sercom::{Sercom0, Sercom1, i2c},
        time::Hertz,
        usb::UsbBus,
    },
    usb_device::bus::UsbBusAllocator,
};
include!(concat!(env!("OUT_DIR"), "/hardware.rs"));

/// The HAL leaves suspend handling to the application. Observe the same
/// live bus state as the CTRL firmware without clearing pending interrupts.
pub fn usb_active() -> bool {
    // SAFETY: called after USB initialization, read-only status register.
    unsafe {
        (*pac::Usb::ptr())
            .device()
            .fsmstatus()
            .read()
            .fsmstate()
            .is_on()
    }
}

pub fn usb_suspended() -> bool {
    // SAFETY: same read-only register as usb_active.
    unsafe {
        (*pac::Usb::ptr())
            .device()
            .fsmstatus()
            .read()
            .fsmstate()
            .is_suspend()
    }
}

pub fn request_resume() {
    // SAFETY: USB is polled on this thread. No HAL transaction is in progress.
    // Preserve all other CTRLB bits and recheck L2 after the matrix scan.
    if usb_suspended() {
        unsafe {
            (*pac::Usb::ptr())
                .device()
                .ctrlb()
                .modify(|_, w| w.uprsm().set_bit())
        }
    }
}

const CYCLES_PER_US: u32 = 120;
pub struct Delay;
impl DelayNs for Delay {
    fn delay_ns(&mut self, ns: u32) {
        let cycles = ((ns as u64 * u64::from(CYCLES_PER_US)).div_ceil(1000)) as u32;
        let start = cortex_m::peripheral::DWT::cycle_count();
        while cortex_m::peripheral::DWT::cycle_count().wrapping_sub(start) < cycles {}
    }
}
pub struct Shift {
    data: DynPin,
    clock: DynPin,
    latch: DynPin,
    _enable: DynPin,
    pub bits: u16,
}
impl Shift {
    pub fn write(&mut self, bits: u16) {
        self.latch.set_low().unwrap();
        for bit in 0..16 {
            self.data
                .set_state((bits & (1 << bit) != 0).into())
                .unwrap();
            self.clock.set_high().unwrap();
            self.clock.set_low().unwrap();
        }
        self.latch.set_high().unwrap();
        self.bits = bits;
    }
}
pub type LedBus = i2c::I2c<i2c::Config<LedPads>>;
pub struct Hardware {
    pub storage: samd51j18a::storage::Storage,
    pub matrix: Matrix<DynPin, ROWS, COLS>,
    pub bus: UsbBusAllocator<UsbBus>,
    pub shift: Shift,
    pub adc: pac::Adc0,
    pub leds: crate::leds::Lighting,
    pub hub_active: DynPin,
    pub port_one: bool,
}
fn wait_adc(adc: &pac::Adc0) {
    while adc.syncbusy().read().bits() != 0 {}
}
pub fn sample(adc: &pac::Adc0, channel: u8) -> u16 {
    adc.inputctrl()
        .write(|w| unsafe { w.muxneg().gnd().muxpos().bits(channel) });
    wait_adc(adc);
    adc.swtrig().write(|w| w.start().set_bit());
    while adc.intflag().read().resrdy().bit_is_clear() {}
    adc.result().read().bits()
}

pub fn init() -> Hardware {
    let mut p = pac::Peripherals::take().unwrap();
    let mut core = cortex_m::Peripherals::take().unwrap();
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    let mut clocks = GenericClockController::with_internal_32kosc(
        p.gclk,
        &mut p.mclk,
        &mut p.osc32kctrl,
        &mut p.oscctrl,
        &mut p.nvmctrl,
    );
    let clk = clocks
        .configure_gclk_divider_and_source(ClockGenId::Gclk2, 1, ClockSource::Dfll, false)
        .unwrap();
    let pins = Pins::new(p.port);
    let mut matrix = matrix!(pins);
    for row in &mut matrix.rows {
        row.into_push_pull_output();
        row.set_high().unwrap()
    }
    for col in &mut matrix.columns {
        col.into_pull_up_input()
    }
    let (data, clock, latch, enable) = shift_pins!(pins);
    let mut enable = DynPin::from(enable.into_push_pull_output());
    enable.set_high().unwrap();
    let mut shift = Shift {
        data: data.into_push_pull_output().into(),
        clock: clock.into_push_pull_output().into(),
        latch: latch.into_push_pull_output().into(),
        _enable: enable,
        bits: 0,
    };
    shift.clock.set_low().unwrap();
    shift.write(0x1ce0);
    shift._enable.set_low().unwrap();
    let hub_active = hub_active_pin!(pins).into_floating_input().into();
    let hub_clock = clocks.sercom0_core(&clk).unwrap();
    let mut hub = i2c::Config::new(&p.mclk, p.sercom0, hub_pads!(pins), hub_clock.freq())
        .baud(Hertz::Hz(HUB_HZ))
        .enable();
    let usb_clock = clocks.usb(&clk).unwrap();
    let bus = UsbBusAllocator::new(UsbBus::new(
        &usb_clock,
        &mut p.mclk,
        pins.pa24,
        pins.pa25,
        p.usb,
    ));
    let mut delay = Delay;
    shift.write(0xdce0);
    delay.delay_us(100);
    let _adc_pins = (vbus_5v!(pins), con2_cc!(pins), con1_cc!(pins));
    let _adc_clock = clocks.adc0(&clk).unwrap();
    p.mclk.apbdmask().modify(|_, w| w.adc0_().set_bit());
    let adc = p.adc0;
    adc.ctrla().write(|w| w.swrst().set_bit());
    wait_adc(&adc);
    adc.ctrla().write(|w| w.prescaler().div8());
    adc.avgctrl().write(|w| unsafe { w.bits(0x22) });
    wait_adc(&adc);
    adc.sampctrl().write(|w| unsafe { w.bits(45) });
    wait_adc(&adc);
    adc.ctrla().modify(|_, w| w.enable().set_bit());
    wait_adc(&adc);
    delay.delay_ms(250);
    while sample(&adc, VBUS) < 2365 {}
    let port_one = sample(&adc, CC1) > sample(&adc, CC2);
    let route = if port_one { 0xcea0 } else { 0xe560 };
    shift.write(route | 0x1000);
    shift.write(route);
    shift.write(route & !0x4000);
    delay.delay_us(2);
    shift.write(route);
    let cfg = usb2422::Config {
        ids: HUB_IDS,
        strings: HUB_NAMES,
        self_powered: true,
        full_speed_only: true,
        bus_power_ma: 40,
        controller_ma: 40,
        include_terminator: true,
    };
    cfg.attach(&mut hub, HUB_ADDRESS, &mut delay).unwrap();
    let led_clock = clocks.sercom1_core(&clk).unwrap();
    let mut leds = i2c::Config::new(&p.mclk, p.sercom1, led_pads!(pins), led_clock.freq())
        .baud(Hertz::Hz(LED_HZ))
        .enable();
    shift.write(route & !0x20);
    delay.delay_ms(1);
    for (chip, address) in crate::ADDRESSES.into_iter().enumerate() {
        let driver = is31fl3733::Driver {
            address,
            current_limit: crate::CURRENT_LIMIT,
        };
        let _ = driver.init(&mut leds, &crate::leds::CHANNELS[chip]);
    }
    let leds = crate::leds::Lighting::new(p.dmac, leds);
    Hardware {
        storage: samd51j18a::storage::Storage::new(p.nvmctrl),
        matrix,
        bus,
        shift,
        adc,
        leds,
        hub_active,
        port_one,
    }
}

/// The CTRL columns occupy PA00..07, so sample them in one register read.
pub fn scan(matrix: &mut Matrix<DynPin, ROWS, COLS>) -> [u32; ROWS] {
    scan_with(matrix, || {})
}

/// Run one bounded piece of work while each row settles. Always wait for
/// the full electrical interval, including across a DWT counter wrap.
pub fn scan_with(matrix: &mut Matrix<DynPin, ROWS, COLS>, mut work: impl FnMut()) -> [u32; ROWS] {
    if !PACKED {
        let rows = matrix.scan(&mut Delay).unwrap();
        for _ in 0..ROWS {
            work();
        }
        return rows;
    }
    let settle = matrix.settle_us * CYCLES_PER_US;
    use cortex_m::peripheral::DWT;
    let mut rows = [0; ROWS];
    // Matrix owns these pins. Only atomic DIR-independent OUTCLR/OUTSET writes
    // go to the selected line, leaving the other pins on each port untouched.
    let port = unsafe { &*pac::Port::ptr() };
    for (row, bits) in matrix.rows.iter().zip(&mut rows) {
        let id = row.id();
        let group = port.group(id.group as usize);
        let mask = 1 << id.num;
        group.outclr().write(|w| unsafe { w.bits(mask) });
        let start = DWT::cycle_count();
        work();
        while DWT::cycle_count().wrapping_sub(start) < settle {}
        *bits = !port.group(0).in_().read().bits() & 255;
        group.outset().write(|w| unsafe { w.bits(mask) });
    }
    rows
}
