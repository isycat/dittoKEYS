//! Compile only. Exercise the generated constants with actual monomorphized scans.
#![no_std]
mod small {
    include!(concat!(env!("OUT_DIR"), "/rp2040.rs"));
}
mod large {
    include!(concat!(env!("OUT_DIR"), "/rp2350.rs"));
}

/// # Safety
/// Requires RP2040 with the fixture pins configured per rp2040::scan.
pub unsafe fn small_scan(delay: fn(u32)) -> [u32; 2] {
    unsafe { rp2040::scan(&small::MATRIX, delay) }
}

/// # Safety
/// Requires RP2350B with the fixture pins configured per rp2350::scan.
pub unsafe fn large_scan(delay: fn(u32)) -> [u32; 2] {
    unsafe { rp2350::scan(large::PACKAGE, &large::MATRIX, delay) }
}
#[test]
fn dimensions_and_package_are_preserved() {
    assert_eq!(small::MATRIX.pins(), 0x2000000e);
    assert_eq!(large::PACKAGE, rp2350::Package::B);
    assert_eq!(large::MATRIX.pins(), (1 << 47) | (1 << 32) | 0x4c);
}
