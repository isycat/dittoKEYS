use crate::Config;
#[cfg(feature = "native")]
use crate::{SIZE, VERSION};
pub const SIGNATURE: &[u8; 12] = b"dittoKEYS-v1";
pub const CHUNK: usize = 28;
pub const fn digest(bytes: &[u8]) -> u32 {
    let mut hash = 2166136261u32;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u32).wrapping_mul(16777619);
        i += 1;
    }
    hash
}
#[cfg(feature = "native")]
pub const LAYOUT_ID: u32 = digest(crate::board::LAYOUT.as_bytes());
#[cfg(feature = "native")]
const DOCUMENTS: [u8; 32] = {
    let mut reply = [0; 32];
    reply[0] = 0xd7;
    reply[1] = 5;
    let mut i = 0;
    while i < 5 {
        let doc = crate::descriptor(i as u8).unwrap().as_bytes();
        assert!(doc.len() <= u16::MAX as usize);
        let len = (doc.len() as u16).to_le_bytes();
        let hash = digest(doc).to_le_bytes();
        let pos = 2 + 6 * i;
        reply[pos] = len[0];
        reply[pos + 1] = len[1];
        let mut j = 0;
        while j < 4 {
            reply[pos + 2 + j] = hash[j];
            j += 1;
        }
        i += 1;
    }
    reply
};
#[cfg(feature = "native")]
#[derive(Default)]
enum Snapshot {
    #[default]
    Idle,
    Read,
    Write,
    Patch([u8; 4]),
}
pub struct Session {
    #[cfg(feature = "via")]
    upload: crate::via_macros::Upload,
    #[cfg(feature = "native")]
    bytes: [u8; SIZE],
    #[cfg(feature = "native")]
    next: usize,
    #[cfg(feature = "native")]
    snapshot: Snapshot,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            #[cfg(feature = "via")]
            upload: Default::default(),
            #[cfg(feature = "native")]
            bytes: [0; SIZE],
            #[cfg(feature = "native")]
            next: 0,
            #[cfg(feature = "native")]
            snapshot: Snapshot::Idle,
        }
    }
}
#[derive(Default, Clone, Copy)]
pub struct Status {
    pub uptime: u32,
    pub matrix: [u32; 11],
    pub locks: u8,
    pub millivolts: u16,
    pub adc: u16,
    pub flags: u8,
    pub game: bool,
}
impl Session {
    /// Validate into an inactive configuration. D8 can swap immediately.
    /// D5 must wait until the journal has verified the entire record.
    #[cfg(feature = "native")]
    #[inline(never)]
    pub fn prepare_commit(
        &mut self,
        c: &Config,
        candidate: &mut Config,
        p: &mut [u8; 32],
        status: Status,
        persist: impl FnOnce(&[u8]) -> bool,
    ) -> bool {
        let base = match (p[0], core::mem::take(&mut self.snapshot)) {
            (0xd5, Snapshot::Write) if self.next == SIZE => None,
            (0xd8, Snapshot::Patch(base)) if p[6] == 1 => Some(base),
            _ => {
                p[0] = 0xff;
                return false;
            }
        };
        if p[5] > 2 || p[1..5] != digest(&self.bytes).to_le_bytes() {
            p[0] = 0xff;
            return false;
        }
        if p[6] == 1
            && (base.is_some_and(|start| start != p[7..11])
                || c.encode()
                    .is_none_or(|current| digest(&current).to_le_bytes() != p[7..11]))
        {
            p[0] = 0xfd;
            return false;
        }
        *candidate = Config::default();
        // D8's echo replaces a full readback. Reject ignored padding or legacy
        // encodings that would produce a different digest on the next edit.
        if candidate.read_snapshot(&self.bytes).is_none()
            || (base.is_some() && candidate.encode().as_ref() != Some(&self.bytes))
        {
            p[0] = 0xff;
            return false;
        }
        candidate.game.active = match p[5] {
            1 | 2 if !candidate.game.follow => p[5] == 2,
            _ => status.game,
        };
        let accepted = if base.is_some() {
            status.flags & (1 << 4) == 0
        } else {
            persist(&self.bytes)
        };
        if !accepted {
            p[0] = 0xfe;
        }
        accepted
    }

    /// Synchronous host adapter. Firmware reuses its inactive buffer and
    /// calls prepare_commit directly to avoid another Config on the stack.
    pub fn request(
        &mut self,
        c: &mut Config,
        p: &mut [u8; 32],
        status: Status,
        persist: impl FnOnce(&[u8]) -> bool,
    ) -> bool {
        #[cfg(feature = "native")]
        if matches!(p[0], 0xd5 | 0xd8) {
            let mut candidate = Config::default();
            if self.prepare_commit(c, &mut candidate, p, status, persist) {
                *c = candidate;
                return true;
            }
            return false;
        }
        #[cfg(not(feature = "native"))]
        let _ = persist;
        self.transfer(c, p, status)
    }

