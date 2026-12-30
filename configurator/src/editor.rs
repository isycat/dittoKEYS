use isycat::{Binding, Config, KEYS, binding};
use std::sync::Arc;
pub const SPACE: u16 = 0x2c;
/// Respect the system setting for the continuous LED preview. The preview
/// switch can override the initial choice without changing board settings.
#[cfg(target_family = "wasm")]
pub(crate) fn motion_enabled() -> bool {
    use wasm_bindgen::JsCast;
    fn reduced() -> Option<bool> {
        let w = web_sys::window()?;
        let matcher = js_sys::Reflect::get(&w, &"matchMedia".into())
            .ok()?
            .dyn_into::<js_sys::Function>()
            .ok()?;
        let result = matcher
            .call1(&w, &"(prefers-reduced-motion: reduce)".into())
            .ok()?;
        js_sys::Reflect::get(&result, &"matches".into())
            .ok()?
            .as_bool()
    }
    !reduced().unwrap_or(false)
}
#[cfg(windows)]
pub(crate) fn motion_enabled() -> bool {
    #[cfg(test)]
    if std::env::var_os("DITTOKEYS_TEST_REDUCED_MOTION").is_some() {
        return false;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut i32, flags: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut enabled = 1i32;
    // SAFETY: this read-only action writes one Win32 BOOL into the caller's buffer.
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut enabled, 0) == 0 || enabled != 0
    }
}
#[cfg(not(any(windows, target_family = "wasm")))]
pub(crate) fn motion_enabled() -> bool {
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Key,
    Tap(usize),
    Hold(usize),
    Dance(usize),
    Game,
    Mask,
    Macro,
}
impl Target {
    pub fn label(self) -> String {
        match self {
            Self::Tap(i) => format!("Tap {}", i + 1),
            Self::Hold(i) => format!("Hold {}", i + 1),
            Self::Dance(i) => format!("{} tap{}", i + 1, if i == 0 { "" } else { "s" }),
            Self::Game => "F1 replacement".into(),
            Self::Mask => "Alt mask".into(),
            Self::Macro => "Macro key".into(),
            Self::Key => "Keymap".into(),
        }
    }
    pub fn accepts(self, code: u16) -> bool {
        match self {
            Self::Key => true,
            Self::Mask => (4..=0x73).contains(&code),
            Self::Macro => code < 0x2000 && matches!(code&255,4..=0x73|0xa8..=0xae|0xe0..=0xe7),
            _ => {
                code == 0 || (code < 0x2000 && matches!(code&255,4..=0x73|0xa8..=0xae|0xe0..=0xe7))
            }
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Keymap,
    Behaviour,
    Typing,
    Lighting,
    Game,
    Device,
    Update,
    Macros,
    Layout,
    #[cfg(not(target_family = "wasm"))]
    Ide,
}
/// The tabs of the Lighting page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lights {
    Effect,
    Paint,
    Indicators,
}
type PointerStart = Option<(compost_ui::PointerId, compost_ui::PxPosition)>;

#[derive(Clone)]
pub struct Editor {
    pub device: Option<Arc<crate::descriptor::Device>>,
    pub sequence: crate::macro_editor::Selection,
    pub files: crate::files::Files,
    pub bounds: Arc<std::sync::Mutex<[compost_ui::PxRect; isycat::ROWS * isycat::COLS]>>,
    pub drop_target: Option<usize>,
    // Pointer bookkeeping has no visual state. Pressing a key must not
    // rebuild the entire editor before the click or drag is recognized.
    drag: Arc<std::sync::Mutex<PointerStart>>,
    pub config: Arc<Config>,
    pub saved: Arc<Config>,
    undo: Vec<Arc<Config>>,
    adjusting: Option<Arc<()>>,
    redo: Vec<Arc<Config>>,
    pub key: usize,
    pub layer: usize,
    pub page: Page,
    pub behaviour: u8,
    pub target: Target,
    pub query: String,
    /// One bit per key group. A zero mask includes every group.
    pub key_groups: u16,
    pub mods: u16,
    pub status: String,
    pub busy: bool,
    pub connected: bool,
    pub paired: Option<String>,
    pub live: crate::connection::Live,
    pub link: Option<crate::connection::Link>,
    pub locks: u8,
    pub voltage: u16,
    pub telemetry: crate::connection::Telemetry,
    pub calibration: String,
    pub text_slot: usize,
    pub text_selected: bool,
    pub draft: String,
    pub shift: String,
    pub trial: String,
    pub lights: Lights,
    pub paint_until: Option<compost_ui::time::Instant>,
    pub animate: bool,
    pub hit: u32,
    pub brush: Option<[u8; 3]>,
    pub slot: Option<usize>,

