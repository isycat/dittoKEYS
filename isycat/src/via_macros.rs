use crate::Config;
use keyboard_core::macros::{CAPACITY, COUNT, Macros};

/// VIA marks the end of the buffer nonzero before writing and clears it
/// after all chunks. Until then keep the previous sequences playable.
pub(crate) struct Upload {
    bytes: [u8; CAPACITY],
    cursor: usize,
    size: usize,
    guarded: bool,
}

impl Default for Upload {
    fn default() -> Self {
        Self {
            bytes: [0; CAPACITY],
            cursor: 0,
            size: 0,
            guarded: false,
        }
    }
}
impl Upload {
    pub fn cancel(&mut self) {
        self.size = 0;
        self.cursor = 0;
        self.guarded = false;
    }
    pub fn handle(&mut self, config: &mut Config, p: &mut [u8; 32]) -> bool {
        let cap = config.macro_capacity();
        let reject = |this: &mut Self, p: &mut [u8; 32]| {
            this.cancel();
            p[0] = 255;
            false
        };
        match p[0] {
            0x0c => p[1] = COUNT as u8,
            0x0d => p[1..3].copy_from_slice(&(cap as u16).to_be_bytes()),
            0x10 => {
                self.cancel();
                config.macros = Macros::default();
                return true;
            }
            0x0e | 0x0f => {
                let offset = usize::from(u16::from_be_bytes([p[1], p[2]]));
                let n = usize::from(p[3]);
                if n == 0 || n > 28 || offset + n > cap {
                    return reject(self, p);
                }
                if p[0] == 0x0e {
                    for (dst, i) in p[4..4 + n].iter_mut().zip(offset..) {
                        *dst = config.macros.bytes().get(i).copied().unwrap_or(0);
                    }
                    return false;
                }
                let marker = offset + 1 == cap && n == 1;
                if marker && p[4] != 0 {
                    self.cancel();
                    self.size = cap;
                    self.guarded = true;
                    self.bytes.fill(0);
                    return false;
                }
                if offset == 0 {
                    self.cursor = 0;
                    self.size = cap;
                    self.bytes.fill(0);
                }
                if self.size != cap || (offset != self.cursor && !(marker && self.guarded)) {
                    return reject(self, p);
                }
                self.bytes[offset..offset + n].copy_from_slice(&p[4..4 + n]);
                self.cursor = offset + n;
                if self.guarded && !marker {
                    return false;
                }
                let complete = self.bytes[..self.cursor]
                    .iter()
                    .filter(|&&b| b == 0)
                    .count()
                    >= COUNT;
                if !complete && self.cursor < cap {
                    return false;
                }
                let Some(next) = Macros::from_bytes(&self.bytes[..cap]) else {
                    return reject(self, p);
                };
                let changed = config.macros != next;
                config.macros = next;
                if marker || self.cursor == cap {
                    self.cancel();
                }
                return changed;
            }
            _ => unreachable!(),
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guarded_upload_is_atomic_and_uses_big_endian_offsets() {
        let mut c = Config::default();
        let mut upload = Upload::default();
        let end = ((c.macro_capacity() - 1) as u16).to_be_bytes();
        let mut p = [0; 32];
        p[..5].copy_from_slice(&[15, end[0], end[1], 1, 255]);
        assert!(!upload.handle(&mut c, &mut p));
        p[..6].copy_from_slice(&[15, 0, 0, 10, b'h', b'i']);
        assert!(!upload.handle(&mut c, &mut p));
        assert_eq!(c.macros, Macros::default());
        p[..5].copy_from_slice(&[15, end[0], end[1], 1, 0]);
        assert!(upload.handle(&mut c, &mut p));
        assert_eq!(c.macros.get(0), Some(b"hi".as_slice()));
        p[..4].copy_from_slice(&[14, 0, 0, 28]);
        assert!(!upload.handle(&mut c, &mut p));
        assert_eq!(&p[4..7], b"hi\0");
        assert_eq!(Config::decode(&c.encode().unwrap()), Some(c.clone()));
        p[..4].copy_from_slice(&[15, 0, 0, 29]);
        assert!(!upload.handle(&mut c, &mut p));
        assert_eq!(p[0], 255);
        assert_eq!(c.macros.get(0), Some(b"hi".as_slice()));
    }
}
