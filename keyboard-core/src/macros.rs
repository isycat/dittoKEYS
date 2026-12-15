//! VIA dynamic macros as used by QMK's dynamic_keymap_macro_send.
//! Each slot is a NUL-terminated sequence of US ASCII and send-string commands.
use crate::{
    engine::Report,
    typing::{Method, method},
};

pub const COUNT: usize = 8;
/// Total wire buffer size, including a terminator for every slot.
pub const CAPACITY: usize = 480;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    Tap(u8),
    Down(u8),
    Up(u8),
    Wait(u16),
    Ascii(u8),
}

/// Read a single command and return the unconsumed suffix of the slot.
/// The prefix and opcodes match QMK's send_string_keycodes.h. A delay
/// occupies at most four decimal digits followed by a literal pipe.
pub fn decode(bytes: &[u8]) -> Option<(Step, &[u8])> {
    match bytes {
        [1, op @ 1..=3, key @ 4..=0xe7, rest @ ..] => {
            let step = match op {
                1 => Step::Tap(*key),
                2 => Step::Down(*key),
                _ => Step::Up(*key),
            };
            Some((step, rest))
        }
        [1, 4, tail @ ..] => {
            let mut ms = 0;
            for (i, &byte) in tail.iter().take(5).enumerate() {
                if byte == b'|' && i > 0 {
                    return Some((Step::Wait(ms), &tail[i + 1..]));
                }
                if !byte.is_ascii_digit() || i == 4 {
                    return None;
                }
                ms = ms * 10 + u16::from(byte - b'0');
            }
            None
        }
        [byte @ (8..=10 | 27 | 32..=127), rest @ ..] => Some((Step::Ascii(*byte), rest)),
        _ => None,
    }
}

fn valid(mut bytes: &[u8]) -> bool {
    while !bytes.is_empty() {
        let Some((_, tail)) = decode(bytes) else {
            return false;
        };
        bytes = tail;
    }
    true
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Macros {
    data: [u8; CAPACITY],
    len: usize,
}

impl Default for Macros {
    fn default() -> Self {
        Self {
            data: [0; CAPACITY],
            len: COUNT,
        }
    }
}

impl Macros {
    /// Accept a packed settings payload or the zero-padded VIA buffer.
    /// Reject incomplete transfers and any bytes past the last slot except padding.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if !(COUNT..=CAPACITY).contains(&bytes.len()) {
            return None;
        }
        let mut start = 0;
        for _ in 0..COUNT {
            let end = start + bytes[start..].iter().position(|&b| b == 0)?;
            if !valid(&bytes[start..end]) {
                return None;
            }
            start = end + 1;
        }
        if bytes[start..].iter().any(|&b| b != 0) {
            return None;
        }
        let mut result = Self {
            len: start,
            ..Self::default()
        };
        result.data[..start].copy_from_slice(&bytes[..start]);
        Some(result)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data[..self.len]
    }

    fn range(&self, slot: usize) -> Option<core::ops::Range<usize>> {
        if slot >= COUNT {
            return None;
        }
        let mut start = 0;
        for (i, bytes) in self.bytes().split(|&b| b == 0).enumerate() {
            let end = start + bytes.len();
            if i == slot {
                return Some(start..end);
            }
            start = end + 1;
        }
        None
    }

    pub fn get(&self, slot: usize) -> Option<&[u8]> {
        Some(&self.data[self.range(slot)?])
    }

    /// Replace a slot without its trailing NUL. Failure leaves every slot intact.
    pub fn replace(&mut self, slot: usize, encoded: &[u8]) -> bool {
        let Some(range) = self.range(slot) else {
            return false;
        };
        if encoded.len() > CAPACITY - (self.len - range.len()) || !valid(encoded) {
            return false;
        }
        let end = range.start + encoded.len();
        self.data.copy_within(range.end..self.len, end);
        self.data[range.start..end].copy_from_slice(encoded);
        self.len = self.len - range.len() + encoded.len();
        self.data[self.len..].fill(0);
        true
    }
}

