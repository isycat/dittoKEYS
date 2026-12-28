//! WB32F3G71x9 system-memory DFU request across a software reset.
use core::ptr::{read_volatile, write_volatile};
use cortex_m::{asm, peripheral::SCB};

const MARKER: *mut u32 = 0x2000_6ff8 as _;
const CSR: *mut u32 = 0x4001_0d00 as _;
const ROM: *const u32 = 0x1fff_e000 as _;
const MAGIC: u32 = 0xdead_beef;

/// Consume a software reset request once, before touching clocks or USB.
///
/// # Safety
/// Caller must run at reset on WB32F3G71x9 and reserve the last eight
/// bytes of SRAM across resets. No interrupts may be configured yet.
pub unsafe fn enter_if_requested() {
    // SAFETY: CSR and the retained words are reserved by the caller.
    let requested = unsafe {
        let flags = read_volatile(CSR);
        write_volatile(0x4001_0cc8 as *mut u32, 1);
        let requested = flags & (1 << 3) != 0
            && read_volatile(MARKER) == MAGIC
            && read_volatile(MARKER.add(1)) == !MAGIC;
        write_volatile(MARKER, 0);
        write_volatile(MARKER.add(1), 0);
        requested
    };
    if requested {
        // SAFETY: WB32F3G71x9 ROM vectors, entered at reset with no
        // active timers or pending peripheral IRQs.
        unsafe { asm::bootload(ROM) }
    }
}

/// # Safety
/// Requires the same memory reservation and startup hook as
/// [enter_if_requested]. Call only for an explicit local bootloader action.
pub unsafe fn request() -> ! {
    // SAFETY: the retained words are outside the stack and data region.
    unsafe {
        write_volatile(MARKER.add(1), !MAGIC);
        write_volatile(MARKER, MAGIC);
    }
    asm::dsb();
    SCB::sys_reset()
}
