//! Drop CTRL v1 application update plan. The default build only simulates
//! flash. The experimental device adapter uses independent serial readback.
//! Writing vectors last cannot guarantee recovery during power loss.
#[cfg(any(test, feature = "loader-test"))]
pub mod device;
pub(crate) mod fingerprint;
mod recovery;
pub use recovery::MAX_RECORD_BYTES;
#[cfg(test)]
mod tests;

use crate::{
    drop_ctrl_v1::{APPLICATION, SRAM, check_binary, check_reservation},
    samba::{BLOCK, PAGE, Probe},
};
use alloc::{vec, vec::Vec};
use core::fmt;

const BASE: usize = APPLICATION.start as usize;
const SIZE: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Erase,
    Program,
    Verify,
    Activate,
    Complete,
    Interrupted,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Next operation, or terminal state.
    pub phase: Phase,
    /// Completed and total operations for this pass.
    pub done: usize,
    pub total: usize,
    /// Total erase blocks and programmed pages, including the vector page.
    pub blocks: usize,
    pub pages: usize,
    pub recovering: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Candidate,
    Recovery,
    Record,
    Device,
    Geometry,
    Probe,
    Version(crate::samba::VersionReply),
    Register(crate::samba::RegisterError),
    BackupMismatch(u32),
    ReadConflict(u32),
    NeedsErase(u32),
    Mismatch(u32),
    Protected,
    Interrupted,
    State,
    Transport,
    Applet(&'static str),
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Candidate => "expected a dittoKEYS CTRL v1 application",
            Self::Record => "missing, damaged or incompatible recovery record",
            Self::Device => "missing or mismatched unique device identifier",
            Self::Recovery => {
                "expected the known QMK v12 backup or a dittoKEYS CTRL v1 application"
            }
            Self::Geometry => "flash size or reserved region incompatible with the images",
            Self::Probe => "incomplete or rejected SAM-BA transcript",
            Self::Register(issue) => return issue.fmt(f),
            Self::Version(reply) => {
                return write!(f, "unrecognized Drop bootloader V# reply {reply}");
            }
            Self::BackupMismatch(a) => return write!(f, "backup or erased tail differs at {a:#x}"),
            Self::ReadConflict(a) => {
                return write!(f, "independent bootloader reads disagree at {a:#x}");
            }
            Self::NeedsErase(a) => return write!(f, "page at {a:#x} is not erased"),
            Self::Mismatch(a) => return write!(f, "readback differs at {a:#x}"),
            Self::Protected => "flash outside the planned erase blocks changed",
            Self::Interrupted => "simulation interrupted",
            Self::State => "invalid operation for the current simulation state",
            Self::Transport => "bootloader connection failed or timed out",
            Self::Applet(reason) => return write!(f, "Update helper: {reason}"),
        })
    }
}
impl core::error::Error for Error {}

// Heuristic only. Raw images cannot authenticate their board or origin.
fn compatible(image: &[u8]) -> bool {
    check_binary(image).is_ok_and(|v| v.stack == SRAM.end - 8)
        && [
            b"Massdrop".as_slice(),
            b"CTRL Keyboard",
            b"v2.18Jun 22 2018 17:28:08",
        ]
        .iter()
        .all(|m| image.windows(m.len()).any(|s| s == *m))
}

pub struct Simulator {
    original: Vec<u8>,
    flash: Vec<u8>,
    candidate: Vec<u8>,
    sblk: u8,
    backup_len: usize,
    v12: bool,
    progress: Progress,
    offset: usize,
}

impl Simulator {
    /// Construct synthetic flash with sentinel bytes in reserved regions.
    /// The SBLK value is an input assumption, never a hardware observation.
    pub fn new(candidate: &[u8], recovery: &[u8], sblk: u8) -> Result<Self, Error> {
        check_reservation(recovery.len(), sblk).map_err(|_| Error::Geometry)?;
        let mut original = vec![0xff; SIZE];
        original[..BASE].fill(0xa5);
        let reserved = (APPLICATION.end as usize).min(SIZE - 2 * BLOCK * usize::from(sblk));
        original[reserved..].fill(0x5a);
        original[BASE..BASE + recovery.len()].copy_from_slice(recovery);
        Self::from_flash(candidate, recovery, sblk, &original)
    }