/// Playback owns a snapshot. Later configuration writes cannot change an active chord.
pub struct Player {
    data: [u8; CAPACITY - COUNT],
    pos: usize,
    end: usize,
    held: Report,
    release_tap: bool,
    since: u32,
    delay: u32,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            data: [0; CAPACITY - COUNT],
            pos: 0,
            end: 0,
            held: Report::default(),
            release_tap: false,
            since: 0,
            delay: 0,
        }
    }
}
impl Player {
    pub fn busy(&self) -> bool {
        self.end != 0
    }
    pub fn start(&mut self, macros: &Macros, slot: usize) -> bool {
        let Some(bytes) = macros.get(slot) else {
            return false;
        };
        if bytes.is_empty() || self.busy() {
            return false;
        }
        self.data[..bytes.len()].copy_from_slice(bytes);
        self.end = bytes.len();
        self.pos = 0;
        self.held = Report::default();
        self.release_tap = false;
        self.delay = 0;
        true
    }

    /// Emit at most one report per scan. A busy USB endpoint retries the same
    /// report on the next poll. No delay or key transition starts before ACK.
    pub fn poll(&mut self, now: u32, key_ms: u32, mut send: impl FnMut(Report) -> bool) {
        if !self.busy() || now.wrapping_sub(self.since) < self.delay {
            return;
        }
        let mut next = self.pos;
        let mut report = self.held;
        let mut tap = false;
        if !self.release_tap {
            if self.pos == self.end {
                // A trailing wait or an unmatched DOWN must also release all keys.
                report = Report::default();
            } else {
                let (step, tail) = decode(&self.data[self.pos..self.end]).unwrap();
                next = self.end - tail.len();
                match step {
                    Step::Wait(ms) => {
                        self.since = now;
                        self.delay = u32::from(ms);
                        self.pos = next;
                        return;
                    }
                    Step::Down(code) => report.add(u16::from(code)),
                    Step::Up(code) => release(&mut report, code),
                    Step::Tap(code) => {
                        report.add(u16::from(code));
                        tap = true;
                    }
                    Step::Ascii(byte) => {
                        let code = match byte {
                            127 => 0x4c,
                            _ => match method(char::from(byte)) {
                                Method::Key(code) => code,
                                _ => unreachable!("validated ASCII key"),
                            },
                        };
                        report.add(code);
                        tap = true;
                    }
                }
            }
        }
        if !send(report) {
            return;
        }
        if !tap {
            self.held = report;
        }
        self.pos = next;
        self.release_tap = tap;
        self.since = now;
        self.delay = key_ms;
        if self.pos == self.end && !tap && report == Report::default() {
            self.end = 0
        }
    }
}

