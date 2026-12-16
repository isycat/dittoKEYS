//! Offline UF2 for a contiguous RP2 flash binary. No device discovery or I/O.
//!
//! Uses the [Pico SDK block layout and family IDs](https://github.com/raspberrypi/pico-sdk/blob/master/src/common/boot_uf2_headers/include/boot/uf2.h)
//! and [picotool's binary conversion](https://github.com/raspberrypi/picotool/blob/master/elf2uf2/elf2uf2.cpp)
//! with 256-byte zero-padded pages. Only ordinary single-family blocks are
//! accepted. Boards requiring an RP2350-E10 absolute block need separate
//! handling with a known unpartitioned sector.
//!
//! The caller supplies a trusted, already linked binary and the board's
//! allowed XIP window. This does not validate boot metadata, signatures,
//! actual flash size, partition selection or physical address translation.

use alloc::vec::Vec;
use core::ops::Range;

const BLOCK: usize = 512;
const PAGE: usize = 256;
const SECTOR: u32 = 4096;
const START0: u32 = 0x0a32_4655;
const START1: u32 = 0x9e5d_5157;
const FAMILY_PRESENT: u32 = 0x2000;
const END: u32 = 0x0ab1_6f30;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Family {
    Rp2040 = 0xe48b_ff56,
    Rp2350ArmSecure = 0xe48b_ff59,
    Rp2350RiscV = 0xe48b_ff5a,
    Rp2350ArmNonSecure = 0xe48b_ff5b,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Target {
    pub family: Family,
    /// Entire sectors available to this application, excluding reserved data.
    /// The first byte of the binary maps to `flash.start`.
    pub flash: Range<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Flash,
    BinaryLength,
    Allocation,
    FileLength,
    Header(usize),
    Family(usize),
    Address(usize),
    Sequence(usize),
    Contents(usize),
}

impl Target {
    fn pages(&self, len: usize) -> Result<usize, Error> {
        let Range { start, end } = self.flash;
        // Only the first 16 MiB XIP window. Require whole erase sectors
        // so neither partial boundary page can share a sector with settings.
        if start < 0x1000_0000
            || end > 0x1100_0000
            || start >= end
            || start % SECTOR != 0
            || end % SECTOR != 0
        {
            return Err(Error::Flash);
        }
        if len == 0 || len > (end - start) as usize {
            return Err(Error::BinaryLength);
        }
        // At most 65,536 blocks, so a complete file fits in 32 MiB.
        Ok(len.div_ceil(PAGE))
    }

    /// Package a binary from the beginning of the application window.
    pub fn encode(&self, binary: &[u8]) -> Result<Vec<u8>, Error> {
        let pages = self.pages(binary.len())?;
        let mut output = Vec::new();
        output
            .try_reserve_exact(pages * BLOCK)
            .map_err(|_| Error::Allocation)?;
        for (index, page) in binary.chunks(PAGE).enumerate() {
            let mut block = [0; BLOCK];
            let fields = [
                START0,
                START1,
                FAMILY_PRESENT,
                self.flash.start + (index * PAGE) as u32,
                PAGE as u32,
                index as u32,
                pages as u32,
                self.family as u32,
            ];
            for (dst, field) in block.chunks_exact_mut(4).zip(fields) {
                dst.copy_from_slice(&field.to_le_bytes());
            }
            block[32..32 + page.len()].copy_from_slice(page);
            block[508..].copy_from_slice(&END.to_le_bytes());
            output.extend_from_slice(&block);
        }
        Ok(output)
    }

    /// Verify every block against a trusted input without allocating from
    /// any file-supplied sizes. Reject extra blocks, extensions and reordering.
    pub fn verify(&self, binary: &[u8], uf2: &[u8]) -> Result<(), Error> {
        let pages = self.pages(binary.len())?;
        if uf2.len() != pages * BLOCK {
            return Err(Error::FileLength);
        }
        for (index, (page, block)) in binary.chunks(PAGE).zip(uf2.chunks_exact(BLOCK)).enumerate() {
            let word = |offset| crate::word(block, offset);
            if word(0) != START0
                || word(4) != START1
                || word(508) != END
                || word(8) != FAMILY_PRESENT
                || word(16) != PAGE as u32
            {
                return Err(Error::Header(index));
            }
            if word(28) != self.family as u32 {
                return Err(Error::Family(index));
            }
            if word(20) != index as u32 || word(24) != pages as u32 {
                return Err(Error::Sequence(index));
            }
            if word(12) != self.flash.start + (index * PAGE) as u32 {
                return Err(Error::Address(index));
            }
            let end = 32 + page.len();
            if &block[32..end] != page || block[end..508].iter().any(|&byte| byte != 0) {
                return Err(Error::Contents(index));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: Target = Target {
        family: Family::Rp2040,
        flash: 0x1000_2000..0x1000_3000,
    };

    #[test]
    fn exact_two_block_layout_and_final_padding() {
        let binary = [0x81; 257];
        let file = TARGET.encode(&binary).unwrap();
        assert_eq!(file.len(), 1024);
        for (i, block) in file.chunks_exact(512).enumerate() {
            assert_eq!(
                &block[..32],
                &[
                    0x55,
                    0x46,
                    0x32,
                    0x0a,
                    0x57,
                    0x51,
                    0x5d,
                    0x9e,
                    0,
                    0x20,
                    0,
                    0,
                    0,
                    0x20 + i as u8,
                    0,
                    0x10,
                    0,
                    1,
                    0,
                    0,
                    i as u8,
                    0,
                    0,
                    0,
                    2,
                    0,
                    0,
                    0,
                    0x56,
                    0xff,
                    0x8b,
                    0xe4,
                ]
            );
            let end = if i == 0 { 288 } else { 33 };
            assert!(block[32..end].iter().all(|&b| b == 0x81));
            assert!(block[end..508].iter().all(|&b| b == 0));
            assert_eq!(&block[508..], &[0x30, 0x6f, 0xb1, 0x0a]);
        }
        TARGET.verify(&binary, &file).unwrap();
    }

    #[test]
    fn every_page_has_the_requested_family() {
        use Family::*;
        let families = [
            (Rp2040, 0x56),
            (Rp2350ArmSecure, 0x59),
            (Rp2350RiscV, 0x5a),
            (Rp2350ArmNonSecure, 0x5b),
        ];
        let binary = [0x43; 4096];
        for (family, id) in families {
            let target = Target { family, ..TARGET };
            let file = target.encode(&binary).unwrap();
            assert_eq!(file.len(), 8192);
            for block in file.chunks_exact(512) {
                assert_eq!(&block[28..32], &[id, 0xff, 0x8b, 0xe4]);
            }
            for (other, _) in families {
                let result = Target {
                    family: other,
                    ..TARGET
                }
                .verify(&binary, &file);
                assert_eq!(
                    result,
                    if family == other {
                        Ok(())
                    } else {
                        Err(Error::Family(0))
                    }
                );
            }
        }
    }

    #[test]
    fn bounds_apply_to_both_directions() {
        for flash in [
            0x0fff_f000..0x1000_1000,
            0x1000_0100..0x1000_1000,
            0x1000_0000..0x1000_1100,
            0x1000_0000..0x1100_1000,
            0x1000_0000..0x1000_0000,
            Range {
                start: 0x1000_1000,
                end: 0x1000_0000,
            },
        ] {
            let invalid = Target { flash, ..TARGET };
            assert_eq!(invalid.encode(&[1]), Err(Error::Flash));
            assert_eq!(invalid.verify(&[1], &[]), Err(Error::Flash));
        }
        for binary in [&[][..], &[1; 4097]] {
            assert_eq!(TARGET.encode(binary), Err(Error::BinaryLength));
            assert_eq!(TARGET.verify(binary, &[]), Err(Error::BinaryLength));
        }
    }

    #[test]
    fn reject_corruption_in_any_byte_and_noncanonical_lengths() {
        let binary = [0xbc; 259];
        let mut file = TARGET.encode(&binary).unwrap();
        for index in 0..file.len() {
            file[index] ^= 1;
            assert!(TARGET.verify(&binary, &file).is_err(), "offset {index}");
            file[index] ^= 1;
        }
        for len in [0, 511, 512, 1023] {
            assert_eq!(TARGET.verify(&binary, &file[..len]), Err(Error::FileLength));
        }
        file.rotate_left(512);
        assert_eq!(TARGET.verify(&binary, &file), Err(Error::Sequence(0)));
        file.extend_from_within(..512);
        assert_eq!(TARGET.verify(&binary, &file), Err(Error::FileLength));
    }
}
