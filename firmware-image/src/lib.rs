//! Offline firmware validation and extraction. The optional loader-test
//! feature also drives a caller-supplied SAM-BA transport.
//! These checks establish address and vector consistency only. They cannot
//! authenticate an image or identify the keyboard connected to a computer.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
use alloc::vec::Vec;
use core::ops::Range;

pub mod drop_ctrl_v1;
pub mod gmmk_pro;
pub mod samba;
pub mod uf2;
pub mod update;

#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    pub address: u32,
    pub vectors: Vectors,
    /// Contiguous application bytes with erased flash (0xff) in any gaps.
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vectors {
    pub stack: u32,
    pub reset: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Elf,
    Segment,
    Overlap,
    Flash,
    Ram,
    Stack,
    Vector(usize),
    Entry,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Elf => "expected a complete linked ARM ELF32 little-endian executable",
            Self::Segment => "unsupported or malformed load segment",
            Self::Overlap => "overlapping memory ranges",
            Self::Flash => {
                "application exceeds the allowed flash range or lacks a vector table at its start"
            }
            Self::Ram => "RAM segment outside usable SRAM",
            Self::Stack => "invalid initial stack pointer",
            Self::Vector(i) => return write!(f, "invalid interrupt vector {i}"),
            Self::Entry => "ELF entry point differs from the reset handler",
        })
    }
}
impl core::error::Error for Error {}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

struct Segment<'a> {
    memory: Range<u32>,
    physical: u32,
    bytes: &'a [u8],
    executable: bool,
    writable: bool,
}

struct Elf<'a> {
    entry: u32,
    segments: Vec<Segment<'a>>,
}

impl<'a> Elf<'a> {
    fn parse(file: &'a [u8]) -> Result<Self, Error> {
        let half = |i: usize| u16::from_le_bytes([file[i], file[i + 1]]);
        if file.len()<52 || &file[..7]!=b"\x7fELF\x01\x01\x01"
            || half(16)!=2 || half(18)!=40 || word(file,20)!=1
            || word(file,36)!=0x0500_0400 // EABI5, Cortex-M hard-float build
            || half(40)!=52 || half(42)!=32
        {
            return Err(Error::Elf);
        }
        let offset = word(file, 28) as usize;
        // Stripped images may have no section table. If present, it must fit.
        let sections = word(file, 32) as usize;
        let section_count = usize::from(half(48));
        if (sections != 0 || section_count != 0)
            && (sections < 52
                || section_count == 0
                || half(46) != 40
                || sections
                    .checked_add(section_count * 40)
                    .is_none_or(|end| end > file.len()))
        {
            return Err(Error::Elf);
        }
        let count = usize::from(half(44));
        if offset < 52 || !offset.is_multiple_of(4) || !(1..=64).contains(&count) {
            return Err(Error::Elf);
        }
        let end = offset.checked_add(count * 32).ok_or(Error::Elf)?;
        let headers = file.get(offset..end).ok_or(Error::Elf)?;
        let mut segments: Vec<Segment<'a>> = Vec::new();
        for header in headers.as_chunks::<32>().0 {
            let h = |i| word(header, i);
            match h(0) {
                0 | 0x6474_e551 => continue, // PT_NULL, PT_GNU_STACK
                1 => (),                     // PT_LOAD
                _ => return Err(Error::Segment),
            }
            let (start, address, physical, size, length, flags, align) =
                (h(4), h(8), h(12), h(16), h(20), h(24), h(28));
            if size > length
                || !matches!(flags, 4..=6)
                || align > 1 && (!align.is_power_of_two() || address % align != start % align)
                || size > 0 && (start as usize) < end
            {
                return Err(Error::Segment);
            }
            if length == 0 {
                continue;
            }
            let memory = address..address.checked_add(length).ok_or(Error::Segment)?;
            let limit = start.checked_add(size).ok_or(Error::Segment)?;
            let bytes = file
                .get(start as usize..limit as usize)
                .ok_or(Error::Segment)?;
            if segments.iter().any(|s| overlap(&memory, &s.memory)) {
                return Err(Error::Overlap);
            }
            segments.push(Segment {
                memory,
                physical,
                bytes,
                executable: flags & 1 != 0,
                writable: flags & 2 != 0,
            });
        }
        Ok(Self {
            entry: word(file, 24),
            segments,
        })
    }
}

fn overlap(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start < b.end && b.start < a.end
}