    pub request_read: bool,
    #[cfg(not(target_family = "wasm"))]
    pub update: crate::updates::Question,
    pub epoch: u32,
}
impl Default for Editor {
    fn default() -> Self {
        let config = Arc::new(Config::default());
        let trial = config
            .texts
            .iter()
            .map(|t| t.plain())
            .filter(|s| !s.is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join(" ");
        let initial = usize::from(config.brush.saturating_sub(1)).min(config.palette.len() - 1);
        Self {
            files: Default::default(),
            device: None,
            sequence: Default::default(),
            bounds: Arc::new(std::sync::Mutex::new(
                [compost_ui::PxRect::ZERO; isycat::ROWS * isycat::COLS],
            )),
            drop_target: None,
            drag: Default::default(),
            saved: config.clone(),
            draft: config.texts[0].plain().into(),
            shift: config.texts[0].shift().into(),
            config,
            undo: vec![],
            adjusting: None,
            redo: vec![],
            key: KEYS[0].index,
            layer: 0,
            page: Page::Keymap,
            behaviour: 0,
            target: Target::Key,
            query: String::new(),
            key_groups: 0,
            mods: 0,
            status: String::new(),
            busy: false,
            connected: false,
            paired: None,
            live: Default::default(),
            link: None,
            locks: 0,
            voltage: 0,
            telemetry: Default::default(),
            calibration: String::new(),
            text_slot: 0,
            text_selected: false,
            trial,
            lights: Lights::Effect,
            paint_until: None,
            animate: motion_enabled(),
            hit: 0,
            brush: Some(isycat::PALETTE[initial]),
            slot: Some(initial),

            request_read: false,
            #[cfg(not(target_family = "wasm"))]
            update: Default::default(),
            epoch: 0,
        }
    }
}
impl Editor {
    pub fn info(&self) -> &crate::descriptor::Device {
        if let Some(device) = self.device.as_deref() {
            device
        } else {
            crate::descriptor::Device::offline()
        }
    }
    pub fn changed(&self) -> bool {
        self.config != self.saved
    }
    pub fn history_len(&self, undo: bool) -> usize {
        if undo {
            self.undo.len()
        } else {
            self.redo.len()
        }
    }
    #[cfg(any(test, target_family = "wasm"))]
    #[cfg(test)]
    pub fn has(&self, undo: bool) -> bool {
        if undo {
            !self.undo.is_empty()
        } else {
            !self.redo.is_empty()
        }
    }
    pub fn target_label(&self, target: Target) -> String {
        let b = &self.info().behaviour;
        match target {
            Target::Tap(i) => b.tap_label.replace("{n}", &(i + 1).to_string()),
            Target::Hold(i) => b.hold_label.replace("{n}", &(i + 1).to_string()),
            _ => target.label(),
        }
    }
    pub fn edit(&mut self, change: impl FnOnce(&mut Config)) {
        self.adjusting = None;
        if self.busy || self.files.loader_running() {
            return;
        }
        let before = self.config.clone();
        change(Arc::make_mut(&mut self.config));
        if self.config.edge_paint != before.edge_paint
            && self.config.macros.bytes().len() > self.config.macro_capacity()
        {
            self.config = before;
            self.status =
                "No space for more edge colours. Shorten text or macros, or use palette colours."
                    .into();
            return;
        }
        if self.config != before {
            // A new branch from the keyboard baseline drops any redoable
            // import. Redo itself must still wait for explicit approval.
            if before == self.saved && !self.live.active() {
                self.live = Default::default();
            }
            if self.undo.len() >= 64 {
                self.undo.remove(0);
            }
            self.undo.push(before);
            self.edited();
            self.redo.clear();
            self.status.clear();
            self.request_read = false;
        }
    }
    fn edited(&mut self) {
        if self.connected && self.link.is_some() && !self.telemetry.read_only {
            self.live.edited();
        }
    }

