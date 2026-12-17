//! Read-only Drop SAM-BA protocol checker. No port, applet, jump, erase,
//! program or arbitrary-address interface. A transcript cannot prove that
//! a physical keyboard can enter recovery, even when every check passes.
//!
//! Protocol references: Massdrop/mdloader mdloader_common.{c,h} (device
//! table and commands), mdloader_win32.c (normal-mode response, version,
//! little-endian reads and 500-byte limit), SAM D5x/E5x data sheet §25.8.
use crate::{
    Image,
    drop_ctrl_v1::{APPLICATION, SRAM, check_binary, check_reservation},
};
use alloc::{format, string::String, vec::Vec};

pub(crate) const PAGE: usize = 512;
pub(crate) const BLOCK: usize = 8192;
const MAX_REPLY: usize = 500;
const DEVICE: u32 = 0x6006_0006;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loader {
    June2018,
    September2018,
    March2019,
}

/// Bounded diagnostic for a rejected V# reply, including its line ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionReply {
    prefix: [u8; 40],
    len: u8,
}

impl VersionReply {
    fn new(bytes: &[u8]) -> Self {
        // Probe::receive limits V# to 127 bytes.
        let mut prefix = [0; 40];
        let n = prefix.len().min(bytes.len());
        prefix[..n].copy_from_slice(&bytes[..n]);
        Self {
            prefix,
            len: bytes.len() as u8,
        }
    }
}

impl core::fmt::Display for VersionReply {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        use core::fmt::Write;
        f.write_char('"')?;
        for &byte in self.prefix.iter().take(usize::from(self.len)) {
            for escaped in core::ascii::escape_default(byte) {
                f.write_char(char::from(escaped))?;
            }
        }
        if usize::from(self.len) > self.prefix.len() {
            f.write_str("…")?;
        }
        write!(f, "\" ({} bytes)", self.len)
    }
}

/// Failed read-only checks. Keep the actual register contents available
/// without exposing the controller's unique ID or the application bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    Param(u32),
    Status {
        value: u16,
        loading: bool,
    },
    Seestat {
        value: u32,
        required: usize,
    },
    Runlock {
        value: u32,
        mask: u32,
    },
    Ahbmask(u32),
    Cmcc(u32),
    Intenset(u16),
    Intflag(u16),
    Ctrla {
        value: u16,
        expected: u16,
    },
    Addr {
        value: u32,
        expected: u32,
    },
    Profile {
        address: u32,
        value: u32,
        expected: u32,
    },
}

