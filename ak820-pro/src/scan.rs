//! Polled inputs. The column pins are shared with the LED driver. Only
//! scan while the matrix LED rows are inactive.
use crate::{Panel, board::*};
use sn32f290::{Gpio, Port, Registers};

pub type Rows = [u16; ROWS];

pub struct Scanner<R> {
    gpio: Gpio<R>,
    candidate: Rows,
    debounced: Rows,
    changed: [u32; ROWS * COLS],
    panel: Panel,
    candidate_panel: Panel,
    panel_since: u32,
}

impl<R: Registers> Scanner<R> {
    pub fn new(mut gpio: Gpio<R>) -> Self {
        for pin in STROBE {
            gpio.output(pin.bank(), 1 << pin.bit, true);
        }
        for pin in READ.into_iter().chain([
            ENCODER_A,
            ENCODER_B,
            SWITCHES_WINDOWS,
            SWITCHES_BLUETOOTH,
            SWITCHES_DONGLE,
            CHARGE_CHARGING,
            CHARGE_STANDBY,
        ]) {
            gpio.pull_up(pin.bank(), pin.bit);
        }
        let panel = Panel::from_port_b(gpio.input(Port::B));
        let pin = INDICATORS_CHARGING;
        gpio.output(pin.bank(), 1 << pin.bit, panel.charging);
        Self {
            gpio,
            candidate: [0; ROWS],
            debounced: [0; ROWS],
            changed: [0; ROWS * COLS],
            panel,
            candidate_panel: panel,
            panel_since: 0,
        }
    }

    pub fn panel(&self) -> Panel {
        self.panel
    }

    pub fn encoder(&mut self) -> (bool, bool) {
        let [a, b] = [ENCODER_A, ENCODER_B].map(|p| self.gpio.input(p.bank()) & (1 << p.bit) != 0);
        (a, b)
    }

    /// Drive one row low. Return it high before calling the long delay.
    /// Interleave UART work in the delay callbacks when scanning all rows.
    pub fn scan(&mut self, now: u32, mut delay_us: impl FnMut(u16)) -> Rows {
        for (row, strobe) in STROBE.into_iter().enumerate() {
            self.gpio.level(strobe.bank(), 1 << strobe.bit, false);
            delay_us(1);
            let a = self.gpio.input(Port::A);
            let c = self.gpio.input(Port::C);
            self.gpio.level(strobe.bank(), 1 << strobe.bit, true);
            let mut raw = 0u16;
            for (i, pin) in READ.into_iter().enumerate() {
                let port = if pin.bank() == Port::A { a } else { c };
                raw |= u16::from(port & (1 << pin.bit) == 0) << i;
            }
            let mut work = (raw ^ self.candidate[row]) | (raw ^ self.debounced[row]);
            while work != 0 {
                let col = work.trailing_zeros() as usize;
                let mask = 1 << col;
                let since = &mut self.changed[row * COLS + col];
                if (raw ^ self.candidate[row]) & mask != 0 {
                    *since = now;
                }
                if now.wrapping_sub(*since) >= DEBOUNCE_MS {
                    self.debounced[row] = (self.debounced[row] & !mask) | (raw & mask);
                }
                work &= work - 1;
            }
            self.candidate[row] = raw;
            delay_us(30);
        }
        let panel = Panel::from_port_b(self.gpio.input(Port::B));
        if panel != self.candidate_panel {
            self.candidate_panel = panel;
            self.panel_since = now;
        } else if self.panel != panel && now.wrapping_sub(self.panel_since) >= DEBOUNCE_MS {
            self.panel = panel;
            let pin = INDICATORS_CHARGING;
            self.gpio.level(pin.bank(), 1 << pin.bit, panel.charging);
        }
        self.debounced
    }
}
