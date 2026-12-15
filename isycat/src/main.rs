#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]
#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Select thumbv7em-none-eabihf to build the CTRL application.");
}
#[cfg(target_os = "none")]
mod firmware;
#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}
#[cfg(target_os = "none")]
isycat::board::mcu::massdrop_reset_hook!();
