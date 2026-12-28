use crate::{
    Binding, DEFAULT, GAME, Map, SETTINGS, TIMING,
    game_mode::GameMode,
    lighting::{Light, Rgb},
    typing::Timing,
};
use keyboard_core::engine::Settings;
pub const SIZE: usize = 1952;
pub const VERSION: u8 = 1;
pub const EDGE_PAINT: u8 = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EdgePaint {
    #[default]
    Empty,
    /// One-based, like the key paint links.
    Palette(u8),
    Custom(Rgb),
}

impl EdgePaint {
    pub fn colour(self, palette: &[Rgb; 15]) -> Option<Rgb> {
        match self {
            Self::Empty => None,
            Self::Palette(slot) => palette.get(usize::from(slot.checked_sub(1)?)).copied(),
            Self::Custom(hsv) => Some(hsv),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Text {
    bytes: [u8; 510],
    a: u8,
    b: u8,
}
impl Text {
    pub const EMPTY: Self = Self {
        bytes: [0; 510],
        a: 0,
        b: 0,
    };
    pub fn new(plain: &str, shift: &str) -> Option<Self> {
        let mut t = Self::EMPTY;
        t.a = plain.len().try_into().ok()?;
        t.b = shift.len().try_into().ok()?;
        t.bytes[..plain.len()].copy_from_slice(plain.as_bytes());
        t.bytes[255..255 + shift.len()].copy_from_slice(shift.as_bytes());
        Some(t)
    }
    pub fn plain(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.a as usize]).unwrap()
    }
    pub fn shift(&self) -> &str {
        core::str::from_utf8(&self.bytes[255..255 + self.b as usize]).unwrap()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// Raw VBUS ADC reading at a measured 5 V. Zero means uncalibrated.
    pub vbus_at_5v: u16,
    pub fps: u8,
    pub macros: keyboard_core::macros::Macros,
    pub map: Map,
    pub light: Light,
    pub scroll_hsv: Rgb,
    pub paint: [Option<Rgb>; 88],
    pub paint_slots: [u8; 88],
    pub edge_paint: [EdgePaint; 32],
    pub palette: [Rgb; 15],
    pub brush: u8,
    pub paint_mode: bool,
    pub settings: Settings,
    pub timing: Timing,
    pub game: GameMode,
    pub extra_port: bool,
    pub power_limit: bool,
    pub nkro: bool,
    pub texts: [Text; 16],
}
impl Default for Config {
    fn default() -> Self {
        let mut texts = [Text::EMPTY; 16];
        for b in DEFAULT.keys.iter().flatten() {
            if let Some(shift) = b.shift {
                texts[(b.code - 0x7e10) as usize] =
                    Text::new(b.name, if shift == b.name { "" } else { shift }).unwrap()
            }
        }
        Self {
            macros: Default::default(),
            fps: crate::board::LED_FPS,
            vbus_at_5v: 0,
            map: DEFAULT,
            settings: SETTINGS,
            timing: TIMING,
            game: GAME,
            scroll_hsv: crate::SCROLL_HSV,
            light: Light {
                effect: crate::EFFECT,
                speed: crate::SPEED,
                hsv: crate::EFFECT_HSV,
                scroll: crate::SCROLL_ENABLED.then_some(crate::SCROLL_HSV),
                game: Some(crate::GAME_HSV),
                ..Light::default()
            },
            paint: crate::PAINT_SLOTS
                .map(|slot| slot.checked_sub(1).map(|i| crate::PALETTE[i as usize])),
            paint_slots: crate::PAINT_SLOTS,
            edge_paint: [EdgePaint::Empty; 32],
            palette: crate::PALETTE,
            brush: 0,
            paint_mode: false,
            extra_port: false,
            power_limit: true,
            nkro: false,
            texts,
        }
    }
}
pub fn binding(code: u16) -> Binding {
    DEFAULT
        .keys
        .iter()
        .flatten()
        .chain(crate::board::DEFAULT.keys.iter().flatten())
        .find(|b| b.code == code)
        .copied()
        .unwrap_or(Binding {
            code,
            name: match code {
                0x7e0b => "TapHold(2)",
                0x7e0c => "TapHold(3)",
                0x7e0d => "TapHold(4)",
                0x7e10..=0x7e1f => "Text",
                0x71 => "F22",
                0x72 => "F23",
                _ => "VIA",
            },
            shift: None,
        })
}

struct Writer<'a> {
    data: &'a mut [u8],
    pos: usize,
}
impl Writer<'_> {
    // Expose the fixed widths to LLVM. Calling memcpy for every switch
    // and colour can stall scanning even before the first NVM command.
    #[inline(always)]
    fn put(&mut self, bytes: &[u8]) {
        let end = self.pos + bytes.len();
        self.data[self.pos..end].copy_from_slice(bytes);
        self.pos = end;
    }
    #[inline(always)]
    fn word(&mut self, n: u16) {
        *self.data[self.pos..].first_chunk_mut::<2>().unwrap() = n.to_le_bytes();
        self.pos += 2;
    }
    #[inline(always)]
    fn colour(&mut self, c: Option<Rgb>) {
        let [r, g, b] = c.unwrap_or_default();
        *self.data[self.pos..].first_chunk_mut::<4>().unwrap() = [u8::from(c.is_some()), r, g, b];
        self.pos += 4;
    }
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(part)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }
    fn flag(&mut self) -> Option<bool> {
        match self.byte()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.bytes(2)?.try_into().ok()?))
    }
    fn rgb(&mut self) -> Option<Rgb> {
        self.bytes(3)?.try_into().ok()
    }
    fn colour(&mut self) -> Option<Option<Rgb>> {
        let enabled = self.flag()?;
        let rgb = self.rgb()?;
        Some(enabled.then_some(rgb))
    }
    fn text(&mut self) -> Option<&'a str> {
        let n = self.byte()?;
        core::str::from_utf8(self.bytes(n as usize)?).ok()
    }
}
impl Config {
    pub fn has_edge_paint(&self) -> bool {
        self.edge_paint.iter().any(|p| *p != EdgePaint::Empty)
    }
    fn edge_bytes(&self) -> usize {
        let n: usize = self
            .edge_paint
            .iter()
            .map(|p| match p {
                EdgePaint::Empty => 0,
                EdgePaint::Palette(_) => 1,
                EdgePaint::Custom(_) => 4,
            })
            .sum();
        if n == 0 { 0 } else { 5 + n }
    }
    pub fn edge_colours(&self) -> [Option<Rgb>; 32] {
        self.edge_paint.map(|p| p.colour(&self.palette))
    }
    pub fn text_capacity(&self) -> usize {
        488usize.saturating_sub(self.macros.bytes().len() + self.edge_bytes())
    }
    pub fn macro_capacity(&self) -> usize {
        488usize
            .saturating_sub(self.text_bytes() + self.edge_bytes())
            .min(keyboard_core::macros::CAPACITY)
    }
    pub fn text_bytes(&self) -> usize {
        self.texts.iter().map(|t| t.a as usize + t.b as usize).sum()
    }
    /// Persisted format and native snapshot share the same schema. The live game flag is separate.
    pub fn encode(&self) -> Option<[u8; SIZE]> {
        if !(10..=100).contains(&self.fps)
            || self.text_bytes() > 480
            || self.macros.bytes().len() > self.macro_capacity()
        {
            return None;
        }
        let mut bytes = [0; SIZE];
        let mut w = Writer {
            data: &mut bytes,
            pos: 0,
        };
        w.put(b"DK");
        w.put(&[VERSION]);
        for layer in self.map.layers {
            w.put(&[layer.parent as u8, layer.fallback_mods]);
        }
        for b in self.map.keys.iter().flatten() {
            w.word(b.code)
        }
        let s = self.settings;
        w.put(&s.groups.to_le_bytes());
        for n in [
            s.debounce,
            s.hold_ms,
            s.dance_ms,
            self.timing.key_ms,
            self.timing.confirm_ms,
            self.timing.restore_ms,
        ] {
            w.word(n.try_into().ok()?)
        }
        for (tap, hold) in s.tap_hold {
            w.word(tap);
            w.word(hold)
        }
        for c in s.dance {
            w.word(c)
        }
        w.word(self.game.target);
        let g = self.game;
        let l = self.light;
        w.put(&[s.mask, l.effect, l.speed, l.zone, l.under]);
        for flag in [
            s.interrupt_hold,
            s.hide,
            s.add_first,
            self.extra_port,
            self.power_limit,
            self.nkro,
            g.follow,
            g.swap,
            g.bypass,
            g.led,
            l.indicators_over_off,
            l.show_paint,
        ] {
            w.put(&[flag as u8])
        }
        w.put(&l.hsv);
        w.put(&l.under_hsv);
        for c in [l.caps, l.scroll, l.game].into_iter().chain(self.paint) {
            w.colour(c)
        }
        for text in &self.texts {
            for s in [text.plain(), text.shift()] {
                w.put(&[s.len() as u8]);
                w.put(s.as_bytes())
            }
        }
        // Keep the text offsets stable. Two four-bit brush indices fit in a byte.
        // All zeroes in the extension denote a snapshot from before palette support.
        w.put(&[1]);
        for colour in self.palette {
            w.put(&colour);
        }
        for pair in self.paint_slots.chunks_exact(2) {
            if pair[0] > 15 || pair[1] > 15 {
                return None;
            }
            w.put(&[pair[0] | (pair[1] << 4)]);
        }
        w.put(&self.scroll_hsv);
        w.put(&[
            1,
            s.altgr_enabled as u8,
            s.plain_ralt as u8,
            s.altgr_extra as u8,
            s.tap_ralt as u8,
        ]);
        let macros = self.macros.bytes();
        w.word(macros.len() as u16);
        w.put(macros);
        w.put(&[self.fps, self.timing.host as u8 + 1]);
        if !matches!(self.vbus_at_5v, 0 | 2200..=4095) {
            return None;
        }
        w.word(self.vbus_at_5v);
        // Keep unpainted snapshots identical, including a completely full text pool.
        if self.has_edge_paint() {
            let mut mask = 0u32;
            for (i, p) in self.edge_paint.iter().enumerate() {
                if *p != EdgePaint::Empty {
                    mask |= 1 << i;
                }
            }
            w.put(&[1]);
            w.put(&mask.to_le_bytes());
            for p in &self.edge_paint {
                match p {
                    EdgePaint::Empty => (),
                    EdgePaint::Palette(slot @ 1..=15) => w.put(&[*slot]),
                    EdgePaint::Palette(_) => return None,
                    EdgePaint::Custom(hsv) => {
                        w.put(&[0]);
                        w.put(hsv);
                    }
                }
            }
        }
        Some(bytes)
    }
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let mut candidate = Self::default();
        candidate.read_snapshot(bytes)?;
        Some(candidate)
    }
    /// Boot directly into the caller's live configuration. Missing fields
    /// inherit defaults, and a rejected snapshot leaves no partial changes.
    #[inline(never)]
    pub fn restore_or_default(&mut self, bytes: &[u8]) -> bool {
        *self = Self::default();
        if self.read_snapshot(bytes).is_some() {
            true
        } else {
            *self = Self::default();
            false
        }
    }

    /// Decode into a fresh staging area so the MCU needs only one candidate.
    /// On any error the entire candidate must be discarded.
    #[inline(never)]
    pub(crate) fn read_snapshot(&mut self, bytes: &[u8]) -> Option<()> {
        if bytes.len() != SIZE {
            return None;
        }
        let mut r = Reader(bytes);
        if r.bytes(2)? != b"DK" || r.byte()? != VERSION {
            return None;
        }
        let c = self;
        for i in 0..c.map.layers.len() {
            let parent = r.byte()? as usize;
            if (i == 0 && parent != 0) || (i != 0 && !c.map.set_parent(i, parent)) {
                return None;
            }
            c.map.layers[i].fallback_mods = r.byte()?;
        }
        for b in c.map.keys.iter_mut().flatten() {
            *b = binding(r.word()?);
        }
        let s = &mut c.settings;
        s.groups = u32::from_le_bytes(r.bytes(4)?.try_into().ok()?);
        s.debounce = r.word()?.into();
        s.hold_ms = r.word()?.into();
        s.dance_ms = r.word()?.into();
        c.timing.key_ms = r.word()?.into();
        c.timing.confirm_ms = r.word()?.into();
        c.timing.restore_ms = r.word()?.into();
        if s.debounce > 100
            || !(50..=2550).contains(&s.hold_ms)
            || !(100..=2550).contains(&s.dance_ms)
        {
            return None;
        }
        for slot in &mut s.tap_hold {
            *slot = (r.word()?, r.word()?)
        }
        s.dance = [r.word()?, r.word()?];
        c.game.target = r.word()?;
        s.mask = r.byte()?;
        let l = &mut c.light;
        l.effect = r.byte()?;
        l.speed = r.byte()?;
        l.zone = r.byte()?;
        l.under = r.byte()?;
        if l.effect >= 10 || l.zone >= 4 || l.under >= 5 {
            return None;
        }
        s.interrupt_hold = r.flag()?;
        s.hide = r.flag()?;
        s.add_first = r.flag()?;
        c.extra_port = r.flag()?;
        c.power_limit = r.flag()?;
        c.nkro = r.flag()?;
        c.game.follow = r.flag()?;
        c.game.swap = r.flag()?;
        c.game.bypass = r.flag()?;
        c.game.led = r.flag()?;
        l.indicators_over_off = r.flag()?;
        l.show_paint = r.flag()?;
        l.hsv = r.rgb()?;
        l.under_hsv = r.rgb()?;
        l.caps = r.colour()?;
        l.scroll = r.colour()?;
        l.game = r.colour()?;
        for p in &mut c.paint {
            *p = r.colour()?
        }
        for t in &mut c.texts {
            *t = Text::new(r.text()?, r.text()?)?
        }
        if c.text_bytes() > 480 {
            return None;
        }
        match r.byte()? {
            0 => c.paint_slots.fill(0),
            1 => {
                for colour in &mut c.palette {
                    *colour = r.rgb()?;
                }
                for pair in c.paint_slots.chunks_exact_mut(2) {
                    let byte = r.byte()?;
                    pair.copy_from_slice(&[byte & 15, byte >> 4]);
                }
                c.scroll_hsv = r.rgb()?;
                match r.byte()? {
                    0 => {}
                    1 => {
                        c.settings.altgr_enabled = r.flag()?;
                        c.settings.plain_ralt = r.flag()?;
                        c.settings.altgr_extra = r.flag()?;
                        c.settings.tap_ralt = r.flag()?;
                        let n = usize::from(r.word()?);
                        if n > c.macro_capacity() {
                            return None;
                        }
                        if n != 0 {
                            c.macros = keyboard_core::macros::Macros::from_bytes(r.bytes(n)?)?;
                        }
                        match r.byte()? {
                            0 => {}
                            fps @ 10..=100 => c.fps = fps,
                            _ => return None,
                        }
                        use keyboard_core::typing::Host;
                        c.timing.host = match r.byte()? {
                            0 => c.timing.host,
                            1 => Host::Windows,
                            2 => Host::Linux,
                            3 => Host::Mac,
                            _ => return None,
                        };
                        c.vbus_at_5v = r.word()?;
                        if !matches!(c.vbus_at_5v, 0 | 2200..=4095) {
                            return None;
                        }
                        if r.0.first().copied().unwrap_or(0) != 0 {
                            if r.byte()? != 1 {
                                return None;
                            }
                            let mask = u32::from_le_bytes(r.bytes(4)?.try_into().ok()?);
                            if mask == 0 {
                                return None;
                            }
                            for (i, p) in c.edge_paint.iter_mut().enumerate() {
                                if mask & (1 << i) != 0 {
                                    *p = match r.byte()? {
                                        0 => EdgePaint::Custom(r.rgb()?),
                                        slot @ 1..=15 => EdgePaint::Palette(slot),
                                        _ => return None,
                                    };
                                }
                            }
                        }
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        Some(())
    }
}
#[test]
fn round_trip() {
    let mut c = Config::default();
    c.map.set_parent(4, 2);
    c.timing.host = keyboard_core::typing::Host::Mac;
    c.paint[10] = Some([2, 44, 55]);
    c.paint_slots[10] = 15;
    c.palette[14] = [2, 44, 55];
    for text in &mut c.texts {
        *text = Text::new("012345678901234567890123456789", "").unwrap();
    }
    assert_eq!(Config::decode(&c.encode().unwrap()), Some(c.clone()));
    c.texts[6] = Text::new("Hej!", "HEY").unwrap();
    let b = c.encode().unwrap();
    assert_eq!(Config::decode(&b), Some(c));
    assert!(Config::decode(&b[..100]).is_none());
    let mut b = b;
    b[5] = 1;
    assert!(Config::decode(&b).is_none());
    let mut live = Config::default();
    live.nkro = true;
    assert!(!live.restore_or_default(&b));
    assert_eq!(live, Config::default());
}
