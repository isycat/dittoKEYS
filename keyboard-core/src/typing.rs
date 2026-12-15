use crate::engine::Report;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Key(u16),
    AltCode(u8),
    AltX(char),
}
/// US layout. The high byte uses the same modifier encoding as ordinary bindings.
pub fn method(ch: char) -> Method {
    let plain = b"1234567890\n\x1b\x08\t -=[]\\\0;'\x60,./";
    let shift = b"!@#$%^&*()\0\0\0\0\0_+{}|\0:\"~<>?";
    if ch.is_ascii_alphabetic() {
        return Method::Key(
            (ch.to_ascii_lowercase() as u16 - 93) | if ch.is_uppercase() { 512 } else { 0 },
        );
    }
    if ch.is_ascii() && ch != '\0' {
        for (row, m) in [(plain, 0), (shift, 512)] {
            if let Some(i) = row.iter().position(|&b| b == ch as u8) {
                return Method::Key(m | (30 + i as u16));
            }
        }
    }
    if ('\u{a0}'..='ÿ').contains(&ch) {
        return Method::AltCode(ch as u8);
    }
    if ch != '\0'
        && let Some(n) = "€\0‚ƒ„…†‡ˆ‰Š‹Œ\0Ž\0\0‘’“”•–—˜™š›œ\0žŸ"
            .chars()
            .position(|c| c == ch)
    {
        return Method::AltCode(128 + n as u8);
    }
    Method::AltX(ch)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub key_ms: u32,
    pub confirm_ms: u32,
    pub restore_ms: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Ready,
    NumUp,
    Confirm,
    Play,
    RestoreUp,
    Restoring,
}
/// All transitions are driven by acknowledged reports. No blocking delays in the scan loop.
pub struct Typing {
    pub timing: Timing,
    text: [u8; 255],
    pos: usize,
    end_text: usize,
    steps: [u16; 16],
    next: usize,
    end: usize,
    phase: Phase,
    since: u32,
    last_alt: u32,
    tries: u8,
    borrowed: bool,
    unreported: bool,
    quiet: Option<u32>,
    host_clear: bool,
}
impl Typing {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            text: [0; 255],
            pos: 0,
            end_text: 0,
            steps: [0; 16],
            next: 0,
            end: 0,
            phase: Phase::Ready,
            since: 0,
            last_alt: 0,
            tries: 0,
            borrowed: false,
            unreported: false,
            quiet: None,
            host_clear: false,
        }
    }
    pub fn busy(&self) -> bool {
        self.pos < self.end_text || self.phase != Phase::Ready
    }
    pub fn owns_lock(&self, now: u32) -> bool {
        self.borrowed
            || matches!(
                self.phase,
                Phase::NumUp | Phase::Confirm | Phase::RestoreUp | Phase::Restoring
            )
            || self.quiet.is_some_and(|t| now.wrapping_sub(t) < 400)
    }
    pub fn keep_lock(&mut self) -> bool {
        if !self.borrowed {
            return false;
        }
        self.borrowed = false;
        self.unreported = false;
        self.quiet = None;
        true
    }
    pub fn start(&mut self, text: &str) {
        assert!(!self.busy());
        self.host_clear = false;
        self.pos = 0;
        self.end_text = text.len();
        self.text[..text.len()].copy_from_slice(text.as_bytes());
    }
    /// Call only after the empty HID report was accepted. Physical Ctrl can
    /// remain held while keystrokes are queued and the host sees no Ctrl.
    pub fn start_after_release(&mut self, text: &str) {
        self.start(text);
        self.host_clear = true;
    }
    fn push(&mut self, key: u16) {
        self.steps[self.end] = key;
        self.end += 1
    }
    fn plan(&mut self, how: Method, caps: bool) {
        self.next = 0;
        self.end = 0;
        match how {
            Method::Key(mut code) => {
                if caps && (4..=29).contains(&(code & 255)) {
                    code ^= 512
                }
                self.push(code);
                self.push(0)
            }
            Method::AltCode(n) => {
                self.push(0xe2);
                for digit in [0, n / 100, n / 10 % 10, n % 10] {
                    let key = if digit == 0 { 98 } else { 88 + digit };
                    self.push(0x400 | u16::from(key));
                    self.push(0xe2);
                }
                self.push(0);
            }
            Method::AltX(c) => {
                let n = c as u32;
                let digits = if n > 0xfffff {
                    6
                } else if n > 0xffff {
                    5
                } else {
                    4
                };
                for i in (0..digits).rev() {
                    let digit = ((n >> (i * 4)) & 15) as u16;
                    self.push(match digit {
                        0 => 39,
                        1..=9 => 29 + digit,
                        _ => digit - 6,
                    });
                    self.push(0);
                }
                self.push(0x41b);
                self.push(0)
            }
        }
        self.phase = Phase::Play;
    }
    pub fn poll(
        &mut self,
        now: u32,
        locks: u8,
        physical: Report,
        mut send: impl FnMut(Report) -> bool,
    ) {
        let num = locks & 1 != 0;
        let elapsed = now.wrapping_sub(self.since);
        let mut key = |code| {
            let mut r = Report::default();
            r.add(code);
            send(r)
        };
        match self.phase {
            Phase::Ready => {
                if let Some(c) = core::str::from_utf8(&self.text[self.pos..self.end_text])
                    .unwrap()
                    .chars()
                    .next()
                {
                    let how = method(c);
                    if matches!(how, Method::AltCode(_)) && !num && !self.borrowed {
                        if (self.host_clear || physical.mods & 0x11 == 0) && key(0x53) {
                            self.tries = 1;
                            self.phase = Phase::NumUp;
                            self.since = now
                        }
                        return;
                    }
                    self.pos += c.len_utf8();
                    self.plan(how, locks & 2 != 0);
                } else if self.borrowed && now.wrapping_sub(self.last_alt) >= self.timing.restore_ms
                {
                    if !num && !self.unreported {
                        if now.wrapping_sub(self.last_alt) >= 3000 {
                            self.keep_lock();
                        }
                    } else if physical.mods == 0 && physical.keys == [0; 28] && key(0x53) {
                        self.phase = Phase::RestoreUp;
                        self.since = now
                    }
                }
            }
            Phase::NumUp | Phase::RestoreUp => {
                if elapsed >= self.timing.key_ms && key(0) {
                    self.since = now;
                    if self.phase == Phase::RestoreUp {
                        self.phase = Phase::Restoring
                    } else if self.tries == 3 {
                        self.borrowed = true;
                        self.unreported = true;
                        self.phase = Phase::Ready
                    } else {
                        self.phase = Phase::Confirm
                    }
                }
            }
            Phase::Confirm => {
                if num {
                    self.borrowed = self.tries == 1;
                    self.quiet = Some(now);
                    self.phase = Phase::Ready
                } else if elapsed >= self.timing.confirm_ms
                    && (self.host_clear || physical.mods & 0x11 == 0)
                    && key(0x53)
                {
                    self.tries += 1;
                    self.since = now;
                    self.phase = Phase::NumUp
                }
            }
            Phase::Play => {
                // Only key-down needs a dwell. USB readiness paces key-up and Alt transitions.
                if self.next == 0
                    || matches!(self.steps[self.next - 1], 0 | 0xe2)
                    || elapsed >= self.timing.key_ms
                {
                    if self.next == self.end {
                        if self.steps[0] == 0xe2 {
                            self.last_alt = now
                        }
                        if self.pos == self.end_text && !send(physical) {
                            return;
                        }
                        self.phase = Phase::Ready;
                    } else if key(self.steps[self.next]) {
                        self.next += 1;
                        self.since = now
                    }
                }
            }
            Phase::Restoring => {
                if !num || elapsed >= 1000 {
                    self.keep_lock();
                    self.phase = Phase::Ready;
                    self.quiet = Some(now)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn methods() {
        assert_eq!(method('å'), Method::AltCode(229));
        assert_eq!(method('—'), Method::AltCode(151));
        assert_eq!(method('–'), Method::AltCode(150));
        assert_eq!(method('A'), Method::Key(516));
        assert_eq!(method('?'), Method::Key(0x238));
        assert_eq!(method('ツ'), Method::AltX('ツ'));
    }
    #[test]
    fn ctrl_can_remain_physically_held_after_host_release() {
        let mut typing = Typing::new(Timing {
            key_ms: 5,
            confirm_ms: 250,
            restore_ms: 400,
        });
        typing.start_after_release("ö");
        let mut physical = Report::default();
        physical.add(0xe0);
        let mut num = 0;
        let mut last = Report::default();
        for now in 0..600 {
            typing.poll(now, u8::from(now >= 10), physical, |r| {
                if r.boot()[2] == 0x53 {
                    num += 1;
                    assert_eq!(r.mods, 0);
                    assert_eq!(now, 0);
                }
                last = r;
                true
            });
        }
        assert_eq!(num, 1);
        assert_eq!(last, physical);
    }
    #[test]
    fn host_ack_and_burst() {
        let mut t = Typing::new(Timing {
            key_ms: 5,
            confirm_ms: 250,
            restore_ms: 400,
        });
        t.start("åö");
        let mut digits = [0; 8];
        let mut i = 0;
        let mut toggles = 0;
        for now in 0..800 {
            let mut held = Report::default();
            if now < 10 || (500..700).contains(&now) {
                held.mods = 1
            }
            t.poll(now, u8::from((100..710).contains(&now)), held, |r| {
                if now % 7 == 0 {
                    return false;
                }
                let code = r.boot()[2];
                if code == 83 {
                    assert_eq!(held.mods, 0);
                    toggles += 1
                }
                if code >= 89 {
                    assert!(now >= 100);
                    assert_eq!(r.mods, 4);
                    digits[i] = code;
                    i += 1
                }
                true
            })
        }
        assert_eq!(toggles, 2);
        assert_eq!(digits, [98, 90, 90, 97, 98, 90, 92, 94]);
        assert!(!t.busy());
    }
}
