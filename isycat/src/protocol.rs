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
pub struct Session {
    #[cfg(feature = "via")]
    upload: crate::via_macros::Upload,
    #[cfg(feature = "native")]
    bytes: [u8; SIZE],
    #[cfg(feature = "native")]
    next: usize,
    #[cfg(feature = "native")]
    snapshot: u8,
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
            snapshot: 0,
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
    /// Validate D5 into an inactive configuration. Only swap it into use
    /// after the journal has verified the entire record.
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
        let valid = p[0] == 0xd5
            && self.snapshot == 0xd4
            && self.next == SIZE
            && p[5] <= 2
            && p[1..5] == digest(&self.bytes).to_le_bytes();
        self.snapshot = 0;
        if valid
            && p[6] == 1
            && c.encode()
                .is_none_or(|current| digest(&current).to_le_bytes() != p[7..11])
        {
            p[0] = 0xfd;
            return false;
        }
        if valid {
            *candidate = Config::default();
            if candidate.read_snapshot(&self.bytes).is_none() {
                p[0] = 255;
                return false;
            }
            candidate.game.active = match p[5] {
                1 | 2 if !candidate.game.follow => p[5] == 2,
                _ => status.game,
            };
            if !persist(&self.bytes) {
                p[0] = 0xfe;
                return false;
            }

            return true;
        }
        p[0] = 255;
        return false;
    }

    /// Uploads are staged in order. Only the final command can change running settings.
    pub fn request(
        &mut self,
        c: &mut Config,
        p: &mut [u8; 32],
        status: Status,
        persist: impl FnOnce(&[u8]) -> bool,
    ) -> bool {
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
                p[28] = 3; // Macro extension and optional compare-before-commit
                p[29..31].copy_from_slice(&status.adc.to_le_bytes());
                p[31] = status.flags;
                if p[0] == 0xd0 {
                    self.next = 0;
                    self.snapshot = 0;
                }
                return false;
            }
            0xd2 => {
                #[cfg(feature = "via")]
                self.upload.cancel();
                self.next = 0;
                self.snapshot = 0;
                if p[1] == 0 {
                    let Some(bytes) = c.encode() else {
                        p[0] = 255;
                        return false;
                    };
                    self.bytes = bytes;
                    self.snapshot = 0xd3;
                    p[2..6].copy_from_slice(&digest(&self.bytes).to_le_bytes());
                } else if p[1] == 1 && &p[2..14] == SIGNATURE {
                    self.snapshot = 0xd4
                } else {
                    p[0] = 255
                }
                return false;
            }
            0xd3 | 0xd4 => {
                let off = u16::from_le_bytes([p[1], p[2]]) as usize;
                let n = usize::from(p[3]);
                if self.snapshot != p[0]
                    || off != self.next
                    || n == 0
                    || n > CHUNK
                    || off + n > SIZE
                {
                    p[0] = 255;
                    self.snapshot = 0;
                    return false;
                }
                if p[0] == 0xd3 {
                    p[4..4 + n].copy_from_slice(&self.bytes[off..off + n])
                } else {
                    self.bytes[off..off + n].copy_from_slice(&p[4..4 + n])
                }
                self.next += n;
                return false;
            }
            0xd5 => {
                let mut candidate = Config::default();
                if self.prepare_commit(c, &mut candidate, p, status, persist) {
                    *c = candidate;
                    return true;
                }
                return false;
            }
            _ => {}
        }
        #[cfg(not(feature = "native"))]
        let _ = (&status, persist);
        #[cfg(feature = "via")]
        if matches!(p[0], 0x0c..=0x10) {
            #[cfg(feature = "native")]
            if matches!(p[0], 0x0f | 0x10) {
                self.snapshot = 0;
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
