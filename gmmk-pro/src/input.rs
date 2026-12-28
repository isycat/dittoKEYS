//! Quadrature decoding and direct matrix scanning.
/// Decode one full quadrature cycle per detent. A repeated level is
/// idle, a reversal cancels bounce and a missed edge loses partial travel.
pub struct Encoder {
    previous: u16,
    steps: i8,
}
impl Encoder {
    pub fn new(previous: u16) -> Self {
        Self { previous, steps: 0 }
    }
    pub fn sample(&mut self, next: u16) -> Option<bool> {
        let previous = core::mem::replace(&mut self.previous, next);
        match previous ^ next {
            0 => return None,
            3 => {
                self.steps = 0;
                return None;
            }
            _ => {}
        }
        // The next A level differs from the previous B level clockwise.
        self.steps += if next & 1 != previous >> 1 { 1 } else { -1 };
        if self.steps.abs() != 4 {
            return None;
        }
        let clockwise = self.steps > 0;
        self.steps = 0;

        Some(clockwise)
    }
}

/// Bind the grouped GPIOs compiled from board.yaml to this revision's port type.
#[macro_export]
macro_rules! bind_inputs {
    ($mcu:ident, $bus:ident, $driver:ident) => {
        use super::{COLS, Knob, Map, ROWS};
        use $mcu::Io;
        include!(concat!(env!("OUT_DIR"), "/inputs.rs"));

        const _: $mcu::Pins<ROWS> = STROBES;
        const _: $mcu::Pins<COLS> = INPUTS;
        const _: $mcu::Pins<2> = ROTARY;

        pub struct Inputs<P> {
            pins: P,
            encoder: $crate::input::Encoder,
        }

        impl<P: Io> Inputs<P> {
            /// Borrow the same peripheral owner between matrix scans.
            pub fn led_bus(&mut self) -> &mut P
            where
                P: $mcu::$bus::$driver,
            {
                &mut self.pins
            }

            pub fn new(mut pins: P, mut delay_us: impl FnMut(u16)) -> Self {
                pins.pull_up(INPUTS.port, INPUTS.mask);
                pins.pull_up(ROTARY.port, ROTARY.mask);
                pins.open_drain(STROBES.port, STROBES.mask);
                delay_us(100);
                let previous = ROTARY.levels(pins.read(ROTARY.port));
                Self {
                    pins,
                    encoder: $crate::input::Encoder::new(previous),
                }
            }

            /// Read raw switches for keyboard_core::engine::Engine::scan_micros.
            /// USB polling can run between individual rows.
            pub fn row(&mut self, index: usize, mut delay_us: impl FnMut(u16)) -> u32 {
                let bit = STROBES.bit(index);
                self.pins.drive_low(STROBES.port, bit);
                delay_us(SETTLE_US);
                let columns = self.pins.read(INPUTS.port);
                self.pins.release(STROBES.port, bit);
                delay_us(RELEASE_US);
                INPUTS.levels(!columns).into()
            }

            pub fn scan(&mut self, mut delay_us: impl FnMut(u16)) -> [u32; ROWS] {
                core::array::from_fn(|i| self.row(i, &mut delay_us))
            }

            pub(crate) fn reset_rotation(&mut self) {
                self.encoder =
                    $crate::input::Encoder::new(ROTARY.levels(self.pins.read(ROTARY.port)));
            }

            /// Decode one full quadrature cycle per detent. A repeated level is
            /// idle, a reversal cancels bounce and a missed edge loses partial travel.
            pub fn rotation(&mut self, knob: &Knob, map: &Map, layer: usize) -> Option<u16> {
                let clockwise = $crate::runtime::Controls::detent(self)?;
                knob.resolve(map, layer, clockwise)
            }
        }
        impl<P: Io> $crate::runtime::Controls for Inputs<P> {
            fn scan(&mut self, delay_us: impl FnMut(u16)) -> [u32; ROWS] {
                self.scan(delay_us)
            }
            fn reset_rotation(&mut self) {
                self.reset_rotation()
            }
            fn detent(&mut self) -> Option<bool> {
                self.encoder
                    .sample(ROTARY.levels(self.pins.read(ROTARY.port)))
            }
        }
    };
}
