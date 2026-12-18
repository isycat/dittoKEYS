//! One port sample per row. Release the previous row before selecting another.
use crate::{COLS, Knob, Map, ROWS};
use stm32f303::Io;
include!(concat!(env!("OUT_DIR"), "/inputs.rs"));

const _: stm32f303::Pins<ROWS> = STROBES;
const _: stm32f303::Pins<COLS> = INPUTS;
const _: stm32f303::Pins<2> = ROTARY;

pub struct Inputs<P> {
    pins: P,
    previous: u16,
    steps: i8,
}

impl<P: Io> Inputs<P> {
    /// Borrow the same peripheral owner between matrix scans.
    pub fn led_bus(&mut self) -> &mut P
    where
        P: stm32f303::spi::Spi1,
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
            previous,
            steps: 0,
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
        self.previous = ROTARY.levels(self.pins.read(ROTARY.port));
        self.steps = 0;
    }

    /// Decode one full quadrature cycle per detent. A repeated level is
    /// idle, a reversal cancels bounce and a missed edge loses partial travel.
    pub fn rotation(&mut self, knob: &Knob, map: &Map, layer: usize) -> Option<u16> {
        let next = ROTARY.levels(self.pins.read(ROTARY.port));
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
        knob.resolve(map, layer, clockwise)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT, KEYS};
    use stm32f303::Port;

    #[derive(Default)]
    struct Board {
        active: u16,
        switches: [u16; ROWS],
        level: u16,
    }
    impl Io for Board {
        fn pull_up(&mut self, port: Port, mask: u16) {
            assert!(matches!((port, mask), (Port::A, 0x71f) | (Port::C, 0xc000)));
        }
        fn open_drain(&mut self, port: Port, mask: u16) {
            assert_eq!((port, mask), (Port::B, 0x7ff));
        }
        fn drive_low(&mut self, port: Port, mask: u16) {
            assert_eq!(port, Port::B);
            assert_eq!(self.active, 0);
            assert_eq!(mask.count_ones(), 1);
            self.active = mask;
        }
        fn release(&mut self, port: Port, mask: u16) {
            assert_eq!((port, mask), (Port::B, self.active));
            self.active = 0;
        }
        fn read(&mut self, port: Port) -> u16 {
            match port {
                Port::A => !self.switches[self.active.trailing_zeros() as usize],
                Port::C => ((self.level & 1) << 15) | ((self.level >> 1) << 14),
                _ => panic!("read from row pins"),
            }
        }
    }

    #[test]
    fn all_switches_and_chords_follow_real_gpio_order() {
        let mut input = Inputs::new(Board::default(), |us| assert_eq!(us, 100));
        let mut expected = [0; ROWS];
        for key in KEYS {
            let (r, c) = (key.index / COLS, key.index % COLS);
            input.pins.switches[r] |= 1 << [0, 1, 2, 3, 4, 8, 9, 10][c];
            expected[r] |= 1 << c;
            let mut timings = 0;
            assert_eq!(
                input.scan(|us| {
                    assert_eq!(us, [1, 30][timings % 2]);
                    timings += 1;
                }),
                expected,
                "{}",
                key.id
            );
            assert_eq!(timings, 2 * ROWS);
            assert_eq!(input.pins.active, 0);
        }
        input.pins.switches.fill(0);
        assert_eq!(input.scan(|_| {}), [0; ROWS]);
    }

    #[test]
    fn quadrature_reversals_and_changed_parents() {
        let mut input = Inputs::new(
            Board {
                level: 3,
                ..Board::default()
            },
            |_| {},
        );
        let knob = Knob::default();
        let mut map = DEFAULT;
        assert!(map.set_parent(1, 2));
        let mut sample = |state, layer| {
            input.pins.level = state;
            input.rotation(&knob, &map, layer)
        };
        for level in [3, 2, 3, 2, 0, 1] {
            assert_eq!(sample(level, 0), None);
        }
        assert_eq!(sample(3, 0), Some(0xa9));
        for level in [1, 0, 2] {
            assert_eq!(sample(level, 1), None);
        }
        assert_eq!(sample(3, 1), Some(0xac));
        for level in [2, 1, 3, 2, 0] {
            assert_eq!(sample(level, 2), None);
        }
        assert_eq!(sample(1, 2), Some(0xab));
    }
}