    /// Bind an offline memory snapshot to a completed read-only transcript.
    pub fn from_probe(probe: &Probe<'_>, flash: &[u8]) -> Result<Self, Error> {
        let (candidate, recovery, preview) = probe.checked_images().ok_or(Error::Probe)?;
        Self::from_flash(candidate, recovery, preview.see_blocks_per_sector, flash)
    }

    /// Use a full 256 KiB memory snapshot. Unaccounted bytes in any block
    /// that would be erased make the simulation ineligible.
    pub fn from_flash(
        candidate: &[u8],
        recovery: &[u8],
        sblk: u8,
        flash: &[u8],
    ) -> Result<Self, Error> {
        Self::checked(candidate, recovery, sblk, flash, false, false)
    }

    fn checked(
        candidate: &[u8],
        recovery: &[u8],
        sblk: u8,
        flash: &[u8],
        automatic: bool,
        fallback: bool,
    ) -> Result<Self, Error> {
        if !(compatible(candidate) || (fallback && fingerprint::is_v12(candidate))) {
            return Err(Error::Candidate);
        }
        let v12 = fingerprint::is_v12(recovery);
        if !v12 && !compatible(recovery) {
            return Err(Error::Recovery);
        }
        let span = candidate.len().next_multiple_of(BLOCK);
        let compare = span.max(recovery.len());
        if flash.len() != SIZE || check_reservation(compare, sblk).is_err() {
            return Err(Error::Geometry);
        }
        // A selected backup must account for every non-erased byte.
        // Automatic capture can additionally save stale bytes after
        // the exact v12 payload, covering the whole affected span.
        let mut backup_len = recovery.len();
        for (i, &byte) in flash[BASE..BASE + compare].iter().enumerate() {
            if automatic && v12 && i >= recovery.len() && byte != 0xff {
                backup_len = span;
            } else if byte != recovery.get(i).copied().unwrap_or(0xff) {
                return Err(Error::BackupMismatch((BASE + i) as u32));
            }
        }
        Ok(Self {
            original: flash.to_vec(),
            flash: flash.to_vec(),
            candidate: candidate.to_vec(),
            sblk,
            backup_len,
            v12,
            progress: Self::plan(span, candidate.len(), false),
            offset: 0,
        })
    }

    fn plan(span: usize, len: usize, recovering: bool) -> Progress {
        let blocks = span / BLOCK;
        let pages = len.div_ceil(PAGE);
        Progress {
            phase: Phase::Erase,
            done: 0,
            total: blocks + pages + span / PAGE,
            blocks,
            pages,
            recovering,
        }
    }
    fn span(&self) -> usize {
        self.progress.blocks * BLOCK
    }
    pub fn progress(&self) -> Progress {
        self.progress
    }
    pub fn recovery_is_v12(&self) -> bool {
        self.v12
    }
    pub fn flash(&self) -> &[u8] {
        &self.flash
    }
    pub fn protected_unchanged(&self) -> bool {
        let end = BASE + self.span();
        self.flash[..BASE] == self.original[..BASE] && self.flash[end..] == self.original[end..]
    }

    /// Begin a fresh restore of the entire original affected region, including
    /// any erased padding. A shorter candidate may have left an untouched tail.
    pub fn recover(&mut self) -> Result<Progress, Error> {
        if !matches!(
            self.progress.phase,
            Phase::Complete | Phase::Failed | Phase::Interrupted
        ) {
            return Err(Error::State);
        }
        if !self.protected_unchanged() {
            return Err(Error::Protected);
        }
        self.progress = Self::plan(self.span(), self.backup_len.min(self.span()), true);
        self.offset = 0;
        Ok(self.progress)
    }
    pub fn interrupt(&mut self) -> Progress {
        if !matches!(self.progress.phase, Phase::Failed | Phase::Complete) {
            self.progress.phase = Phase::Interrupted;
        }
        self.progress
    }