impl core::fmt::Display for RegisterError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match *self {
            Self::Profile {
                address,
                value,
                expected,
            } => write!(
                f,
                "The March 2019 CTRL without hardware boot protection requires {expected:#010X} at {address:#010X}. Read {value:#010X}."
            ),
            Self::Param(value) => write!(
                f,
                "NVMCTRL.PARAM at 0x41004008 read {value:#010X}. Expected 0x80060200 for 512 pages of 512 bytes with SmartEEPROM support."
            ),
            Self::Status { value, loading } => {
                write!(f, "NVMCTRL.STATUS at 0x41004012 read {value:#06X}. ")?;
                let bootprot = value >> 8 & 15;
                if bootprot != 13 {
                    write!(
                        f,
                        "BOOTPROT={bootprot} reserves {} KiB. Expected 16 KiB.",
                        (15 - bootprot) * 8
                    )
                } else if value & 0x20 != 0 {
                    f.write_str("Bootloader protection is disabled (BPDIS=1).")
                } else if value & 0x10 == 0 {
                    f.write_str("Expected bank A first (AFIRST=1).")
                } else {
                    write!(
                        f,
                        "Expected READY=1, PRM=0, SUSP=0 and LOAD={}.",
                        u8::from(loading)
                    )
                }
            }
            Self::Seestat { value, required } => {
                let sblk = value >> 8 & 15;
                let psz = value >> 16 & 7;
                write!(
                    f,
                    "NVMCTRL.SEESTAT at 0x4100402C read {value:#010X} (SBLK={sblk}, PSZ={psz}). "
                )?;
                if value & 6 != 0 {
                    f.write_str("SmartEEPROM is busy or has buffered data.")
                } else if sblk > 7 {
                    f.write_str("The reserved sectors exceed the supported bank layout.")
                } else if sblk > 1 && psz < 4 {
                    f.write_str("This layout needs at least 8 KiB of virtual SmartEEPROM.")
                } else {
                    let available = (256 - 16 - 16 * sblk) * 1024;
                    write!(
                        f,
                        "Need {required} bytes after the loader. Only {available} bytes precede SmartEEPROM."
                    )
                }
            }
            Self::Runlock { value, mask } => write!(
                f,
                "NVMCTRL.RUNLOCK at 0x41004018 read {value:#010X}. Application regions are locked (missing bits {:#010X}).",
                mask & !value
            ),
            Self::Ahbmask(value) => write!(
                f,
                "MCLK.AHBMASK at 0x40000810 read {value:#010X}. Cannot verify the cache with its clock disabled."
            ),
            Self::Cmcc(value) => write!(
                f,
                "CMCC.SR at 0x4100600C read {value:#010X}. Expected an inactive cache (0)."
            ),
            Self::Intenset(value) => write!(
                f,
                "NVMCTRL.INTENSET at 0x4100400E read {value:#06X}. Expected all controller interrupts disabled (0)."
            ),
            Self::Intflag(value) => write!(
                f,
                "NVMCTRL.INTFLAG at 0x41004010 read {value:#06X}. Controller fault bits {:#06X}.",
                value & 0x02fe
            ),
            Self::Ctrla { value, expected } => write!(
                f,
                "NVMCTRL.CTRLA at 0x41004000 read {value:#06X}. Expected {expected:#06X}."
            ),
            Self::Addr { value, expected } => write!(
                f,
                "NVMCTRL.ADDR at 0x41004014 read {value:#010X}. Expected {expected:#010X}."
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Image,
    Recovery,
    Protocol,
    Timeout,
    Chip,
    Version(VersionReply),
    Register(RegisterError),
    Mismatch(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preview {
    pub hardware_boot_protected: bool,
    pub device_id: u32,
    pub loader: Loader,
    pub see_blocks_per_sector: u8,
    pub backup_bytes: usize,
    pub erase_blocks: usize,
    pub program_pages: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Normal,
    Chip,
    Version,
    Parameters,
    Status,
    Eeprom,
    Locks,
    Compare(usize),
    Done,
    Failed(Error),
}

/// One fixed transcript. Both the proposed application and the original
/// recovery file remain borrowed and immutable throughout the comparison.
pub struct Probe<'a> {
    step: Step,
    candidate: &'a [u8],
    recovery: &'a [u8],
    reply: Vec<u8>,
    device_id: u32,
    loader: Option<Loader>,
    hardware_boot_protected: bool,
    sblk: u8,
}

impl<'a> Probe<'a> {
    pub fn new(candidate: &'a Image, recovery: &'a [u8]) -> Result<Self, Error> {
        let vectors = check_binary(&candidate.bytes).map_err(|_| Error::Image)?;
        if candidate.address != APPLICATION.start
            || candidate.vectors != vectors
            || vectors.stack != SRAM.end - 8
        {
            return Err(Error::Image);
        }
        check_binary(recovery).map_err(|_| Error::Recovery)?;
        Ok(Self::start(&candidate.bytes, recovery))
    }

    fn start(candidate: &'a [u8], recovery: &'a [u8]) -> Self {
        Self {
            step: Step::Normal,
            candidate,
            recovery,
            reply: Vec::new(),
            device_id: 0,
            loader: None,
            hardware_boot_protected: true,
            sblk: 0,
        }
    }

    // Cold restore cannot require intact application vectors. Validate
    // the actual write range against RUNLOCK separately before writing.
    #[cfg(any(test, feature = "loader-test"))]
    pub(crate) fn identification() -> Self {
        Self::start(&[], &[])
    }

    #[cfg(any(test, feature = "loader-test"))]
    pub(crate) fn hardware(&self) -> Option<(u32, Loader, u8, bool)> {
        (self.step == Step::Locks).then_some((
            self.device_id,
            self.loader?,
            self.sblk,
            self.hardware_boot_protected,
        ))
    }

    fn erase_len(&self) -> usize {
        self.candidate.len().next_multiple_of(BLOCK)
    }

    pub(crate) fn checked_images(&self) -> Option<(&[u8], &[u8], Preview)> {
        Some((self.candidate, self.recovery, self.preview()?))
    }
    fn compare_len(&self) -> usize {
        self.recovery.len().max(self.erase_len())
    }
    fn chunk(&self, offset: usize) -> usize {
        MAX_REPLY.min(self.compare_len() - offset)
    }

    /// Expected request in a captured transcript. Only fixed register reads
    /// and application-range comparisons are expressible after negotiation.
    pub fn request(&self) -> Option<String> {
        Some(match self.step {
            Step::Normal => "N#".into(),
            Step::Chip => "w41002018,#".into(),
            Step::Version => "V#".into(),
            Step::Parameters => "w41004008,#".into(),
            Step::Status => "h41004012,#".into(),
            Step::Eeprom => "w4100402c,#".into(),
            Step::Locks => "w41004018,#".into(),
            Step::Compare(offset) => format!(
                "R{:08x},{:08x}#",
                APPLICATION.start + offset as u32,
                self.chunk(offset)
            ),
            Step::Done | Step::Failed(_) => return None,
        })
    }

    /// Exact reply size for binary requests. Version is a short text response.
    pub fn reply_len(&self) -> Option<usize> {
        match self.step {
            Step::Normal | Step::Status => Some(2),
            Step::Version | Step::Done | Step::Failed(_) => None,
            Step::Compare(offset) => Some(self.chunk(offset)),
            _ => Some(4),
        }
    }

    /// Append a response fragment. Set end on the last fragment for this
    /// command. Any short, surplus, or unexpected reply ends the transcript.
    pub fn receive(&mut self, bytes: &[u8], end: bool) -> Result<(), Error> {
        let limit = match self.step {
            Step::Done => return self.fail(Error::Protocol),
            Step::Failed(e) => return Err(e),
            _ => self.reply_len().unwrap_or(127),
        };
        if bytes.len() > limit - self.reply.len() {
            return self.fail(Error::Protocol);
        }
        self.reply.extend_from_slice(bytes);
        if !end {
            return Ok(());
        }
        if self.step != Step::Version && self.reply.len() != limit {
            return self.fail(Error::Protocol);
        }
        match self.advance() {
            Ok(step) => {
                self.step = step;
                self.reply.clear();
                Ok(())
            }
            Err(error) => self.fail(error),
        }
    }

    fn fail(&mut self, e: Error) -> Result<(), Error> {
        self.step = Step::Failed(e);
        self.reply.clear();
        Err(e)
    }

    pub fn timeout(&mut self) -> Result<(), Error> {
        match self.step {
            Step::Done => Ok(()),
            Step::Failed(e) => Err(e),
            _ => self.fail(Error::Timeout),
        }
    }

    fn advance(&mut self) -> Result<Step, Error> {
        let bytes = self.reply.as_slice();
        let word = || u32::from_le_bytes(bytes.try_into().unwrap());
        Ok(match self.step {
            Step::Normal => {
                // mdloader reads 0x0d0a into a little-endian integer.
                if bytes != b"\n\r" {
                    return Err(Error::Protocol);
                }
                Step::Chip
            }
            Step::Chip => {
                self.device_id = word();
                if self.device_id & 0xffff_f0ff != DEVICE {
                    return Err(Error::Chip);
                }
                Step::Version
            }
            Step::Version => {
                let version = bytes
                    .strip_suffix(b"\n\r")
                    .or_else(|| bytes.strip_suffix(b"\r\n"))
                    .or_else(|| bytes.strip_suffix(b"\r"))
                    .or_else(|| bytes.strip_suffix(b"\n"))
                    .unwrap_or(bytes);
                self.loader = Some(match version {
                    b"v2.18Jun 22 2018 17:28:08" => Loader::June2018,
                    b"v2.18Sep  4 2018 16:48:28" => Loader::September2018,
                    b"v2.20 Mar 27 2019 10:04:47 [ctrl]" => Loader::March2019,
                    _ => return Err(Error::Version(VersionReply::new(bytes))),
                });
                Step::Parameters
            }
            Step::Parameters => {
                // PARAM.SEE, PSZ=6 (512 B), NVMP=512 (256 KiB).
                if word() != 0x8006_0200 {
                    return Err(Error::Register(RegisterError::Param(word())));
                }
                Step::Status
            }
            Step::Status => {
                let status = u16::from_le_bytes(bytes.try_into().unwrap());
                // BOOTPROT=13 (16 KiB), protection active, BANKA first.
                // Only the observed March CTRL may have BOOTPROT=15
                // (zero KiB), subject to the additional geometry checks below.
                if status == 0x0f11
                    && self.device_id == 0x6006_0306
                    && self.loader == Some(Loader::March2019)
                {
                    self.hardware_boot_protected = false;
                } else if status & 0x0f30 != 0x0d10 || status & 0x0f != 1 {
                    return Err(Error::Register(RegisterError::Status {
                        value: status,
                        loading: false,
                    }));
                }
                Step::Eeprom
            }
            Step::Eeprom => {
                let status = word();
                self.sblk = ((status >> 8) & 15) as u8;
                let psz = (status >> 16) & 7;
                // Only geometry matters here. ASEES changes on a sector switch.
                if !self.hardware_boot_protected && (self.sblk != 1 || psz != 3) {
                    return Err(Error::Register(RegisterError::Profile {
                        address: 0x4100402c,
                        value: status,
                        expected: 0x0003_0111,
                    }));
                }
                // Identity-only requests validate the minimum erase span.
                let required = self.compare_len().max(BLOCK);
                if status & 6 != 0
                    || (self.sblk > 1 && psz < 4)
                    || check_reservation(required, self.sblk).is_err()
                {
                    return Err(Error::Register(RegisterError::Seestat {
                        value: status,
                        required,
                    }));
                }
                Step::Locks
            }
            Step::Locks => {
                // One RUNLOCK bit per 8 KiB region on the J18A.
                let first = APPLICATION.start as usize / BLOCK;
                let mask = ((1u32 << (self.erase_len() / BLOCK)) - 1) << first;
                if word() & mask != mask {
                    return Err(Error::Register(RegisterError::Runlock {
                        value: word(),
                        mask,
                    }));
                }
                Step::Compare(0)
            }
            Step::Compare(offset) => {
                // Unbacked bytes touched by the final erase block must be blank.
                for (i, &byte) in bytes.iter().enumerate() {
                    if byte != self.recovery.get(offset + i).copied().unwrap_or(0xff) {
                        return Err(Error::Mismatch(APPLICATION.start + (offset + i) as u32));
                    }
                }
                let next = offset + bytes.len();
                if next == self.compare_len() {
                    Step::Done
                } else {
                    Step::Compare(next)
                }
            }
            Step::Done | Step::Failed(_) => return Err(Error::Protocol),
        })
    }

    /// Read-only estimate. A completed Probe never authorizes a write.
    pub fn preview(&self) -> Option<Preview> {
        if self.step != Step::Done {
            return None;
        }
        Some(Preview {
            hardware_boot_protected: self.hardware_boot_protected,
            device_id: self.device_id,
            loader: self.loader?,
            see_blocks_per_sector: self.sblk,
            backup_bytes: self.recovery.len(),
            erase_blocks: self.erase_len() / BLOCK,
            program_pages: self.candidate.len().div_ceil(PAGE),
        })
    }
}