    /// A file or an offline draft requires explicit approval before going live.
    pub fn stage(&mut self, change: impl FnOnce(&mut Config)) {
        let before = self.config.clone();
        self.edit(change);
        if self.config != before && self.connected && self.changed() {
            self.live.stage();
        }
    }
    /// Keep a slider drag live without consuming the undo history per pixel.
    pub fn adjust(&mut self, gesture: Arc<()>, change: impl FnOnce(&mut Config)) {
        if self.busy || self.files.loader_running() {
            return;
        }
        if self
            .adjusting
            .as_ref()
            .is_some_and(|id| Arc::ptr_eq(id, &gesture))
        {
            let previous = self.config.edge_paint;
            change(Arc::make_mut(&mut self.config));
            if self.config.edge_paint != previous
                && self.config.macros.bytes().len() > self.config.macro_capacity()
            {
                Arc::make_mut(&mut self.config).edge_paint = previous;
                self.status = "No space for more edge colours. Shorten text or macros, or use palette colours.".into();
                return;
            }
            self.edited();
            if self.undo.last() == Some(&self.config) {
                self.undo.pop();
                self.adjusting = None;
            }
        } else {
            let before = self.config.clone();
            self.edit(change);
            if self.config != before {
                self.adjusting = Some(gesture)
            }
        }
    }
    pub fn history(&mut self, undo: bool) {
        self.adjusting = None;
        if self.busy || self.files.loader_running() {
            return;
        }
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(old) = from.pop() {
            to.push(std::mem::replace(&mut self.config, old));
            self.edited();
            self.status.clear();
            self.load_text(self.text_slot)
        }
    }
    pub fn read(&mut self, c: Config, locks: u8, voltage: u16) {
        self.adjusting = None;
        self.config = Arc::new(c);
        self.saved = self.config.clone();
        self.live = Default::default();
        self.connected = true;
        self.locks = locks;
        self.voltage = voltage;
        self.undo.clear();
        self.redo.clear();
        self.status.clear();
        self.request_read = false;
        self.load_text(self.text_slot);
    }
    /// Whether a key takes the brush's colour rather than being selected.
    pub fn painting(&self) -> bool {
        self.page == Page::Lighting && self.lights == Lights::Paint
    }
    pub fn show_lights(&mut self, tab: Lights) {
        self.lights = tab;
        if tab != Lights::Paint {
            self.paint_until = None
        }
    }
    pub fn select(&mut self, key: usize) {
        self.key = key;
        if self.painting() {
            self.paint(Some(key))
        }
    }
    pub fn brush_colour(&self) -> Option<[u8; 3]> {
        self.slot.map(|i| self.config.palette[i]).or(self.brush)
    }
    pub fn edge_brush(&self) -> isycat::EdgePaint {
        use isycat::EdgePaint;
        match (self.slot, self.brush) {
            (Some(i), _) => EdgePaint::Palette(i as u8 + 1),
            (_, Some(hsv)) => EdgePaint::Custom(hsv),
            _ => EdgePaint::Empty,
        }
    }

    /// Adding light to a hidden edge enables only the missing zone.
    pub fn reveal_edge(c: &mut Config) {
        c.light.zone &= !1;
        if c.light.under == 4 {
            c.light.under = 0;
        }
    }

