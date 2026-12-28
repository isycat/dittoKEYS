use crate::{Binding, Keymap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    pub group: u8,
    pub key: u8,
    pub need: u8,
    pub forbid: u8,
    pub remove: u8,
    pub send: u16,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub altgr_enabled: bool,
    pub plain_ralt: bool,
    pub altgr_extra: bool,
    pub tap_ralt: bool,
    pub extra_keys: &'static [u16],
    pub debounce: u32,
    pub hold_ms: u32,
    pub interrupt_hold: bool,
    pub dance_ms: u32,
    pub dance: [u16; 2],
    pub tap_hold: [(u16, u16); 4],
    pub rules: &'static [Rule],
    pub groups: u32,
    pub mask: u8,
    pub hide: bool,
    pub add_first: bool,
}
impl Settings {
    pub fn resolve<const L: usize, const N: usize>(
        &self,
        map: &Keymap<L, N>,
        layer: usize,
        key: usize,
    ) -> Option<crate::Resolved> {
        let mut action = map.resolve(layer, key)?;
        if action.source == 1
            && (0x7e10..=0x7e1f).contains(&action.binding.code)
            && (!self.altgr_enabled
                || (!self.altgr_extra && self.extra_keys.contains(&map.keys[0][key].code)))
        {
            let parent = map.resolve(map.layers[1].parent, key)?;
            action.binding = parent.binding;
            action.source = parent.source;
            action.mods |= map.layers[1].fallback_mods | parent.mods;
        }
        Some(action)
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Report {
    pub mods: u8,
    pub keys: [u8; 28],
    pub consumer: u16,
}
impl Report {
    pub fn add(&mut self, code: u16) {
        if (0x100..=0x1fff).contains(&code) {
            let m = (code >> 8) as u8;
            self.mods |= if m & 16 == 0 { m } else { (m & 15) << 4 };
        } else if code > 255 {
            return;
        }
        let key = code as u8;
        match key {
            0..=3 => {}
            0xe0..=0xe7 => self.mods |= 1 << (key - 0xe0),
            0xa8..=0xae => {
                self.consumer = [0xe2, 0xe9, 0xea, 0xb5, 0xb6, 0xb7, 0xcd][usize::from(key - 0xa8)]
            }
            4..=0xdf => self.keys[usize::from(key / 8)] |= 1 << (key % 8),
            _ => {}
        }
    }
    pub fn boot(self) -> [u8; 8] {
        self.boot_after([0; 8])
    }

    /// Keep surviving keys in their previous 6KRO slots, including when
    /// the first key is released while the second one is still down.
    pub fn boot_after(mut self, previous: [u8; 8]) -> [u8; 8] {
        let mut b = [0; 8];
        b[0] = self.mods;
        for i in 2..8 {
            let key = previous[i];
            if (4..=0xdf).contains(&key) {
                let byte = &mut self.keys[usize::from(key / 8)];
                let bit = 1 << (key % 8);
                if *byte & bit != 0 {
                    b[i] = key;
                    *byte &= !bit;
                }
            }
        }
        let mut n = 2;
        for (i, &byte) in self.keys.iter().enumerate() {
            let mut bits = byte;
            while bits != 0 {
                while n < 8 && b[n] != 0 {
                    n += 1;
                }
                if n == 8 {
                    b[2..].fill(1);
                    return b;
                }
                b[n] = (i * 8) as u8 + bits.trailing_zeros() as u8;
                n += 1;
                bits &= bits - 1;
            }
        }
        b
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Hid(Report),
    /// Delay release relative to the preceding successful HID write.
    TapDelay,
    Text(usize, bool),
    Action(u16),
}
#[derive(Clone, Copy, Default)]
struct Held {
    code: u16,
    mods: u8,
    remove: u8,
    since: u32,
    down: bool,
}

pub struct Engine<const N: usize> {
    held: [Held; N],
    candidate: [u32; N],
    pending: [u32; N],
    timed: bool,
    changed: [u32; N],
    hidden: u8,
    navigation: Option<usize>,
    weak: Option<usize>,
    pub settings: Settings,
    pub layer: usize,
    toggled: u32,
    altgr_tap: Option<usize>,
    pub bypass: bool,
    pub substitute: Option<(u16, u16)>,
    dance: Option<u32>,
    last: Report,
}
impl<const N: usize> Engine<N> {
    /// Keep tracking held switches while the host sleeps, but never finish
    /// a delayed tap against a host that did not see its beginning.
    pub fn discard_taps(&mut self) {
        self.dance = None;
        self.altgr_tap = None;
    }

    pub fn new(settings: Settings) -> Self {
        Self {
            held: [Held::default(); N],
            candidate: [0; N],
            pending: [0; N],
            timed: false,
            changed: [0; N],
            hidden: 0,
            navigation: None,
            weak: None,
            settings,
            layer: 0,
            toggled: 0,
            altgr_tap: None,
            bypass: false,
            substitute: None,
            dance: None,
            last: Report::default(),
        }
    }
    pub fn report(&self) -> Report {
        self.last
    }
    fn emit(&mut self, report: Report, out: &mut impl FnMut(Event)) {
        // Match the HID sequence from v12: establish modifiers before a key,
        // and release the key before dropping its modifiers.
        if report.mods != self.last.mods && report.keys != self.last.keys {
            let pressing = report
                .keys
                .iter()
                .zip(self.last.keys)
                .any(|(new, old)| new & !old != 0);
            let middle = if pressing {
                Report {
                    mods: report.mods,
                    ..self.last
                }
            } else {
                Report {
                    mods: self.last.mods,
                    ..report
                }
            };
            out(Event::Hid(middle));
        }
        if report != self.last {
            self.last = report;
            out(Event::Hid(report))
        }
    }
    fn tap(&mut self, code: u16, out: &mut impl FnMut(Event)) {
        let saved = self.last;
        let mut r = saved;
        r.add(code);
        if r == saved {
            return;
        }
        self.emit(r, out);
        out(Event::TapDelay);
        self.emit(saved, out)
    }
    fn refresh(&mut self, out: &mut impl FnMut(Event)) {
        let report = self.snapshot();
        self.emit(report, out);
    }
    fn snapshot(&mut self) -> Report {
        let mut report = Report::default();
        let mut remove = 0;
        let mut layers = self.toggled;
        for h in &self.held {
            if !h.down {
                continue;
            }
            if (0x5220..0x5240).contains(&h.code) {
                layers |= 1u32 << (h.code - 0x5220);
                report.mods |= h.mods;
                continue;
            }
            report.add(h.code);
            report.mods |= h.mods;
            remove |= h.remove;
        }
        self.layer = 31 - layers.max(1).leading_zeros() as usize;
        self.hidden &= report.mods;
        report.mods &= !(remove | self.hidden);
        report
    }
    fn restore_navigation(&mut self) {
        self.hidden = 0;
        if let Some(active) = self.navigation {
            self.held[active].remove = 0;
        }
    }
    pub fn tick(&mut self, now: u32, interrupt: bool, out: &mut impl FnMut(Event)) {
        if self
            .dance
            .is_some_and(|t| now.wrapping_sub(t) >= self.settings.dance_ms)
        {
            self.dance = None;
            self.tap(self.settings.dance[0], out);
        }
        if !self.timed {
            return;
        }
        self.timed = false;
        let mut dirty = false;
        for h in &mut self.held {
            if !h.down {
                continue;
            }
            let elapsed = now.wrapping_sub(h.since);
            match h.code {
                0x7e0a..=0x7e0d
                    if elapsed >= self.settings.hold_ms
                        || (interrupt && self.settings.interrupt_hold) =>
                {
                    h.code = self.settings.tap_hold[(h.code - 0x7e0a) as usize].1;
                    dirty = true;
                }
                0x7e0a..=0x7e0d => self.timed = true,
                _ => {}
            }
        }
        if dirty {
            self.refresh(out)
        }
    }
    pub fn change<const L: usize>(
        &mut self,
        map: &Keymap<L, N>,
        i: usize,
        down: bool,
        now: u32,
        out: &mut impl FnMut(Event),
    ) {
        if i >= N || self.held[i].down == down {
            return;
        }
        self.tick(now, down, out);
        if !down {
            let h = core::mem::take(&mut self.held[i]);
            // v12 MD_BOOT measures the hold on release, even if Fn went up first.
            if h.code == 0x7e06 && now.wrapping_sub(h.since) >= 500 {
                out(Event::Action(0x7c00));
            }
            if self.navigation == Some(i) {
                self.navigation = None;
            }
            if self.weak == Some(i) {
                self.weak = None;
            }
            if self.altgr_tap == Some(i) {
                self.altgr_tap = None;
                if self.settings.tap_ralt {
                    self.tap(0xe6, out);
                }
            }
            if (0x7e0a..=0x7e0d).contains(&h.code) {
                self.tap(self.settings.tap_hold[(h.code - 0x7e0a) as usize].0, out)
            }
            self.refresh(out);
            return;
        }
        self.altgr_tap = None;
        if let Some(index) = self.weak.take() {
            // QMK clears weak modifiers on the next press, in the same
            // report as that key. Keep the underlying usage held.
            self.held[index].code &= 0xff;
            self.last = self.snapshot();
        }
        let Some(mut action) = self.settings.resolve(map, self.layer, i) else {
            return;
        };
        // A key bound on AltGr itself sends just that key. An earlier chord in
        // the same hold may have pressed Right Alt, so let go of it first.
        if self.layer == 1
            && action.source == 1
            && action.mods == 0
            && matches!(action.binding.code, 4..=0xdf | 0x100..=0x1fff)
        {
            let mut sent = false;
            for held in &mut self.held {
                if held.down && held.code == 0x5221 {
                    sent |= held.mods & 64 != 0;
                    held.mods &= !64;
                }
            }
            if sent {
                self.refresh(out);
            }
        }
        // v12 keeps physical Right Alt pressed after the first ordinary
        // chord. Remaining letters in that hold must stay ordinary chords.
        if action.source == 1
            && (0x7e10..=0x7e1f).contains(&action.binding.code)
            && self
                .held
                .iter()
                .any(|h| h.down && h.code == 0x5221 && h.mods & 64 != 0)
        {
            let Some(parent) = map.resolve(map.layers[1].parent, i) else {
                return;
            };
            action.binding = parent.binding;
            action.mods |= parent.mods;
        }
        let Binding { mut code, .. } = action.binding;
        if L > 1
            && (code == 0x7e08
                || (code == 0xe6 && self.settings.plain_ralt && self.settings.altgr_enabled))
        {
            code = 0x5221;
        }
        if let Some((from, to)) = self.substitute
            && code == from
            && to != 0
        {
            // F1 is handled before the Right Alt fallback. Its synthetic
            // Alt must neither latch AltGr nor qualify as physical Alt.
            if (0x100..0x2000).contains(&to) && (4..0xe0).contains(&(to as u8)) {
                self.weak = Some(i);
            }
            self.held[i] = Held {
                code: to,
                down: true,
                since: now,
                ..Held::default()
            };
            self.refresh(out);
            return;
        }
        let mut h = Held {
            code,
            mods: action.mods,
            since: now,
            down: true,
            remove: 0,
        };
        let mut mods = self.last.mods;
        if (0xe0..=0xe7).contains(&code) && self.layer == 1 {
            h.mods &= !64;
        } else if action.mods & 64 != 0 {
            for held in &mut self.held {
                if held.down
                    && held.code == 0x5220 + self.layer as u16
                    && map.layers[self.layer].fallback_mods == 64
                {
                    held.mods |= 64;
                    h.mods &= !64;
                }
            }
            if h.mods & 64 == 0 && (mods | self.hidden) & 64 == 0 {
                self.refresh(out);
                mods = self.last.mods;
            }
        }
        if matches!(code, 0x5200..=0x527f) && code != 0x5221 {
            self.restore_navigation();
        }
        if (0x7e10..=0x7e1f).contains(&code) {
            h.mods = 0;
            out(Event::Text((code - 0x7e10) as usize, mods & 0x22 != 0))
        } else if matches!(code,0x5200..=0x521f|0x5260..=0x527f) {
            let layer = usize::from(code & 31);
            if layer < L {
                if code < 0x5220 {
                    self.toggled = 1 << layer;
                    for held in &mut self.held {
                        if (0x5220..0x5240).contains(&held.code) {
                            held.code = 0;
                            held.mods = 0;
                        }
                    }
                } else {
                    self.toggled ^= 1 << layer;
                }
            }
            h.code = 0;
        } else if (0x5220..0x5240).contains(&code) {
            let layer = (code - 0x5220) as usize;
            if layer >= L {
                h.code = 0
            } else if self.bypass && layer == 1 {
                h.code = 0xe6
            } else if layer == 1 {
                self.altgr_tap = Some(i);
            }
        } else if code == 0x7e07 {
            if self.dance.take().is_some() {
                self.tap(self.settings.dance[1], out)
            } else {
                self.dance = Some(now)
            }
        } else if code >= 0x2000 {
            if !matches!(code, 0x7e06 | 0x7e0a..=0x7e0d) {
                out(Event::Action(code))
            }
        } else if !(0xe0..=0xe7).contains(&code) {
            // A suppressed modifier is still physically down. Match the next
            // chord against that state, but mask Alt only when visible.
            let held = mods | self.hidden;
            let base = (held | held >> 4) & 15;
            let rule = self.settings.rules.iter().find(|rule| {
                !self.bypass
                    && self.navigation.is_none()
                    && h.mods == 0
                    && rule.key as u16 == code
                    && self.settings.groups & (1 << rule.group) != 0
                    && base & rule.need == rule.need
                    && base & rule.forbid == 0
            });
            if let Some(rule) = rule {
                self.navigation = Some(i);
                h.code = rule.send;
                h.remove = held & (rule.remove | (rule.remove << 4));
                let restore = self.hidden & !h.remove;
                self.hidden &= h.remove;
                if h.remove & mods & 0x44 != 0 {
                    // v12 restores Ctrl in the F22 packet itself when
                    // Ctrl+Left is followed by Ctrl+Alt+Right.
                    let mut restored = self.last;
                    restored.mods |= restore;
                    let mut masked = restored;
                    masked.add(self.settings.mask as u16);
                    if masked != restored {
                        out(Event::Hid(masked));
                        out(Event::TapDelay);
                        out(Event::Hid(restored));
                        self.last = restored;
                    }
                }
                if h.remove != 0 && self.settings.add_first {
                    let mut r = self.last;
                    r.mods |= restore | (rule.send >> 8) as u8;
                    self.emit(r, out)
                }
                if self.settings.hide {
                    self.hidden |= mods & h.remove
                }
            } else {
                // v12 passes a second overlapping trigger through unchanged.
                // Restore suppressed modifiers before that key goes down.
                self.restore_navigation();
            }
        }
        self.timed |= h.down && matches!(h.code, 0x7e0a..=0x7e0d);
        self.held[i] = h;
        self.refresh(out)
    }
    /// Row bits are sampled together. Time is a wrapping millisecond counter.
    pub fn scan<const L: usize>(
        &mut self,
        map: &Keymap<L, N>,
        rows: &[u32],
        cols: usize,
        now: u32,
        out: impl FnMut(Event),
    ) {
        self.scan_micros(map, rows, cols, now, now.wrapping_mul(1000), out)
    }
    /// Keep gesture timers in milliseconds, but measure switch stability at sample precision.
    pub fn scan_micros<const L: usize>(
        &mut self,
        map: &Keymap<L, N>,
        rows: &[u32],
        cols: usize,
        now: u32,
        micros: u32,
        mut out: impl FnMut(Event),
    ) {
        assert!((1..=32).contains(&cols) && rows.len() * cols == N);
        self.tick(now, false, &mut out);
        let mask = u32::MAX >> (32 - cols);
        for (row, &bits) in rows.iter().enumerate() {
            let changed = (bits ^ self.candidate[row]) & mask;
            self.candidate[row] = bits;
            let mut work = changed | self.pending[row];
            while work != 0 {
                let col = work.trailing_zeros() as usize;
                let bit = 1 << col;
                work &= work - 1;
                let i = row * cols + col;
                let down = bits & bit != 0;
                if changed & bit != 0 {
                    self.changed[i] = micros;
                }
                self.pending[row] &= !bit;
                if down != self.held[i].down {
                    if micros.wrapping_sub(self.changed[i])
                        >= self.settings.debounce.saturating_mul(1000)
                    {
                        self.change(map, i, down, now, &mut out)
                    } else {
                        self.pending[row] |= bit;
                    }
                }
            }
        }
    }
}
