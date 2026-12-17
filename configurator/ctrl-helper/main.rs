//! Drop CTRL v1 SAM-BA RAM helper. Invoked by the monitor, not a reset handler.
//! Uses the same SRAM base, entry vectors and mailbox location as mdloader.
//! Never accepts arbitrary destination buffers, fuse operations or unlocks.
#![no_std]
#![no_main]

use core::{
    arch::{asm, naked_asm},
    ptr::{read_volatile, write_volatile},
};
const NVM: usize = 0x41004000;
const MAIL: usize = 0x20018040;
const BUFFER: usize = 0x20019000;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {
        core::hint::spin_loop()
    }
}

// The monitor can enter on an unaligned stack. Preserve the caller's stack,
// interrupt mask and link register across an ordinary AAPCS Rust call.
#[unsafe(naked)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn entry() {
    naked_asm!(
        "mov r0, sp","mrs r1, PRIMASK","cpsid i","bic r2, r0, #7",
        "mov sp, r2","push {{r0,r1,r4,lr}}","bl {run}",
        "pop {{r0,r1,r4,lr}}","mov sp,r0","msr PRIMASK,r1","bx lr",run=sym run);
}

// The bootloader starts at physical address zero. Use a word load so zero
// is never passed to a Rust pointer operation.
fn word(address: usize) -> u32 {
    let value: u32;
    unsafe {
        asm!("ldr {}, [{}]",out(reg) value,in(reg) address, options(nostack,preserves_flags))
    };
    value
}
fn half(offset: usize) -> u16 {
    unsafe { read_volatile((NVM + offset) as *const u16) }
}
fn store(address: usize, value: u32) {
    unsafe { write_volatile(address as *mut u32, value) }
}
fn mail(i: usize) -> u32 {
    word(MAIL + 4 * i)
}
fn reply(i: usize, v: u32) {
    store(MAIL + 4 * i, v)
}
fn ready(loaded: bool) -> bool {
    wait(loaded, 12_000_000)
}
fn wait(loaded: bool, polls: u32) -> bool {
    for _ in 0..polls {
        let v = half(0x12);
        if v & 1 == 0 {
            continue;
        }
        return matches!(v & 0xf30, 0xd10 | 0xf10)
            && v & 15 == if loaded { 5 } else { 1 }
            && half(0x10) & 0x2fe == 0;
    }
    false
}
#[cfg(not(read_only))]
fn command(code: u16) -> bool {
    unsafe {
        write_volatile((NVM + 4) as *mut u16, code);
        asm!("dsb", "isb", options(nostack))
    };
    // At 120 MHz even one cycle per poll exceeds the 3 ms maximum
    // page write time. Keep the larger budget for a 200 ms block erase.
    wait(false, if code == 0xa501 { 12_000_000 } else { 500_000 })
}
#[cfg(not(read_only))]
fn writable(addr: usize) -> bool {
    half(0) & 0xc030 == 0xc000 && half(0x0e) == 0 && word(NVM + 0x18) & (1 << (addr / 8192)) != 0
}
#[cfg(not(read_only))]
fn batch(addr: usize, n: usize) -> u32 {
    // Reflected IEEE CRC-32. Little-endian words feed low bytes first.
    // Check the entire transfer before even clearing the page buffer.
    let mut crc = !0u32;
    for i in (0..n).step_by(4) {
        crc ^= word(BUFFER + i);
        for _ in 0..32 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    if !crc != mail(8) {
        return 7;
    }
    for i in (0..n).step_by(4) {
        if word(addr + i) != u32::MAX {
            return 10;
        }
    }
    for offset in (0..n).step_by(512) {
        let page = addr + offset;
        if !writable(page) || !wait(false, 500_000) {
            return 4;
        }
        if !command(0xa515) {
            return 6;
        }
        for i in (0..512).step_by(4) {
            store(page + i, word(BUFFER + offset + i));
            if word(NVM + 0x14) != (page + i) as u32 {
                return 7;
            }
        }
        if !wait(true, 500_000) || word(NVM + 0x14) != (page + 508) as u32 {
            return 7;
        }
        if !command(0xa503) {
            return 8;
        }
        for i in (0..512).step_by(4) {
            if word(page + i) != word(BUFFER + offset + i) {
                return 11;
            }
        }
        if !wait(false, 500_000) {
            return 3;
        }
    }
    0
}
fn perform(cmd: u32) -> u32 {
    let n = mail(3) as usize;
    let addr = mail(4) as usize;
    if mail(2) != BUFFER as u32
        || mail(5) != !(addr as u32)
        || mail(6) != !(n as u32)
        || mail(7) != !cmd
        || n == 0
        || n > 8192
        || (addr | n) & 3 != 0
        || addr > 0x40000 - n
    {
        return 1;
    }
    let blocks = (word(NVM + 0x2c) >> 8) & 15;
    if blocks > 7
        || addr + n > 0x40000 - blocks as usize * 16384
        || word(NVM + 8) != 0x80060200
        || word(0x41002018) & 0xfffff0ff != 0x60060006
        || !ready(false)
    {
        return 2;
    }
    let mut checksum = 0u32;
    if cmd == 3 {
        for i in (0..n).step_by(4) {
            let v = word(addr + i);
            store(BUFFER + i, v);
            checksum = checksum.rotate_left(5) ^ v;
        }
        reply(8, checksum);
        return if ready(false) { 0 } else { 3 };
    }
    #[cfg(read_only)]
    {
        9
    }
    #[cfg(not(read_only))]
    {
        if addr < 0x4000 || addr + n > 0x38000 || !writable(addr) {
            return 4;
        }
        match cmd {
            0x20 if addr > 0x4000 && (addr | n) % 512 == 0 && addr % 8192 + n <= 8192 => {
                batch(addr, n)
            }
            0x13 if n == 8192 && addr % 8192 == 0 => {
                store(NVM + 0x14, addr as u32);
                if word(NVM + 0x14) == addr as u32 && command(0xa501) {
                    0
                } else {
                    5
                }
            }
            2 if n == 512 && addr % 512 == 0 => {
                if !command(0xa515) {
                    return 6;
                }
                for i in (0..512).step_by(4) {
                    let v = word(BUFFER + i);
                    checksum = checksum.rotate_left(5) ^ v;
                    store(addr + i, v);
                }
                if checksum != mail(8) || !ready(true) || word(NVM + 0x14) != (addr + 508) as u32 {
                    return 7;
                }
                if command(0xa503) { 0 } else { 8 }
            }
            _ => 9,
        }
    }
}
extern "C" fn run() {
    let cmd = mail(0);
    let status = perform(cmd);
    reply(2, if status == 0 { mail(3) } else { 0 });
    reply(1, status);
    reply(0, !cmd);
    unsafe { asm!("dsb", options(nostack)) };
}
