use crate::{Config, SIZE, VERSION};
pub const SIGNATURE: &[u8; 12] = b"dittoKEYS-v1";
pub const CHUNK: usize = 28;
pub fn digest(bytes: &[u8]) -> u32 {
    bytes.iter().fold(2166136261, |hash, &b| {
        (hash ^ u32::from(b)).wrapping_mul(16777619)
    })
}
pub struct Session {
    bytes: [u8; SIZE],
    next: usize,
    snapshot: u8,
}
impl Default for Session {
    fn default() -> Self {
        Self {
            bytes: [0; SIZE],
            next: 0,
            snapshot: 0,
        }
    }
}
#[derive(Default, Clone, Copy)]
pub struct Status {
    pub locks: u8,
    pub millivolts: u16,
    pub game: bool,
}
impl Session {
    /// Uploads are staged in order. Only the final command can change running settings.
    pub fn request(
        &mut self,
        c: &mut Config,
        p: &mut [u8; 32],
        status: Status,
        mut persist: impl FnMut(&[u8]) -> bool,
    ) -> bool {
        #[cfg(feature = "native")]
        match p[0] {
            0xd0 => {
                p[1..].fill(0);
                p[1..13].copy_from_slice(SIGNATURE);
                p[13] = VERSION;
                p[14] = status.locks;
                p[15..17].copy_from_slice(&status.millivolts.to_le_bytes());
                p[17] = status.game as u8;
                p[18..20].copy_from_slice(&(SIZE as u16).to_le_bytes());
                self.next = 0;
                self.snapshot = 0;
                return false;
            }
            0xd2 => {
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
                let valid = self.snapshot == 0xd4
                    && self.next == SIZE
                    && p[1..5] == digest(&self.bytes).to_le_bytes();
                self.snapshot = 0;
                if valid && let Some(candidate) = Config::decode(&self.bytes) {
                    if !persist(&self.bytes) {
                        p[0] = 0xfe;
                        return false;
                    }
                    *c = candidate;
                    return true;
                }
                p[0] = 255;
                return false;
            }
            _ => {}
        }
        #[cfg(not(feature = "native"))]
        let _ = (&status, &mut persist);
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
