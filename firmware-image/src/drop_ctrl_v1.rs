//! Drop CTRL v1. The application starts after the 16 KiB SAM-BA loader.
//! See isycat/memory.x and samd51j18a/src/{bootloader,storage}.rs.
use super::*;
use alloc::vec;

pub const APPLICATION: Range<u32> = 0x4000..0x38000;
pub const SRAM: Range<u32> = 0x2000_0000..0x2002_0000;
const STACK: u32 = SRAM.end - 8;
const TABLE: usize = (16 + 136) * 4; // Cortex-M exceptions plus SAMD51J PAC interrupts.
const CAPACITY: usize = (APPLICATION.end - APPLICATION.start) as usize;

/// Check the actual board's SEESTAT.SBLK before use. The linker always
/// reserves at least 32 KiB. Larger SmartEEPROM configurations may own more.
pub fn check_reservation(size: usize, sblk: u8) -> Result<(), Error> {
    if sblk > 7 || !(TABLE + 2..=CAPACITY).contains(&size) {
        return Err(Error::Flash);
    }
    let available = 256 * 1024 - 2 * 8192 * usize::from(sblk);
    if APPLICATION.start as usize + size > available {
        return Err(Error::Flash);
    }
    Ok(())
}

/// Structural check of a raw application, including an original QMK binary.
/// A raw image has no segment metadata or authoritative board identity.
pub fn check_binary(bytes: &[u8]) -> Result<Vectors, Error> {
    vectors(bytes, |_| true)
}

fn vectors(bytes: &[u8], executable: impl Fn(u32) -> bool) -> Result<Vectors, Error> {
    check_reservation(bytes.len(), 0)?;
    let stack = word(bytes, 0);
    if stack <= SRAM.start || stack > STACK || !stack.is_multiple_of(8) {
        return Err(Error::Stack);
    }
    for i in 1..TABLE / 4 {
        let value = word(bytes, i * 4);
        // Core reserved entries must be zero. The v12 vendor table also
        // supplies a default handler for some unused external interrupts.
        if matches!(i, 7..=10 | 13) {
            if value != 0 {
                return Err(Error::Vector(i));
            }
            continue;
        }
        if value == 0 && matches!(i,58..=60|86..=95|100|129|130|149) {
            continue;
        }
        let pc = value & !1;
        if value & 1 == 0
            || pc < APPLICATION.start + TABLE as u32
            || pc > APPLICATION.start + bytes.len() as u32 - 2
            || !executable(pc)
        {
            return Err(Error::Vector(i));
        }
        let start = (pc - APPLICATION.start) as usize;
        if bytes[start..start + 2] == [255, 255] {
            return Err(Error::Vector(i));
        }
    }
    Ok(Vectors {
        stack,
        reset: word(bytes, 4),
    })
}

/// Validate a linked Rust image and extract exactly its flash payload.
/// Initialized data runs in RAM but loads from flash. Zero-filled RAM and
/// debug sections do not occupy space in the binary.
pub fn from_elf(file: &[u8]) -> Result<Image, Error> {
    let elf = Elf::parse(file)?;
    let mut loads = Vec::new();
    let mut end = APPLICATION.start;
    for s in &elf.segments {
        if SRAM.contains(&s.memory.start) {
            if s.memory.end > STACK || s.executable || !s.writable {
                return Err(Error::Ram);
            }
            if s.bytes.is_empty() {
                if s.physical != s.memory.start {
                    return Err(Error::Ram);
                }
                continue;
            }
        } else if s.memory.start != s.physical || s.memory.len() != s.bytes.len() || s.writable {
            return Err(Error::Segment);
        }
        let limit = s
            .physical
            .checked_add(s.bytes.len() as u32)
            .ok_or(Error::Flash)?;
        let range = s.physical..limit;
        if range.start < APPLICATION.start || range.end > APPLICATION.end {
            return Err(Error::Flash);
        }
        if loads.iter().any(|other| overlap(other, &range)) {
            return Err(Error::Overlap);
        }
        end = end.max(limit);
        loads.push(range);
    }
    if !elf.segments.iter().any(|s| {
        s.physical == APPLICATION.start && s.memory.start == s.physical && s.bytes.len() >= TABLE
    }) {
        return Err(Error::Flash);
    }
    let mut bytes = vec![0xff; (end - APPLICATION.start) as usize];
    for s in &elf.segments {
        if !s.bytes.is_empty() {
            let i = (s.physical - APPLICATION.start) as usize;
            bytes[i..i + s.bytes.len()].copy_from_slice(s.bytes);
        }
    }
    let vectors = vectors(&bytes, |pc| {
        elf.segments
            .iter()
            .any(|s| s.executable && s.memory.contains(&pc) && s.memory.contains(&(pc + 1)))
    })?;
    // Rust reserves two words above the stack for the legacy loader cookie.
    // QMK's raw image has a different stack layout, checked separately above.
    if vectors.stack != STACK {
        return Err(Error::Stack);
    }
    if vectors.reset != elf.entry {
        return Err(Error::Entry);
    }
    Ok(Image {
        address: APPLICATION.start,
        vectors,
        bytes,
    })
}