    pub fn fill_edge(&mut self, paint: isycat::EdgePaint) {
        self.edit(|c| {
            if paint != isycat::EdgePaint::Empty {
                Self::reveal_edge(c);
                c.light.show_paint = true;
            }
            c.edge_paint.fill(paint);
        });
    }
    pub fn paint(&mut self, key: Option<usize>) {
        let brush = self.brush_colour();
        let slot = self.slot.map_or(0, |i| i as u8 + 1);
        self.edit(|c| {
            if brush.is_some() {
                c.light.show_paint = true;
            }
            for position in KEYS {
                if key.is_none_or(|k| k == position.index) {
                    c.paint[position.index] = brush;
                    c.paint_slots[position.index] = slot;
                }
            }
        });
    }
    pub fn update_colour(&mut self, hsv: [u8; 3], gesture: Arc<()>) {
        if let Some(i) = self.slot {
            self.adjust(gesture, |c| {
                c.palette[i] = hsv;
                for (p, &link) in c.paint.iter_mut().zip(&c.paint_slots) {
                    if usize::from(link) == i + 1 {
                        *p = Some(hsv)
                    }
                }
            });
        } else {
            self.brush = Some(hsv)
        }
    }
    pub fn reset_palette(&mut self) {
        let palette = self.info().defaults.palette;
        self.edit(|c| {
            c.palette = palette;
            for (p, &link) in c.paint.iter_mut().zip(&c.paint_slots) {
                if link > 0 {
                    *p = Some(palette[usize::from(link - 1)])
                }
            }
        });
    }
    pub fn drag(&self) -> PointerStart {
        *self.drag.lock().unwrap()
    }
    pub fn set_drag(&self, start: PointerStart) {
        *self.drag.lock().unwrap() = start;
    }
    pub fn navigate(&mut self, page: Page) {
        if self.files.loader_running() {
            return;
        }
        self.request_read = false;
        self.set_drag(None);
        self.drop_target = None;
        self.page = page;
        self.target = Target::Key;
        if page == Page::Typing {
            // Opening the page must not focus and scroll to an arbitrary
            // text. A row click or an explicit key binding opens its editor.
            self.text_selected = false;
        }
        if page != Page::Lighting {
            self.paint_until = None;
            self.lights = Lights::Effect
        }
        self.status.clear();
    }

