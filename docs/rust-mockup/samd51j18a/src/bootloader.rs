//! Jump to the bootloader (Fn+Esc, QK_BOOT equivalent).

use crate::hal::pac::Wdt;
use keyboard_core::hw::Bootloader as _;

pub struct Bootloader { wdt: Wdt }

impl Bootloader { pub fn new(wdt: Wdt) -> Self { Self { wdt } } }

impl keyboard_core::hw::Bootloader for Bootloader {
    fn jump(&mut self) -> ! {
        #[cfg(feature = "boot-massdrop")]
        {
            // The Drop/Massdrop bootloader v2.18 (Jun 22 2018) only stays in
            // programming mode if it finds this magic word at the top of RAM.
            // Later versions check for a watchdog reset instead. Detect which
            // one we have by its version string in ROM, like the QMK port did.
            const VER_ADDR: *const u8 = 0x21A0 as *const u8;
            const VER_RAM_METHOD: &[u8] = b"v2.18Jun 22 2018 17:28:08";
            let rom = unsafe { core::slice::from_raw_parts(VER_ADDR, VER_RAM_METHOD.len()) };
            if rom == VER_RAM_METHOD {
                unsafe extern "C" { static _eram: u32; }
                let magic = unsafe { (core::ptr::addr_of!(_eram) as *mut u32).sub(1) };
                unsafe { magic.write_volatile(0x3B9A_CA00) };
                cortex_m::peripheral::SCB::sys_reset();
            }
        }
        #[cfg(feature = "boot-uf2")]
        {
            // UF2 bootloader: double-tap magic at the top of RAM.
            unsafe { (0x2002_FFFC as *mut u32).write_volatile(0xF01669EF) };
            cortex_m::peripheral::SCB::sys_reset();
        }
        // Watchdog reset: shortest period, then wait for it.
        self.wdt.ctrla().write(|w| w.enable().clear_bit());
        while self.wdt.syncbusy().read().enable().bit_is_set() {}
        self.wdt.config().write(|w| w.per().cyc8());
        self.wdt.ctrla().write(|w| w.enable().set_bit());
        loop { cortex_m::asm::nop() }
    }
}
