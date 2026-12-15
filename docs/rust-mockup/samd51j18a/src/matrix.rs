//! Key matrix scanning on GPIO.
//!
//! Generic "strobe outputs, read inputs" matrix. When all input pins sit on
//! one port in consecutive bits (the CTRL's columns are PA00..PA07) the
//! whole row is read with a single PORT.IN register read instead of N pin
//! reads; the board!() macro detects that from the pin list.

use crate::hal::gpio::DynPin;
use crate::hal::pac;
use keyboard_core::hw::Matrix;
use keyboard_core::matrix::Bits;

pub enum Inputs<const C: usize> {
    /// Inputs are `port` bits `shift .. shift + C`.
    Contiguous { port: u8, shift: u8 },
    Pins([DynPin; C]),
}

pub struct GpioMatrix<const R: usize, const C: usize> {
    strobe: [DynPin; R],
    inputs: Inputs<C>,
    /// Settle time after selecting a line, in CPU cycles (~10 µs on the CTRL).
    settle_cycles: u32,
}

impl<const R: usize, const C: usize> GpioMatrix<R, C> {
    /// `strobe` lines are driven low one at a time; inputs use pull-ups.
    /// (QMK's COL2ROW/ROW2COL is just which list you pass as `strobe`.)
    pub fn new(mut strobe: [DynPin; R], mut inputs: Inputs<C>, settle_us: u32, cpu_hz: u32) -> Self {
        for p in strobe.iter_mut() {
            p.into_push_pull_output();
            p.set_high().ok();
        }
        match &mut inputs {
            Inputs::Pins(pins) => pins.iter_mut().for_each(|p| p.into_pull_up_input()),
            Inputs::Contiguous { port, shift } => crate::hal::gpio::configure_pull_up_range(*port, *shift, C as u8),
        }
        Self { strobe, inputs, settle_cycles: settle_us * (cpu_hz / 1_000_000) }
    }

    #[inline(always)]
    fn read_inputs(&self) -> u32 {
        match &self.inputs {
            Inputs::Contiguous { port, shift } => {
                // SAFETY: read-only access to PORT.IN; pins are owned by us.
                let port = unsafe { &*pac::Port::ptr() };
                let raw = port.group(*port as usize).in_().read().bits();
                !(raw >> shift) & ((1 << C) - 1) // active low
            }
            Inputs::Pins(pins) => pins
                .iter()
                .enumerate()
                .fold(0, |acc, (i, p)| acc | ((p.is_low().unwrap_or(false) as u32) << i)),
        }
    }
}

impl<const R: usize, const C: usize> Matrix for GpioMatrix<R, C> {
    const ROWS: usize = R;
    const COLS: usize = C;

    fn scan(&mut self, out: &mut Bits) {
        for (r, line) in self.strobe.iter_mut().enumerate() {
            line.set_low().ok();
            cortex_m::asm::delay(self.settle_cycles);
            out.0[r] = self.read_inputs();
            line.set_high().ok();
        }
    }
}