    pub fn game_active(&self) -> bool {
        if self.config.game.follow && !self.connected {
            self.locks & 1 != 0
        } else {
            self.config.game.active
        }
    }
    pub fn cancel_pick(&mut self) {
        self.navigate(match self.target {
            Target::Macro => Page::Macros,
            Target::Game => Page::Game,
            _ => Page::Behaviour,
        });
    }
    pub fn pick(&mut self, target: Target) {
        self.navigate(Page::Keymap);
        self.target = target;
        self.query.clear();
        self.key_groups = 0;
        self.mods = 0;
        self.epoch += 1;
    }
    pub fn assign(&mut self, code: u16) {
        let t = self.target;
        if !t.accepts(code) {
            self.status = "Choose a keyboard or media key.".into();
            return;
        }
        if t == Target::Macro {
            self.sequence.key = code;
            self.mods = 0;
            self.navigate(Page::Macros);
            return;
        }
        if (0x7700..=0x7707).contains(&code) {
            let slot = usize::from(code - 0x7700);
            if self.config.macros.get(slot).is_some_and(|s| s.is_empty()) {
                self.open_macro(slot);
                return;
            }
        }
        if (0x7e10..=0x7e1f).contains(&code) {
            let i = usize::from(code - 0x7e10);
            if self.config.texts[i] == isycat::Text::EMPTY {
                self.navigate(Page::Typing);
                self.load_text(i);
                return;
            }
        }
        self.set_binding(t, code);
        self.mods = 0;
        match t {
            Target::Key => {}
            Target::Game => self.navigate(Page::Game),
            _ => self.navigate(Page::Behaviour),
        }
    }
    pub fn set_binding(&mut self, t: Target, code: u16) {
        let (l, k) = (self.layer, self.key);
        self.edit(|c| match t {
            Target::Key => c.map.keys[l][k] = binding(code),
            Target::Mask => c.settings.mask = code as u8,
            Target::Tap(i) => c.settings.tap_hold[i].0 = code,
            Target::Hold(i) => c.settings.tap_hold[i].1 = code,
            Target::Dance(i) => c.settings.dance[i] = code,
            Target::Game => c.game.target = code,
            Target::Macro => unreachable!(),
        });
    }
    /// Whether every key that is Space on Base also sends a plain Space on AltGr.
    pub fn plain_space(&self) -> bool {
        let keys = &self.config.map.keys;
        let mut spaces = keys[0]
            .iter()
            .zip(&keys[1])
            .filter(|(base, _)| base.code == SPACE)
            .peekable();
        spaces.peek().is_some() && spaces.all(|(_, altgr)| altgr.code == SPACE)
    }
    pub fn set_plain_space(&mut self, on: bool) {
        self.edit(|c| {
            for k in 0..c.map.keys[0].len() {
                if c.map.keys[0][k].code == SPACE {
                    c.map.keys[1][k] = if on {
                        binding(SPACE)
                    } else {
                        Binding::TRANSPARENT
                    };
                }
            }
        })
    }
    /// Takes the key out of a field. The two that can't go without one get
    /// back the key they start with.
    pub fn load_text(&mut self, index: usize) {
        self.text_slot = index;
        self.text_selected = true;
        self.epoch = self.epoch.wrapping_add(1);
        self.draft = self.config.texts[index].plain().into();
        self.shift = self.config.texts[index].shift().into();
    }
    pub fn save_text(&mut self, assign: bool) {
        let i = self.text_slot;
        let Some(text) = isycat::Text::new(&self.draft, &self.shift) else {
            self.status = "Each text can contain up to 255 UTF-8 bytes.".into();
            return;
        };
        let mut next = self.config.clone();
        Arc::make_mut(&mut next).texts[i] = text;
        if next.macros.bytes().len() > next.macro_capacity() || next.text_bytes() > 480 {
            self.status =
                "Text and macros share storage. Shorten this entry or remove another one.".into();
            return;
        }
        let (l, k) = (self.layer, self.key);
        self.edit(|c| {
            c.texts[i] = text;
            if assign {
                c.map.keys[l][k] = binding(0x7e10 + i as u16)
            }
        });
        if assign {
            self.navigate(Page::Keymap)
        }
    }
    pub fn save_trial(&mut self) {
        if self.busy || self.trial.is_empty() {
            return;
        }
        if let Some(i) = self
            .config
            .texts
            .iter()
            .position(|t| t.plain() == self.trial)
        {
            self.load_text(i);
            return;
        }
        let Some(i) = self
            .config
            .texts
            .iter()
            .position(|t| *t == isycat::Text::EMPTY)
        else {
            self.status = "All text slots are in use. Clear a slot first.".into();
            return;
        };
        let shift = if self.trial.chars().count() == 1 && self.trial.to_uppercase() != self.trial {
            self.trial.to_uppercase()
        } else {
            String::new()
        };
        if self.trial.len() > 255
            || self.trial.len() + shift.len() + self.config.text_bytes()
                > self.config.text_capacity()
        {
            self.status = "This text will not fit alongside the other texts and macros.".into();
            return;
        }
        let entry = isycat::Text::new(&self.trial, &shift).unwrap();
        self.edit(|c| c.texts[i] = entry);
        self.load_text(i);
    }
    fn remove_text(c: &mut Config, i: usize) {
        c.texts[i] = isycat::Text::EMPTY;
        for (layer, keys) in c.map.keys.iter_mut().enumerate() {
            for b in keys {
                if b.code == 0x7e10 + i as u16 {
                    *b = binding(u16::from(layer != 0));
                }
            }
        }
    }
    pub fn clear_text(&mut self) {
        let i = self.text_slot;
        self.edit(|c| Self::remove_text(c, i));
        self.load_text(i);
    }
    pub fn remove_pack(&mut self, letters: &str) {
        self.edit(|c| {
            for i in 0..c.texts.len() {
                let t = c.texts[i];
                if t.plain().chars().count() == 1
                    && letters.contains(t.plain())
                    && (t.shift().is_empty()
                        || t.shift() == t.plain()
                        || t.shift() == t.plain().to_uppercase()
                        || t.plain() == "ß" && t.shift() == "ẞ")
                {
                    Self::remove_text(c, i)
                }
            }
        });
        self.load_text(self.text_slot);
    }
    pub fn pack(&mut self, letters: &str, upper: &str) {
        let mut next = self.config.clone();
        for (i, ch) in letters.chars().enumerate() {
            let plain = ch.to_string();
            if next.texts.iter().any(|t| t.plain() == plain) {
                continue;
            }
            let Some(slot) = next.texts.iter().position(|t| *t == isycat::Text::EMPTY) else {
                self.status = "Not enough empty text slots for this pack.".into();
                return;
            };
            let shift = upper
                .chars()
                .nth(i)
                .map(|c| c.to_string())
                .unwrap_or_default();
            Arc::make_mut(&mut next).texts[slot] = isycat::Text::new(&plain, &shift).unwrap();
        }
        if next.macros.bytes().len() > next.macro_capacity() || next.text_bytes() > 480 {
            self.status = "Not enough text storage for this pack.".into();
            return;
        }
        self.edit(|c| c.texts = next.texts.clone());
        self.load_text(self.text_slot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn palette_tracks_only_linked_keys() {
        let mut e = Editor::default();
        e.slot = Some(0);
        e.paint(None);
        e.slot = None;
        e.brush = Some([0, 2, 4]);
        e.paint(Some(25));
        e.slot = Some(0);
        e.update_colour([3, 5, 7], Arc::new(()));
        assert_eq!(e.config.paint_slots[25], 0);
        assert_eq!(e.config.paint[25], Some([0, 2, 4]));
        assert_eq!(e.config.paint[26], Some([3, 5, 7]));
        e.history(true);
        assert_eq!(e.config.paint[26], Some(isycat::PALETTE[0]));
    }
    #[test]
    fn slider_drag_is_a_single_edit() {
        let mut e = Editor::default();
        let id = Arc::new(());
        for value in 0..=255 {
            e.adjust(id.clone(), |c| c.light.hsv[0] = value);
        }
        assert_eq!(e.undo.len(), 1);
        e.history(true);
        assert!(!e.changed());
        e.history(false);
        assert_eq!(e.config.light.hsv[0], 255);
        let id = Arc::new(());
        for value in [128, 255] {
            e.adjust(id.clone(), |c| c.light.hsv[0] = value);
        }
        assert_eq!(e.undo.len(), 1);
    }
    #[test]
    fn edit_history_and_branch() {
        let mut e = Editor::default();
        let pause = KEYS.iter().find(|k| k.id == "paus").unwrap().index;
        e.select(pause);
        e.assign(22);
        assert!(e.changed());
        e.history(true);
        assert!(!e.changed());
        e.history(false);
        assert_eq!(e.config.map.keys[0][pause].code, 22);
        e.history(true);
        e.assign(23);
        assert!(!e.has(false))
    }
    #[test]
    fn assign_text_is_one_undo() {
        let mut e = Editor::default();
        e.select(KEYS.iter().find(|k| k.id == "a").unwrap().index);
        e.load_text(15);
        e.draft = "Älg".into();
        e.save_text(true);
        assert_eq!(e.config.map.keys[0][25].code, 0x7e1f);
        e.history(true);
        assert!(!e.changed())
    }
    #[test]
    fn plain_space_switch_binds_only_space_on_altgr() {
        let mut e = Editor::default();
        let space = KEYS.iter().find(|k| k.id == "spc").unwrap().index;
        let before = e.config.map.clone();
        assert!(e.plain_space());
        e.set_plain_space(false);
        assert!(!e.plain_space());
        assert_eq!(e.config.map.resolve(1, space).unwrap().mods, 64);
        e.set_plain_space(true);
        assert!(e.plain_space());
        assert_eq!(e.config.map, before);
        e.edit(|c| c.map.keys[0][space] = Binding::NONE);
        assert!(!e.plain_space(), "no Space key on Base");
    }
    #[test]
    fn pack_adds_only_missing_letters() {
        let mut e = Editor::default();
        e.pack("åÆø", "ÅÆØ");
        e.pack("åÆø", "ÅÆØ");
        assert_eq!(
            e.config.texts.iter().filter(|t| t.plain() == "å").count(),
            1
        );
    }
}
