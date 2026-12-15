//! Persistent storage on the SAMD51 NVM.
//!
//! Preferred: SmartEEPROM (hardware wear levelling in the NVM controller),
//! which the Drop bootloader enables through the user-page fuses. If the fuses
//! leave it off, fall back to a page-log store in the last 16 KiB of flash.
//! Either way core sees a plain byte array and puts its keyed, versioned
//! settings store on top, so a board never cares which one it got.
//!
//! We never rewrite the user page ourselves: changing fuses from firmware can
//! brick a board if power drops mid-write.

use crate::hal::pac::Nvmctrl;
use keyboard_core::hw::Storage;

const SEEPROM_ADDR: usize = 0x4400_0000;
const FALLBACK_BASE: usize = 0x0004_0000 - 16 * 1024; // last 16 KiB of 256 KiB flash
const FALLBACK_SIZE: usize = 1024;

pub enum Backend {
    SmartEeprom { size: usize },
    PageLog(crate::storage::pagelog::PageLog<FALLBACK_BASE, FALLBACK_SIZE>),
}

pub struct NvmStorage { nvm: Nvmctrl, backend: Backend }

impl NvmStorage {
    pub fn new(nvm: Nvmctrl) -> Self {
        let st = nvm.seestat().read();
        // SBLK/PSZ -> virtual size table from the datasheet (DS60001507, 25.6.9.4)
        let size = smart_eeprom_size(st.sblk().bits(), st.psz().bits());
        let backend = if size > 0 {
            // Buffered mode: writes land in the page buffer and are committed
            // on `commit()`, not one flash write per byte.
            nvm.seecfg().write(|w| w.wmode().set_bit());
            Backend::SmartEeprom { size }
        } else {
            Backend::PageLog(pagelog::PageLog::mount())
        };
        Self { nvm, backend }
    }

    fn wait_ready(&self) {
        while self.nvm.seestat().read().busy().bit_is_set() {}
    }
}

impl Storage for NvmStorage {
    fn capacity(&self) -> usize {
        match &self.backend { Backend::SmartEeprom { size } => *size, Backend::PageLog(_) => FALLBACK_SIZE }
    }

    fn read(&mut self, offset: usize, buf: &mut [u8]) {
        match &mut self.backend {
            Backend::SmartEeprom { .. } => {
                self.wait_ready();
                for (i, b) in buf.iter_mut().enumerate() {
                    // SAFETY: inside the SmartEEPROM window, bounds checked by core.
                    *b = unsafe { core::ptr::read_volatile((SEEPROM_ADDR + offset + i) as *const u8) };
                }
            }
            Backend::PageLog(log) => log.read(offset, buf),
        }
    }

    fn write(&mut self, offset: usize, data: &[u8]) {
        match &mut self.backend {
            Backend::SmartEeprom { .. } => {
                for (i, &b) in data.iter().enumerate() {
                    self.wait_ready();
                    unsafe { core::ptr::write_volatile((SEEPROM_ADDR + offset + i) as *mut u8, b) };
                }
                self.nvm.ctrlb().write(|w| w.cmdex().key().cmd().sees_flush()); // commit buffer
            }
            Backend::PageLog(log) => log.write(&mut self.nvm, offset, data),
        }
    }
}

fn smart_eeprom_size(sblk: u8, psz: u8) -> usize {
    if sblk == 0 { return 0; }
    const T: [[usize; 4]; 8] = [
        [512, 1024, 2048, 4096], [512, 1024, 2048, 4096], [512, 1024, 2048, 4096], [512, 1024, 2048, 4096],
        [512, 1024, 2048, 4096], [1024, 2048, 4096, 8192], [2048, 4096, 8192, 16384], [4096, 8192, 16384, 32768],
    ];
    T[psz.min(7) as usize][(sblk.min(4) - 1) as usize]
}

pub mod pagelog {
    //! Minimal append-only (offset, value) log over a few flash pages, compacted
    //! when full. Elided here: it is ordinary code with nothing board-specific.
    pub struct PageLog<const BASE: usize, const SIZE: usize> { _p: () }
    impl<const BASE: usize, const SIZE: usize> PageLog<BASE, SIZE> {
        pub fn mount() -> Self { todo!() }
        pub fn read(&mut self, _o: usize, _b: &mut [u8]) { todo!() }
        pub fn write(&mut self, _n: &mut super::Nvmctrl, _o: usize, _d: &[u8]) { todo!() }
    }
}
