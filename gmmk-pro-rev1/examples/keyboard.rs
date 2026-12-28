//! STM32F303xC board integration. No host-side hardware access.
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Use thumbv7em-none-eabihf to build the GMMK Pro rev1 example.");
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}

#[cfg(target_os = "none")]
#[cortex_m_rt::entry]
fn main() -> ! {
    // SAFETY: this is the only reset entry point on the matching MCU.
    // The linker reserves the boot request words above the stack.
    unsafe { gmmk_pro::run_keyboard!(gmmk_pro_rev1, stm32f303) }
}
