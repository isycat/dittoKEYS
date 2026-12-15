//! Drop SAM-BA entry. The 2018 loader resumes its application on a system
//! reset, so that variant needs both a request and a reset-time handoff.
//! See QMK 0.26.11 md_boot.c and startup.c, and CTRL v12's reset vector.

#[cfg(any(test, target_os = "none"))]
const LEGACY: &[u8] = b"v2.18Jun 22 2018 17:28:08";

#[cfg(any(test, target_os = "none"))]
fn legacy(mut read: impl FnMut(usize) -> u8) -> bool {
    LEGACY.iter().enumerate().all(|(i, &b)| read(i) == b)
}

/// Declare once in the application. The linker must reserve the top eight
/// SRAM bytes for the reset cookie. This hook runs before Rust initializes
/// RAM. It never uses the stack, reads application globals or calls Rust.
#[cfg(target_os = "none")]
#[macro_export]
macro_rules! massdrop_reset_hook {
    () => {
        core::arch::global_asm!(
            r#"
            .section .text.__pre_init,"ax",%progbits
            .thumb
            .global __pre_init
            .type __pre_init,%function
            .thumb_func
            __pre_init:
                ldr r0, =0x2001fffc
                ldr r1, [r0]
                ldr r2, =0x3b9aca00
                cmp r1, r2
                bne 4f
                movs r1, #0
                str r1, [r0]
                // Verify the exact ROM again before using its private entry.
                adr r0, 5f
                ldr r1, =0x21a0
            2:
                ldrb r2, [r0], #1
                cbz r2, 3f
                ldrb r3, [r1], #1
                cmp r2, r3
                beq 2b
                b 4f
            3:
                ldr r0, =0xe000ed08
                movs r1, #0
                str r1, [r0]
                dsb
                isb
                ldr r0, =0x20008818
                msr msp, r0
                ldr r0, =0x1267
                bx r0
            4:
                bx lr
                .balign 4
            5:
                .asciz "v2.18Jun 22 2018 17:28:08"
                .balign 4
                .ltorg
                .size __pre_init, .-__pre_init
                .previous
            "#
        );
    };
}

/// Request loader mode. This never programs flash or changes fuses.
#[cfg(target_os = "none")]
pub fn jump() -> ! {
    use cortex_m::peripheral::SCB;
    cortex_m::interrupt::disable();
    // SAFETY: this read-only version field lies inside the Drop loader.
    if legacy(|i| unsafe { ((0x21a0 + i) as *const u8).read_volatile() }) {
        // SAFETY: memory.x reserves these bytes above the initial stack.
        unsafe { ((crate::RAM_END - 4) as *mut u32).write_volatile(0x3b9aca00) };
        cortex_m::asm::dsb();
        SCB::sys_reset()
    }
    // SAFETY: interrupts are off and execution never returns to the application.
    let watchdog = unsafe { &*crate::hal::pac::Wdt::ptr() };
    watchdog.ctrla().modify(|_, w| w.enable().clear_bit());
    while watchdog.syncbusy().read().enable().bit_is_set()
        || watchdog.ctrla().read().enable().bit_is_set()
    {}
    watchdog.config().write(|w| w.window().cyc8().per().cyc8());
    watchdog.ewctrl().write(|w| w.ewoffset().cyc8());
    watchdog.ctrla().modify(|_, w| w.enable().set_bit());
    loop {
        core::hint::spin_loop()
    }
}

#[test]
fn legacy_handoff_requires_a_complete_version_match() {
    assert!(legacy(|i| LEGACY[i]));
    for changed in 0..LEGACY.len() {
        assert!(!legacy(|i| LEGACY[i] ^ u8::from(i == changed)));
    }
}