    /// Handle status, staged transfers and VIA commands without committing.
    pub fn transfer(&mut self, c: &mut Config, p: &mut [u8; 32], status: Status) -> bool {
        #[cfg(feature = "native")]
        match p[0] {
            0xd7 => {
                *p = DOCUMENTS;
                return false;
            }
            0xd0 | 0xd6 => {
                p[1..].fill(0);
                p[1..13].copy_from_slice(SIGNATURE);
                p[13] = VERSION;
                p[14] = status.locks;
                p[15..17].copy_from_slice(&status.millivolts.to_le_bytes());
                p[17] = status.game as u8;
                p[18..20].copy_from_slice(&(SIZE as u16).to_le_bytes());
                p[20..24].copy_from_slice(&LAYOUT_ID.to_le_bytes());
                p[24..28].copy_from_slice(&status.uptime.to_le_bytes());
                p[28] = 7 | crate::EDGE_PAINT; // Macros, guarded commit, live patches and edge paint
                p[29..31].copy_from_slice(&status.adc.to_le_bytes());
                p[31] = status.flags;
                if p[0] == 0xd0 {
                    self.next = 0;
                    self.snapshot = Snapshot::Idle;
                }
                return false;
            }
            0xd2 => {
                #[cfg(feature = "via")]
                self.upload.cancel();
                self.next = 0;
                self.snapshot = Snapshot::Idle;
                if p[1] == 0 || (p[1] == 2 && &p[2..14] == SIGNATURE) {
                    let Some(bytes) = c.encode() else {
                        p[0] = 255;
                        return false;
                    };
                    self.bytes = bytes;
                    let base = digest(&self.bytes).to_le_bytes();
                    p[2..6].copy_from_slice(&base);
                    self.snapshot = if p[1] == 0 {
                        Snapshot::Read
                    } else {
                        Snapshot::Patch(base)
                    };
                } else if p[1] == 1 && &p[2..14] == SIGNATURE {
                    self.snapshot = Snapshot::Write
                } else {
                    p[0] = 255
                }
                return false;
            }
            0xd3 | 0xd4 => {
                let off = u16::from_le_bytes([p[1], p[2]]) as usize;
                let n = usize::from(p[3]);
                let ordered = match (&self.snapshot, p[0]) {
                    (Snapshot::Read, 0xd3) | (Snapshot::Write, 0xd4) => off == self.next,
                    (Snapshot::Patch(_), 0xd4) => off >= self.next,
                    _ => false,
                };
                if !ordered || n == 0 || n > CHUNK || off + n > SIZE {
                    p[0] = 255;
                    self.snapshot = Snapshot::Idle;
                    return false;
                }
                if p[0] == 0xd3 {
                    p[4..4 + n].copy_from_slice(&self.bytes[off..off + n])
                } else {
                    self.bytes[off..off + n].copy_from_slice(&p[4..4 + n])
                }
                self.next = off + n;
                return false;
            }
            _ => {}
        }
        #[cfg(not(any(feature = "native", feature = "via")))]
        let _ = status;
        #[cfg(feature = "via")]
        if matches!(p[0], 0x0c..=0x10) {
            #[cfg(feature = "native")]
            if matches!(p[0], 0x0f | 0x10) {
                self.snapshot = Snapshot::Idle;
            }
            return self.upload.handle(c, p);
        }
        #[cfg(feature = "via")]
        if p[0] == 2 {
            match p[1] {
                1 => p[2..6].copy_from_slice(&status.uptime.to_be_bytes()),
                2 | 4 => p[2..6].fill(0),
                3 => {
                    let start = p[2] as usize;
                    p[3..].fill(0);
                    for (dst, row) in p[3..].iter_mut().zip(status.matrix.iter().skip(start)) {
                        *dst = *row as u8;
                    }
                }
                _ => p[0] = 255,
            }
            return false;
        }
        #[cfg(feature = "via")]
        if p[..6] == [3, 2, 0, 0, 0, 0] {
            return false;
        }
        #[cfg(feature = "via")]
        if matches!(p[0], 7..=9) {
            c.game.active = status.game;
            crate::via::custom(c, p);
            return matches!(p[0], 7 | 9);
        }
        crate::handle(&mut c.map, p);
        matches!(p[0], 5 | 6 | 0x13)
    }
}
