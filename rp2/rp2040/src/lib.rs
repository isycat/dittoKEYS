//! RP2040 bank 0. Only use the atomic clear/set aliases for outputs.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]
use rp2_matrix::Lines;
pub use rp2_matrix::Matrix;
const BASE: usize = 0xd000_0000;
const IN: usize = BASE + 0x04;
const OUT_CLR: usize = BASE + 0x18;
const OE_SET: usize = BASE + 0x24;
const OE_CLR: usize = BASE + 0x28;

struct Sio;
impl Lines for Sio {
    fn release(&mut self, mask: u64) {
        unsafe { core::ptr::write_volatile(OE_CLR as *mut u32, mask as u32) }
    }
    fn clear(&mut self, mask: u64) {
        unsafe { core::ptr::write_volatile(OUT_CLR as *mut u32, mask as u32) }
    }
    fn drive_low(&mut self, pin: u8) {
        unsafe { core::ptr::write_volatile(OE_SET as *mut u32, 1u32 << pin) }
    }
    fn levels(&mut self, _: u64) -> u64 {
        unsafe { core::ptr::read_volatile(IN as *const u32) as u64 }
    }
}

pub const fn supports(pins: u64) -> bool {
    pins >> 30 == 0
}

/// Scan a matrix after board startup.
///
/// # Safety
/// Run exclusively on RP2040. Both cores must leave the matrix pins to
/// this driver. Select SIO with input enabled, pull-ups, outputs disabled,
/// no pad overrides, and active-low switches. Supply a real microsecond delay.
pub unsafe fn scan<const R: usize, const C: usize>(
    matrix: &Matrix<R, C>,
    delay_us: impl FnMut(u32),
) -> [u32; R] {
    assert!(supports(matrix.pins()));
    matrix.scan(&mut Sio, delay_us)
}

#[test]
fn bank_zero_only() {
    assert!(supports(1 << 29));
    assert!(!supports(1 << 30));
}
