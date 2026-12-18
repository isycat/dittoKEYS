//! RP2350 bank 0 is split across the low and high SIO registers.
//! Bits 16 and above in the high register are never keyboard pins.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
use rp2_matrix::Lines;
pub use rp2_matrix::Matrix;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Package {
    A,
    B,
}
impl Package {
    pub const fn supports(self, pins: u64) -> bool {
        pins >> match self {
            Self::A => 30,
            Self::B => 48,
        } == 0
    }
}
const BASE: usize = 0xd000_0000;
const IN: usize = BASE + 0x04;
const OUT_CLR: usize = BASE + 0x20;
const OE_SET: usize = BASE + 0x38;
const OE_CLR: usize = BASE + 0x40;

fn halves(mask: u64, mut visit: impl FnMut(usize, u32)) {
    if mask as u32 != 0 {
        visit(0, mask as u32);
    }
    if mask >> 32 != 0 {
        visit(4, (mask >> 32) as u32);
    }
}
struct Sio;
impl Sio {
    fn write(&mut self, base: usize, mask: u64) {
        halves(mask, |offset, bits| unsafe {
            core::ptr::write_volatile((base + offset) as *mut u32, bits)
        });
    }
}
impl Lines for Sio {
    fn release(&mut self, mask: u64) {
        self.write(OE_CLR, mask)
    }
    fn clear(&mut self, mask: u64) {
        self.write(OUT_CLR, mask)
    }
    fn drive_low(&mut self, pin: u8) {
        self.write(OE_SET, 1 << pin)
    }
    fn levels(&mut self, mask: u64) -> u64 {
        let mut sample = 0;
        halves(mask, |offset, bits| {
            let value = unsafe { core::ptr::read_volatile((IN + offset) as *const u32) };
            sample |= u64::from(value & bits) << (8 * offset);
        });
        sample
    }
}

/// # Safety
/// Run exclusively on the stated RP2350 package with SIO access permitted.
/// Both cores must leave the selected pins to this driver. Select SIO with
/// input enabled, pull-ups, outputs disabled, no pad overrides and active-low
/// switches. Supply a real microsecond delay.
pub unsafe fn scan<const R: usize, const C: usize>(
    package: Package,
    matrix: &Matrix<R, C>,
    delay_us: impl FnMut(u32),
) -> [u32; R] {
    assert!(package.supports(matrix.pins()));
    matrix.scan(&mut Sio, delay_us)
}

#[test]
fn respects_package_limits_and_skips_empty_halves() {
    assert!(Package::A.supports(1 << 29));
    assert!(!Package::A.supports(1 << 30));
    assert!(Package::B.supports(1 << 47));
    assert!(!Package::B.supports(1 << 48));
    let mut halves_seen = [0; 2];
    halves((1 << 47) | (1 << 31), |off, bits| {
        halves_seen[off / 4] = bits
    });
    assert_eq!(halves_seen, [0x80000000, 0x8000]);
    halves(1 << 32, |off, bits| assert_eq!((off, bits), (4, 1)));
}