    /// Deterministic torn write or erase. Only the given prefix takes effect.
    /// A physical interruption may affect arbitrary bits within a block.
    pub fn interrupt_after(&mut self, bytes: usize) -> Result<Progress, Error> {
        let limit = match self.progress.phase {
            Phase::Erase => BLOCK,
            Phase::Program | Phase::Activate => PAGE,
            Phase::Verify => 0,
            _ => return Err(Error::State),
        };
        if bytes > limit {
            return Err(Error::State);
        }
        if bytes > 0 {
            self.execute(bytes)?;
        }
        Ok(self.interrupt())
    }

    fn expected(&self, offset: usize) -> [u8; PAGE] {
        let mut page = [0xff; PAGE];
        if self.progress.recovering {
            page.copy_from_slice(&self.original[BASE + offset..BASE + offset + PAGE]);
        } else if let Some(tail) = self.candidate.get(offset..) {
            let n = tail.len().min(PAGE);
            page[..n].copy_from_slice(&tail[..n]);
        }
        page
    }
    fn verify(&self, offset: usize, active: bool) -> Result<(), Error> {
        let expected = if !active && offset == 0 {
            [0xff; PAGE]
        } else {
            self.expected(offset)
        };
        let addr = BASE + offset;
        if let Some(i) = self.flash[addr..addr + PAGE]
            .iter()
            .zip(expected)
            .position(|(&a, b)| a != b)
        {
            return Err(Error::Mismatch((addr + i) as u32));
        }
        Ok(())
    }
    fn verify_all(&self, active: bool) -> Result<(), Error> {
        if !self.protected_unchanged() {
            return Err(Error::Protected);
        }
        for offset in (0..self.span()).step_by(PAGE) {
            self.verify(offset, active)?
        }
        Ok(())
    }
    fn execute(&mut self, bytes: usize) -> Result<(), Error> {
        let result = self.operation(bytes);
        if result.is_err() {
            self.progress.phase = Phase::Failed;
        }
        result
    }
    fn operation(&mut self, bytes: usize) -> Result<(), Error> {
        let addr = BASE + self.offset;
        if self.offset + bytes > self.span() {
            return Err(Error::Geometry);
        }
        match self.progress.phase {
            Phase::Erase => self.flash[addr..addr + bytes].fill(0xff),
            Phase::Program | Phase::Activate => {
                if self.progress.phase == Phase::Activate {
                    self.verify_all(false)?;
                }
                if self.flash[addr..addr + PAGE].iter().any(|&b| b != 0xff) {
                    return Err(Error::NeedsErase(addr as u32));
                }
                let expected = self.expected(self.offset);
                self.flash[addr..addr + bytes].copy_from_slice(&expected[..bytes]);
                if self.progress.phase == Phase::Activate && bytes == PAGE {
                    self.verify_all(true)?;
                }
            }
            Phase::Verify => self.verify(self.offset, false)?,
            _ => return Err(Error::State),
        }
        Ok(())
    }
    pub fn step(&mut self) -> Result<Progress, Error> {
        use Phase::*;
        let size = match self.progress.phase {
            Erase => BLOCK,
            Program | Activate | Verify => PAGE,
            Complete => return Ok(self.progress),
            Interrupted => return Err(Error::Interrupted),
            Failed => return Err(Error::State),
        };
        self.execute(size)?;
        self.progress.done += 1;
        self.offset += size;
        match self.progress.phase {
            Erase if self.offset == self.span() => {
                self.progress.phase = Program;
                self.offset = PAGE;
            }
            Program if self.offset == self.progress.pages * PAGE => {
                self.progress.phase = Verify;
                self.offset = 0;
            }
            Verify if self.offset == self.span() => {
                self.progress.phase = Activate;
                self.offset = 0;
            }
            Activate => self.progress.phase = Complete,
            _ => (),
        }
        Ok(self.progress)
    }
    pub fn run(&mut self) -> Result<Progress, Error> {
        while self.progress.phase != Phase::Complete {
            self.step()?;
        }
        Ok(self.progress)
    }
}
