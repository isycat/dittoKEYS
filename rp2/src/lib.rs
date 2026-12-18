//! Compile-time matrix geometry. GPIO function selection and pull-ups
//! belong to board startup. No allocation or whole-bank output writes.
#![cfg_attr(not(feature = "build"), no_std)]
#![forbid(unsafe_code)]

#[cfg(feature = "build")]
mod build;
#[cfg(feature = "build")]
pub mod flash;
#[cfg(feature = "build")]
pub use build::{available_pins, inputs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Matrix<const R: usize, const C: usize> {
    rows: [u8; R],
    cols: [u8; C],
    settle_us: u32,
    release_us: u32,
    pins: u64,
}

pub trait Lines {
    fn release(&mut self, mask: u64);
    fn clear(&mut self, mask: u64);
    fn drive_low(&mut self, pin: u8);
    fn levels(&mut self, mask: u64) -> u64;
}

impl<const R: usize, const C: usize> Matrix<R, C> {
    /// GPIOs are numbered in bank 0. A pin cannot occupy both axes.
    pub const fn new(rows: [u8; R], cols: [u8; C], settle_us: u32, release_us: u32) -> Self {
        assert!(R > 0 && C > 0 && C <= 32 && R + C <= 48 && settle_us > 0);
        let mut i = 0;
        let mut pins = 0u64;
        while i < R + C {
            let pin = if i < R { rows[i] } else { cols[i - R] };
            assert!(pin < 48 && pins & (1 << pin) == 0);
            pins |= 1 << pin;
            i += 1;
        }
        Self {
            rows,
            cols,
            settle_us,
            release_us,
            pins,
        }
    }
    pub const fn pins(&self) -> u64 {
        self.pins
    }
    pub fn scan(&self, io: &mut impl Lines, mut delay_us: impl FnMut(u32)) -> [u32; R] {
        let strobe = self.rows.iter().fold(0u64, |m, &n| m | (1 << n));
        io.release(self.pins);
        io.clear(strobe);
        let mut samples = [0; R];
        for (row, &pin) in samples.iter_mut().zip(&self.rows) {
            io.drive_low(pin);
            delay_us(self.settle_us);
            let low = !io.levels(self.pins ^ strobe);
            io.release(1 << pin);
            for (col, &gpio) in self.cols.iter().enumerate() {
                *row |= (((low >> gpio) & 1) as u32) << col;
            }
            if self.release_us != 0 {
                delay_us(self.release_us);
            }
        }
        samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Peer {
        output: u64,
        cleared: u64,
        cycle: usize,
    }
    impl Lines for Peer {
        fn release(&mut self, mask: u64) {
            self.output &= !mask
        }
        fn clear(&mut self, mask: u64) {
            self.cleared |= mask
        }
        fn drive_low(&mut self, pin: u8) {
            assert_eq!(self.output, 0);
            assert_ne!(self.cleared & (1 << pin), 0);
            self.output = 1 << pin;
        }
        fn levels(&mut self, mask: u64) -> u64 {
            assert_eq!(mask, (1 << 47) | (1 << 0) | (1 << 31));
            self.cycle += 1;
            if self.output == 1 << 32 {
                !((1 << 47) | (1 << 31))
            } else {
                assert_eq!(self.output, 1 << 1);
                !1
            }
        }
    }
    #[test]
    fn reads_physical_columns_in_board_order_and_releases_rows() {
        let matrix = Matrix::new([32, 1], [47, 0, 31], 3, 1);
        let mut io = Peer::default();
        let mut i = 0;
        let rows = matrix.scan(&mut io, |us| {
            assert_eq!(us, [3, 1, 3, 1][i]);
            i += 1;
        });
        assert_eq!((rows, io.output, io.cycle, i), ([5, 2], 0, 2, 4));
    }
    #[test]
    #[should_panic]
    fn refuses_aliased_pins() {
        Matrix::new([2], [1, 2], 1, 0);
    }
}
