//! Persistent offline recovery for a single Drop CTRL v1 update. The caller
//! supplies the unique device ID independently on both boots. A chip model
//! ID, USB product ID or application serial is insufficient. SHA-256 detects
//! corruption, not forgery or rollback of a record for the same device.
use super::*;

// Magic/version, device ID, SBLK (u32), candidate length (u32), original
// flash digest, candidate digest, original application, whole-record digest.
const MAGIC: &[u8; 8] = b"CTRLv1\0\x01";
const HEADER: usize = 96;
const DIGEST: usize = 32;
pub const MAX_RECORD_BYTES: usize = HEADER + (APPLICATION.end as usize - BASE) + DIGEST;

fn digest(data: &[u8]) -> [u8; DIGEST] {
    let mut result = [0; DIGEST];
    for (chunk, word) in result.chunks_exact_mut(4).zip(fingerprint::sha256(data)) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    result
}

fn check_id(id: [u8; 16]) -> Result<(), Error> {
    if id == [0; 16] || id == [0xff; 16] {
        return Err(Error::Device);
    }
    Ok(())
}

impl Simulator {
    /// Encode only while the original snapshot is still intact. The record
    /// contains the backup and may include private keymaps and macros.
    pub fn recovery_record(&self, device: [u8; 16]) -> Result<Vec<u8>, Error> {
        check_id(device)?;
        if self.progress.recovering
            || self.progress.phase != Phase::Erase
            || self.progress.done != 0
            || self.flash != self.original
        {
            return Err(Error::State);
        }
        let mut bytes = Vec::with_capacity(HEADER + self.backup_len + DIGEST);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&device);
        bytes.extend_from_slice(&u32::from(self.sblk).to_le_bytes());
        bytes.extend_from_slice(&(self.candidate.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&digest(&self.original));
        bytes.extend_from_slice(&digest(&self.candidate));
        bytes.extend_from_slice(&self.original[BASE..BASE + self.backup_len]);
        let checksum = digest(&bytes);
        bytes.extend_from_slice(&checksum);
        Ok(bytes)
    }

    /// Consume the pristine simulator and release it only after exact
    /// readback. The storage callback must durably save the bytes, reopen
    /// and return them, reading at most MAX_RECORD_BYTES + 1. Retain the
    /// record across further interruptions until recovery is verified.
    pub fn persist_recovery(
        self,
        device: [u8; 16],
        save_and_read: impl FnOnce(&[u8]) -> Result<Vec<u8>, Error>,
    ) -> Result<Self, Error> {
        let record = self.recovery_record(device)?;
        if save_and_read(&record)? != record {
            return Err(Error::Record);
        }
        Ok(self)
    }

    /// Start a complete restore using only persisted bytes and a newly
    /// supplied snapshot. No original simulator or intact vectors required.
    pub fn cold_recover(
        record: &[u8],
        device: [u8; 16],
        sblk: u8,
        flash: &[u8],
    ) -> Result<Self, Error> {
        if !(HEADER + DIGEST..=MAX_RECORD_BYTES).contains(&record.len())
            || !record.starts_with(MAGIC)
        {
            return Err(Error::Record);
        }
        let (body, checksum) = record.split_at(record.len() - DIGEST);
        if digest(body) != checksum {
            return Err(Error::Record);
        }
        check_id(device)?;
        if body[8..24] != device {
            return Err(Error::Device);
        }
        if flash.len() != SIZE || body[24..28] != u32::from(sblk).to_le_bytes() {
            return Err(Error::Geometry);
        }
        let len = u32::from_le_bytes(body[28..32].try_into().unwrap()) as usize;
        // Validate first so rounding cannot overflow even on 32-bit WASM.
        check_reservation(len, sblk).map_err(|_| Error::Geometry)?;
        let span = len.next_multiple_of(BLOCK);
        let backup = &body[HEADER..];
        check_reservation(span.max(backup.len()), sblk).map_err(|_| Error::Geometry)?;
        // Automatic captures may include stale data after the exact
        // v12 payload. Such records must cover the entire erase span.
        // The reconstructed flash digest below binds those bytes too.
        let v12 = fingerprint::is_v12(backup)
            || (backup.len() == span
                && backup
                    .get(..fingerprint::V12_LEN)
                    .is_some_and(fingerprint::is_v12));
        if !v12 && !compatible(backup) {
            return Err(Error::Recovery);
        }
        // Recreate only the affected blocks. A longer backup's untouched
        // tail, the bootloader, storage and all other bytes must still match.
        let mut original = flash.to_vec();
        let restored = span.min(backup.len());
        original[BASE..BASE + restored].copy_from_slice(&backup[..restored]);
        original[BASE + restored..BASE + span].fill(0xff);
        if digest(&original) != body[32..64] {
            return Err(Error::Protected);
        }
        Ok(Self {
            original,
            flash: flash.to_vec(),
            candidate: Vec::new(),
            sblk,
            backup_len: backup.len(),
            v12,
            progress: Self::plan(span, restored, true),
            offset: 0,
        })
    }
}