fn release(report: &mut Report, code: u8) {
    let mut mask = Report::default();
    mask.add(u16::from(code));
    report.mods &= !mask.mods;
    for (keys, bits) in report.keys.iter_mut().zip(mask.keys) {
        *keys &= !bits
    }
    if report.consumer == mask.consumer {
        report.consumer = 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const COPY: &[u8] = &[1, 2, 224, 1, 1, 6, 1, 3, 224];

    fn key(code: u16) -> Report {
        let mut r = Report::default();
        r.add(code);
        r
    }

    fn poll(p: &mut Player, now: u32, ack: bool) -> Option<Report> {
        let mut result = None;
        p.poll(now, 5, |r| {
            assert!(result.replace(r).is_none());
            ack
        });
        result
    }

    #[test]
    fn packed_slots_survive_shrink_grow_clear_and_padding() {
        let mut m = Macros::default();
        assert_eq!(m.bytes(), &[0; COUNT]);
        assert!(m.replace(7, b"last"));
        assert!(m.replace(0, b"start"));
        assert!(m.replace(3, COPY));
        assert!(m.replace(0, b"A"));
        assert_eq!(m.get(3), Some(COPY));
        assert_eq!(m.get(7), Some(b"last".as_slice()));
        assert_eq!(m.get(COUNT), None);
        assert_eq!(m.bytes().len(), COUNT + 5 + COPY.len());
        let mut padded = [0; CAPACITY];
        padded[..m.bytes().len()].copy_from_slice(m.bytes());
        assert_eq!(Macros::from_bytes(&padded), Some(m.clone()));
        padded[CAPACITY - 1] = 255;
        assert!(Macros::from_bytes(&padded).is_none());
        assert!(m.replace(3, &[]));
        assert!(m.replace(0, &[]));
        assert!(m.replace(7, &[]));
        assert_eq!(m, Macros::default());
        assert!(m.replace(7, &[b'x'; CAPACITY - COUNT]));
        assert_eq!(m.bytes().len(), CAPACITY);
        let before = m.clone();
        assert!(!m.replace(0, b"x"));
        assert!(!m.replace(1, &[b'a'; CAPACITY]));
        assert!(!m.replace(usize::MAX, b""));
        assert_eq!(m, before);
        assert_eq!(Macros::from_bytes(m.bytes()), Some(before));
    }

    #[test]
    fn rejects_partial_or_malformed_commands_without_mutation() {
        assert!(Macros::from_bytes(&[0; COUNT - 1]).is_none());
        assert!(Macros::from_bytes(&[0; CAPACITY + 1]).is_none());
        let mut m = Macros::default();
        assert!(m.replace(0, b"valid"));
        let before = m.clone();
        for bad in [
            &b"\x01"[..],
            &[1, 0, 4],
            &[1, 2],
            &[1, 3, 0xe8],
            &[1, 1, 0],
            &[1, 5, 4],
            b"\x01\x04|",
            b"\x01\x0412345|",
            b"\x01\x0412",
            b"\x01\x04-1|",
            b"bad\0tail",
            "å".as_bytes(),
        ] {
            assert!(!m.replace(0, bad));
            assert_eq!(m, before);
        }
        assert!(Macros::from_bytes(&[1, 1, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert_eq!(
            decode(b"\x01\x049999|A"),
            Some((Step::Wait(9999), b"A".as_slice()))
        );
    }

    #[test]
    fn chord_retries_pinned_snapshot_and_final_release() {
        let mut m = Macros::default();
        assert!(m.replace(0, COPY));
        let mut p = Player::default();
        assert!(!p.start(&m, 1));
        assert!(!p.start(&m, COUNT));
        assert!(p.start(&m, 0));
        assert!(m.replace(0, b"changed"));
        assert!(!p.start(&m, 0));
        assert_eq!(poll(&mut p, 0, false), Some(key(224)));
        assert_eq!(poll(&mut p, 8, true), Some(key(224)));
        assert_eq!(poll(&mut p, 12, true), None);
        assert_eq!(poll(&mut p, 13, true), Some(key(0x0106)));
        assert_eq!(poll(&mut p, 18, true), Some(key(224)));
        assert_eq!(poll(&mut p, 23, false), Some(Report::default()));
        assert!(p.busy());
        assert_eq!(poll(&mut p, 24, true), Some(Report::default()));
        assert!(!p.busy());
        assert_eq!(poll(&mut p, 29, true), None);
    }

    #[test]
    fn wait_wraps_time_and_unpaired_down_is_released() {
        let mut m = Macros::default();
        assert!(m.replace(0, b"\x01\x0412|\x01\x02\xe7"));
        let mut p = Player::default();
        assert!(p.start(&m, 0));
        assert_eq!(poll(&mut p, u32::MAX - 5, true), None);
        assert_eq!(poll(&mut p, 5, true), None);
        assert_eq!(poll(&mut p, 6, true), Some(key(0xe7)));
        assert_eq!(poll(&mut p, 11, true), Some(Report::default()));
        assert!(!p.busy());
    }

    #[test]
    fn ascii_shift_media_and_non_modifier_holds() {
        let mut m = Macros::default();
        let mut p = Player::default();
        assert!(m.replace(0, &[1, 2, 4, 1, 2, 0xa8, 1, 3, 4, 1, 3, 0xa8]));
        assert!(p.start(&m, 0));
        let mut chord = key(4);
        chord.add(0xa8);
        for (i, want) in [key(4), chord, key(0xa8), Report::default()]
            .into_iter()
            .enumerate()
        {
            assert_eq!(poll(&mut p, 5 * i as u32, true), Some(want));
        }
        for ascii in (32..=127).chain([8, 9, 10, 27]) {
            assert!(m.replace(0, &[ascii]));
            assert!(p.start(&m, 0));
            let down = poll(&mut p, 0, true).unwrap();
            assert_ne!(down, Report::default());
            if ascii == b'A' {
                assert_eq!(down, key(0x0204))
            }
            assert_eq!(poll(&mut p, 5, true), Some(Report::default()));
            assert!(!p.busy());
        }
    }
}
