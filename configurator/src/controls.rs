//! The ditto design in one place. Colours, sizes, text styles and shared
//! controls live here, so that no screen carries its own copy.
//! Numbers follow `standard/tokens/tokens.json` and `standard/01-components.md`
//! in dittoUX-standards.
use super::*;
use compost_components::{
    md3::theme::TextStyle,
    modifier::ModifierExt as _,
    shape_def::{RoundedCorner, Shape},
};
pub use compost_foundation::modifier::Padding;
use compost_foundation::modifier::{ClickableArgs, InteractionState, SemanticsArgs};
use ditto::{DARK_COLORS, DittoColors};
use std::{cell::RefCell, rc::Rc, sync::Arc};

// Text and accents.
pub const INK: u32 = 0xecebf5;
pub const MUTED: u32 = 0xa9a7c1;
pub const WARN: u32 = 0xf2c14e;
pub const WHITE: u32 = 0xffffff;
pub const BLACK: u32 = 0x000000;
/// The opacity of anything switched off.
pub const OFF: f32 = 0.38;

/// Code, in the Night variant of Tokyo Night by Enkia (MIT). It is the only code theme.
mod code {
    pub const GROUND: u32 = 0x1a1b26;
    pub const LINE: u32 = 0x1e202e;
    pub const TEXT: u32 = 0xa9b1d6;
    pub const KEYWORD: u32 = 0xbb9af7;
    pub const FUNCTION: u32 = 0x7aa2f7;
    pub const FIELD: u32 = 0x7dcfff;
    pub const LOCAL: u32 = 0xc0caf5;
    pub const PARAMETER: u32 = 0xe0af68;
    pub const ANNOTATION: u32 = 0xbb9af7;
    pub const TYPE: u32 = 0x0db9d7;
    pub const STRING: u32 = 0x9ece6a;
    pub const NUMBER: u32 = 0xff9e64;
    pub const COMMENT: u32 = 0x51597d;
}

/// The drawn keyboard. Its own light colours come from the LEDs.
pub mod board {
    pub const GROUND: u32 = 0x14131b;
    pub const CASE_TOP: u32 = 0x2c2b38;
    pub const CASE_EDGE: u32 = 0x47455a;
    pub const CASE_MID: u32 = 0x17161f;
    /// A key as the page about it shows it: its edge, its face and its foot.
    pub const KEY_EDGE: u32 = 0x4d4b60;
    pub const KEY: [u32; 2] = [0x363545, 0x292835];
    pub const KEY_FOOT: u32 = 0x1b1a24;
    /// A key while painting, before it has a colour of its own.
    pub const BLANK: [u32; 2] = [0x33323f, 0x2a2935];
    pub const LEGEND: u32 = 0xc9c7da;
    pub const SUB: u32 = 0xc4c2d8;
    /// A key whose light is off.
    pub const UNLIT: [u32; 2] = [0x262532, 0x1f1e2a];
    pub const UNLIT_FOOT: u32 = 0x15141d;
    /// How much of a key shows when the page isn't about it.
    pub const FADED: f32 = 0.3;
    /// Which part of the firmware a key action comes from.
    pub const PERSONAL: u32 = 0x9d8ff0;
    pub const FROM_BOARD: u32 = 0x5fb3cc;

    // The drawing at its full size, in dp. It scales with the pitch.
    pub const WIDEST: f64 = 1138.;
    /// The least window has room for this much.
    pub const NARROWEST: f64 = 540.;
    pub const PITCH: f64 = 60.;
    pub const PAD: f64 = 14.;
    pub const SPACE: f64 = 5.;
    /// The gap under the function row.
    pub const BREAK: f64 = 17.;
    pub const FOOT: f64 = 5.;
    /// How high the effect's own colour stands on a key while painting.
    pub const PAINT_FOOT: f64 = 4.;
    pub const RADIUS: f64 = 7.;
    pub const CASE_RADIUS: f64 = 16.;
    pub const INSET: [f64; 2] = [7., 6.];
    pub const LEGEND_SIZE: [f64; 2] = [10., 14.];
    pub const SUB_SIZE: f64 = 10.5;
    /// Lower than this a key has room for one legend.
    pub const TWO_LEGENDS: f64 = 40.;
    pub const RING: [f64; 2] = [3., 2.];
    pub const LED: f64 = 8.;
    pub const CHANGED: f64 = 6.;
}

/// The window around a page.
pub mod frame {
    /// The rail stands beside the page from this width.
    pub const WIDE: f64 = 900.;
    /// The header is one line from this width.
    pub const ONE_LINE: f64 = 760.;
    pub const START: [f64; 2] = [1280., 900.];
    pub const LEAST: [f64; 2] = [660., 550.];
    pub const RAIL: f64 = 88.;
    /// Below this width use the bottom bar, touch dialogs and compact preview action.
    pub const DESKTOP_FROM: f64 = 600.;
    /// Align the device and primary action with the first rail control.
    pub const HEADER: f64 = 60.;
    pub const LOCK_ROW: f64 = 32.;
    /// What stands between the keyboard's name and its state, over the row's
    /// own gap.
    pub const AFTER_NAME: f64 = 24.;
    pub const NOTICE: f64 = 660.;
}

// Sizes, in dp. Screens name these rather than writing their own.
pub const HAIR: f64 = 1.;
/// The line under a value, and round what has the focus.
pub const EDGE: f64 = 2.;
/// Between the keys of one shortcut, and between words.
pub const KEY_GAP: f64 = 3.;
pub const GAP_XS: f64 = 4.;
pub const GAP_S: f64 = 6.;
pub const GAP: f64 = 8.;
pub const GAP_L: f64 = 12.;
pub const GAP_XL: f64 = 16.;
pub const CARD_GAP: f64 = 10.;
pub const CARD_PAD: f64 = 20.;
/// Between a picture and the words about it.
pub const CARD_ICON_GAP: f64 = 14.;
pub const BUTTON: f64 = 32.;
pub const RADIUS: f64 = 8.;
pub const ICON_L: f64 = 18.;
pub const PICKER_KEY_HEIGHT: f64 = 28.;
pub const PICKER_SEARCH_MIN: f64 = 150.;
const PICKER_ROWS: usize = 5;
pub const EFFECT_TILE: [f64; 2] = [130., 62.];
pub const EFFECT_HEIGHT: f64 = 32.;
/// A raindrop, where the effect picture shows one light.
pub const DROP: [f64; 2] = [24., 10.];
/// The colour the firmware gives a fresh hit.
pub const HIT: u32 = 0xf3374b;
/// Tabs over the keyboard, and the fields beside them.
pub const TABS: f64 = 34.;
pub const PARENT: f64 = 96.;
/// A firmware file and its button.
pub const TRAY: f64 = 260.;
/// The label column in front of a field.
pub const LABEL: f64 = 96.;
/// The same column where the names are longer.
pub const NAMES_WIDE: f64 = 124.;
pub const NAMES_LONG: f64 = 176.;
pub const NAMES_LONGEST: f64 = 204.;
/// How far a job is, at the end of its row.
#[cfg(any(windows, target_family = "wasm"))]
pub const BAR: f64 = 180.;
/// Over and under the two lines of keys of a saved text, [`GAP_S`] apart: its row is 52 high.
pub const TEXT_PAD: f64 = 5.;
/// A saved text's first letters, in front of how they are typed.
pub const LETTERS: f64 = 56.;
/// A page read from top to bottom, such as an update.
pub const COLUMN: f64 = 840.;
/// Source code on its own page, and inside a card.
pub const EDITOR: f64 = 452.;
pub const EDITOR_SMALL: f64 = 246.;
/// The widest the page grows.
pub const PAGE_MAX: f64 = 1560.;
/// A page's buttons go under its name below this width.
pub const NARROW_HEADER: f64 = 700.;
/// A key's width on the hardware layout, and the least that holds a name.
pub const LAYOUT_PITCH: f64 = 56.;
pub const LETTERED: f64 = 26.;
/// The matrix's row names, and its rows.
pub const MATRIX: [f64; 2] = [58., 25.];
/// Two cards stand side by side from this width.
pub const TWO_COLUMNS: f64 = 860.;
pub const THREE_COLUMNS: f64 = 1080.;

pub fn color(rgb: u32) -> Color {
    Color::from_srgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}
pub fn faint(rgb: u32, alpha: f32) -> Color {
    color(rgb).with_alpha(alpha)
}
/// The colours of the ditto theme, with code in Tokyo Night.
pub fn palette() -> DittoColors {
    DittoColors {
        syntax_ground: color(code::GROUND),
        syntax_line: color(code::LINE),
        syntax_text: color(code::TEXT),
        syntax_keyword: color(code::KEYWORD),
        syntax_declaration: color(code::FUNCTION),
        syntax_function: color(code::FUNCTION),
        syntax_static: color(code::FUNCTION),
        syntax_field: color(code::FIELD),
        syntax_local: color(code::LOCAL),
        syntax_parameter: color(code::PARAMETER),
        syntax_annotation: color(code::ANNOTATION),
        syntax_type: color(code::TYPE),
        syntax_string: color(code::STRING),
        syntax_number: color(code::NUMBER),
        syntax_comment: color(code::COMMENT),
        ..DARK_COLORS.clone()
    }
}
fn corner(radius: f64) -> RoundedCorner {
    RoundedCorner::relative(0., Dp(radius), 2.)
}
pub fn rounded(radius: f64) -> Shape {
    corners(radius, radius)
}
/// A shape with its own left and right corners, as in a joined row.
fn corners(left: f64, right: f64) -> Shape {
    Shape::RoundedRectangle {
        top_left: corner(left),
        bottom_left: corner(left),
        top_right: corner(right),
        bottom_right: corner(right),
    }
}
pub fn size(w: f64, h: f64) -> Modifier {
    Modifier::new().size(Dp(w), Dp(h))
}
pub fn wide() -> Modifier {
    Modifier::new().fill_max_width()
}
pub fn weight(w: f32) -> Modifier {
    Modifier::new().weight(w)
}
pub fn gap(w: f64, h: f64) {
    spacer().modifier(size(w, h));
}
/// Pushes what follows to the far end of a row or column.
pub fn stretch() {
    spacer().modifier(weight(1.));
}

pub const SANS: &str = "Roboto Flex";
/// Register the bundled faces once per session, before text is measured.
pub fn load_fonts() {
    let mut fonts = compost_components::md3::text::write_font_system();
    let db = fonts.db_mut();
    for face in [
        &include_bytes!("../fonts/RobotoFlex.ttf")[..],
        // Arrows, Shift, Enter and other key legends absent from Roboto Flex.
        &include_bytes!("../fonts/Inter-Symbols.ttf")[..],
    ] {
        db.load_font_data(face.to_vec());
    }
    db.set_sans_serif_family(SANS);
}

#[derive(Clone, Copy, PartialEq)]
pub struct Type(f64, f64, u16);
/// Text sized by the drawing it belongs to, such as a key legend.
pub fn drawn(sz: f64, weight: u16) -> Type {
    Type(sz, (sz * 1.25).round(), weight)
}
impl Type {
    pub fn height(self) -> f64 {
        self.1
    }
    pub fn style(self) -> TextStyle {
        self.family(SANS)
    }
    fn family(self, family: &'static str) -> TextStyle {
        TextStyle {
            font_size: Dp(self.0),
            line_height: Some(Dp(self.1)),
            font_weight: self.2,
            font_family: Some(family),
            letter_spacing: Dp(0.),
            italic: false,
            font_features: None,
            stroke: None,
        }
    }
}
/// The most lines a text of ours takes.
pub const LINES: usize = 12;
/// The ink of what is said aside.
pub fn quiet() -> Color {
    Ditto::colors().on_surface_variant
}
/// Words with keys among them. A key is always drawn as one, never written out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said(Vec<Piece>);
#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Words(String),
    Keys(Vec<String>),
}
impl From<&str> for Said {
    fn from(words: &str) -> Self {
        words.to_owned().into()
    }
}
impl From<&String> for Said {
    fn from(words: &String) -> Self {
        words.clone().into()
    }
}
impl From<String> for Said {
    fn from(words: String) -> Self {
        Self(if words.is_empty() {
            Vec::new()
        } else {
            vec![Piece::Words(words)]
        })
    }
}
impl Said {
    /// Words of ours in which each shortcut stands between backticks.
    pub fn marked(words: &str) -> Self {
        let mut said = Self::default();
        for (at, part) in words.split('`').enumerate() {
            let part = part.trim();
            if at % 2 == 1 {
                said = said.keys(part.split('+'));
            } else if !part.is_empty() {
                said = said.words(part);
            }
        }
        said
    }
    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.0.push(Piece::Words(words.into()));
        self
    }
    /// Keys held together.
    pub fn keys<K: Into<String>>(mut self, keys: impl IntoIterator<Item = K>) -> Self {
        let keys = keys.into_iter().map(Into::into).collect();
        self.0.push(Piece::Keys(keys));
        self
    }
    pub fn and(mut self, more: Self) -> Self {
        self.0.extend(more.0);
        self
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Whether any of it is drawn as a key.
    pub fn has_keys(&self) -> bool {
        (self.0.iter()).any(|piece| matches!(piece, Piece::Keys(_)))
    }
    /// As it is read out.
    pub fn plain(&self) -> String {
        let mut said = String::new();
        for piece in &self.0 {
            let next = match piece {
                Piece::Words(words) => words.clone(),
                Piece::Keys(keys) => keys.join("+"),
            };
            if !said.is_empty() && !next.starts_with(CLOSES) {
                said.push(' ');
            }
            said.push_str(&next);
        }
        said
    }
}
/// What stands right after a key, with no space.
const CLOSES: [char; 2] = ['.', ','];
/// Words that break into lines, with the keys among them drawn as keys.
pub fn said(said: Said, style: TextStyle, ink: Color) {
    if let [Piece::Words(words)] = said.0.as_slice() {
        text(words.clone()).style(style).color(ink).lines(LINES);
        return;
    }
    // Each word on its own, so that the line breaks between any two.
    let mut parts: Vec<(Piece, Option<String>)> = Vec::new();
    for piece in &said.0 {
        match piece {
            Piece::Keys(_) => parts.push((piece.clone(), None)),
            Piece::Words(words) => {
                for word in words.split(' ').filter(|word| !word.is_empty()) {
                    match parts.last_mut() {
                        Some((Piece::Keys(_), after @ None)) if word.starts_with(CLOSES) => {
                            *after = Some(word.to_owned());
                        }
                        _ => parts.push((Piece::Words(word.to_owned()), None)),
                    }
                }
            }
        }
    }
    let label = SemanticsArgs::labelled(said.plain());
    flow_row()
        .modifier(Modifier::new().clear_and_set_semantics(label))
        .item_spacing(Dp(KEY_GAP))
        .line_spacing(Dp(EDGE))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            for (piece, after) in &parts {
                match (piece.clone(), after.clone()) {
                    (Piece::Words(word), _) => {
                        text(word).style(style).color(ink);
                    }
                    (Piece::Keys(keys), None) => {
                        // Two shortcuts side by side stand further apart than the keys of one.
                        keycaps(keys).modifier(Modifier::new().padding_symmetric(Dp(1.), Dp(0.)));
                    }
                    (Piece::Keys(keys), Some(after)) => line_of(1., move || {
                        let before = Padding::new(Dp(1.), Dp(0.), Dp(0.), Dp(0.));
                        keycaps(keys.clone()).modifier(Modifier::new().padding(before));
                        text(after.clone()).style(style).color(ink);
                    }),
                }
            }
        });
}
/// Words that explain what is over them.
pub fn note(words: impl Into<Said>) {
    said(words.into(), Ditto::types().small, quiet());
}
/// A setting with a line under it that has keys in it.
pub fn explained(about: Said, setting: impl Fn() + 'static) {
    column()
        .modifier(wide())
        .item_spacing(Dp(EDGE))
        .children(move || {
            setting();
            said(about.clone(), Ditto::types().caption, quiet());
        });
}
/// Something worth knowing before going on.
pub fn warn(words: impl Into<String>) {
    notice_bar(words).tone(Tone::Warning).in_panel(true);
}
/// A result or an error under the control that caused it.
pub fn outcome(result: Result<String, String>) {
    match result {
        Ok(words) => note(words),
        Err(words) => {
            notice_bar(words).tone(Tone::Failed).in_panel(true);
        }
    }
}
/// The room inside a card of this width.
pub fn inside(width: f64) -> f64 {
    width - 2. * CARD_PAD
}
/// A step or an action with how it stands: a picture, what it is, and its
/// button. Rows that belong together stand in [`joined`].
pub fn action_row(
    symbol: Symbol,
    tint: Color,
    name: &'static str,
    detail: impl Into<Said>,
    action: impl Fn() + 'static,
) {
    const LEAST: f64 = 44.;
    let (detail, action) = (detail.into(), Rc::new(action));
    card(move || {
        let (detail, action) = (detail.clone(), action.clone());
        row()
            .modifier(wide().default_min_size(Dp(0.), Dp(LEAST)))
            .item_spacing(Dp(CARD_ICON_GAP))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                icon(symbol).size(Dp(ICON_L)).tint(tint);
                let detail = detail.clone();
                column()
                    .modifier(weight(1.))
                    .item_spacing(Dp(EDGE))
                    .children(move || {
                        text(name).style(Ditto::types().label);
                        if !detail.is_empty() {
                            note(detail.clone());
                        }
                    });
                action();
            });
    })
    .kind(CardKind::Item);
}
/// Rows that belong together, two apart.
#[cfg(any(windows, target_family = "wasm"))]
pub fn joined(rows: impl Fn() + 'static) {
    column()
        .modifier(wide())
        .item_spacing(Dp(EDGE))
        .children(rows);
}
/// The name of a part of a page, over its cards.
pub fn part(name: &'static str) {
    text(name)
        .modifier(Modifier::new().padding(Padding::new(Dp(0.), Dp(GAP), Dp(0.), Dp(0.))))
        .style(Ditto::types().title);
}
/// A card's title with something at its end.
pub fn titled(name: impl Into<String>, end: impl Fn() + 'static) {
    let (name, end) = (name.into(), Rc::new(end));
    row()
        .modifier(wide())
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            text(name.clone())
                .modifier(weight(1.))
                .style(Ditto::types().title)
                .color(Ditto::colors().on_surface)
                .lines(2);
            end();
        });
}
/// A card's title with the part of the firmware it belongs to.
pub fn titled_from(name: impl Into<String>, source: Option<&str>) {
    let source = source.map(str::to_owned);
    titled(name, move || source_badge(source.as_deref()));
}
/// The way back from a page that another page opens, with the page's own
/// actions at the end.
pub fn page_header(path: Vec<Crumb>, end: impl Fn() + 'static) {
    let end = Rc::new(end);
    row()
        .modifier(wide().height(Dp(BUTTON)))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            breadcrumbs(path.clone()).docked(true).modifier(weight(1.));
            end();
        });
}
/// Where a part of the firmware comes from.
pub fn source_badge(source: Option<&str>) {
    match source {
        Some(id) => badge(format!("Board · {id}"))
            .tone(Tone::Outside)
            .icon(icons::MEMORY),
        None => badge("Yours · isycat")
            .tone(Tone::Chosen)
            .icon(icons::PERSON),
    };
}
/// A name and its value, as in a description of the keyboard.
pub fn described(name: &'static str, value: impl Into<String>) {
    let value = value.into();
    if value.is_empty() {
        return;
    }
    property_row(name, move || {
        read_value(value.clone());
    });
}
/// A kept value hands the next key back to the view. Compost only calls
/// this handler after the field has accepted its contents.
pub fn leave_field() -> bool {
    compost_ui::focus::clear_focus(false);
    true
}

/// Keep the usual arithmetic and units, but reject invalid typed values
/// instead of silently clamping or rounding them to fit the firmware.
pub fn whole_numbers(min: u32, max: u32) -> ditto::AnyMaths {
    struct Bounded {
        maths: ditto::AnyMaths,
        min: u32,
        max: u32,
    }
    impl ditto::Maths for Bounded {
        fn work(&self, text: &str, unit: Option<&Measure>) -> ditto::Worked {
            let result = self.maths.work(text, unit);
            let ditto::Worked::Value { value, plain } = result else {
                return result;
            };
            // Converting seconds to milliseconds can introduce round-off.
            let whole = value.round();
            let tolerance = 4. * f64::EPSILON * whole.abs().max(1.);
            if (value - whole).abs() > tolerance
                || !(f64::from(self.min)..=f64::from(self.max)).contains(&whole)
            {
                return ditto::Worked::Wrong(ditto::Refusal::unfinished(format!(
                    "Enter a whole number from {} to {}.",
                    self.min, self.max
                )));
            }
            ditto::Worked::Value {
                value: whole,
                plain,
            }
        }
    }
    ditto::AnyMaths::new(Bounded {
        maths: ditto::AnyMaths::current(),
        min,
        max,
    })
}

// Browser clipboard reads are asynchronous. Keep the last setting available
// between rows there, and keep driven checks off the user's clipboard.
#[cfg(any(test, target_family = "wasm"))]
thread_local! {
    static COPIED_SETTING: RefCell<Option<String>> = const { RefCell::new(None) };
}
fn copy_setting(text: &str) {
    #[cfg(any(test, target_family = "wasm"))]
    COPIED_SETTING.set(Some(text.to_owned()));
    #[cfg(not(test))]
    compost_platform::clipboard::set_text(text);
}
fn pasted_setting() -> Option<String> {
    #[cfg(any(test, target_family = "wasm"))]
    return COPIED_SETTING.with_borrow(Clone::clone);
    #[cfg(not(any(test, target_family = "wasm")))]
    compost_platform::clipboard::get_text()
}
pub fn setting_menu<T: Copy + PartialEq + 'static>(
    value: T,
    default: Option<T>,
    text: String,
    parse: impl Fn(&str) -> Option<T> + 'static,
    set: impl Fn(T) + Clone + 'static,
) -> Vec<MenuEntry> {
    let paste = set.clone();
    let mut entries = vec![
        MenuItem::new("Copy", move || copy_setting(&text)).into(),
        MenuItem::new("Paste", move || {
            if let Some(v) = pasted_setting().and_then(|s| parse(s.trim()))
                && v != value
            {
                paste(v);
            }
        })
        .into(),
    ];
    if let Some(default) = default {
        entries.push(
            MenuItem::new("Back to default", move || set(default))
                .enabled(default != value)
                .into(),
        );
    }
    entries
}

#[compost]
pub fn setting_switch(
    #[prop(into)] name: String,
    value: bool,
    default: bool,
    set: compost_ui::CallbackWith<bool>,
    #[prop(into)] about: Option<String>,
    #[prop(into)] tip: Option<String>,
    enabled: Option<bool>,
) {
    let enabled = enabled.unwrap_or(true);
    ditto::context_menu(
        move || {
            if enabled {
                setting_menu(
                    value,
                    Some(default),
                    value.to_string(),
                    |s| s.parse().ok(),
                    move |v| set.call(v),
                )
            } else {
                Vec::new()
            }
        },
        move || {
            switch_row(name.clone(), value, move |v| set.call(v))
                .enabled(enabled)
                .about_optional(about.clone())
                .tip_optional(tip.clone())
                .changed_optional((enabled && value != default).then(|| default.to_string()))
                .on_back(move || set.call(default));
        },
    );
}

/// A whole number with its name. A drag or a typed number is one edit.
pub fn amount(
    name: impl Into<String>,
    value: u32,
    min: u32,
    max: u32,
    step: u32,
    unit: Option<Measure>,
    set: impl Fn(u32, Arc<()>) + 'static,
) {
    amount_with_tip(name, (value, None), min..=max, step, unit, None, set);
}
pub fn setting_amount(
    name: impl Into<String>,
    (value, default): (u32, u32),
    range: std::ops::RangeInclusive<u32>,
    step: u32,
    unit: Option<Measure>,
    set: impl Fn(u32, Arc<()>) + 'static,
) {
    amount_with_tip(name, (value, Some(default)), range, step, unit, None, set);
}
pub fn amount_with_tip(
    name: impl Into<String>,
    (value, default): (u32, Option<u32>),
    range: std::ops::RangeInclusive<u32>,
    step: u32,
    unit: Option<Measure>,
    tip: Option<&str>,
    set: impl Fn(u32, Arc<()>) + 'static,
) {
    let (min, max) = range.into_inner();
    let name = name.into();
    let gesture = remember(|| Rc::new(RefCell::new(Arc::new(())))).get();
    let set = Rc::new(set);
    let (reset, assign) = (set.clone(), set.clone());
    property_row(name.clone(), move || {
        let (live, ends) = (gesture.clone(), gesture.clone());
        let (shows, keeps) = (set.clone(), set.clone());
        number_field(
            f64::from(value),
            move |v: f64| {
                let id = ends.replace(Arc::new(()));
                keeps(v.round() as u32, id);
            },
            name.clone(),
        )
        .modifier(weight(1.))
        .unit_optional(unit.clone())
        .limits(Limits::new(min.into(), max.into()))
        .maths(whole_numbers(min, max))
        .on_enter(leave_field)
        .step(step.into())
        .decimals(0)
        .on_live(move |v: f64| shows(v.round() as u32, live.borrow().clone()));
    })
    .tip_optional(tip.map(str::to_owned))
    .changed_optional(default.filter(|&d| d != value).map(|d| d.to_string()))
    .on_back(move || {
        if let Some(d) = default {
            reset(d, Arc::new(()));
        }
    })
    .menu(move || {
        let assign = assign.clone();
        setting_menu(
            value,
            default,
            value.to_string(),
            move |s| s.parse().ok().filter(|v| (min..=max).contains(v)),
            move |v| assign(v, Arc::new(())),
        )
    });
}
/// What is typed shows at once wherever else it is read, and Escape brings
/// back what stood before.
pub fn draft(value: &str, set: impl Fn(String) + 'static) -> Typed {
    let before = remember(|| Rc::new(RefCell::new(None::<String>))).get();
    let (was, set) = (value.to_owned(), Rc::new(set));
    let (kept, sets) = (before.clone(), set.clone());
    Typed {
        types: Rc::new(move |typed| match typed {
            Some(typed) => {
                before.borrow_mut().get_or_insert_with(|| was.clone());
                sets(typed);
            }
            None => {
                let first = before.borrow_mut().take();
                if let Some(first) = first {
                    sets(first);
                }
            }
        }),
        keeps: Rc::new(move |typed| {
            kept.borrow_mut().take();
            set(typed);
        }),
    }
}
/// The two ends of a [`draft`]: each letter, and what is kept.
pub struct Typed {
    pub types: Rc<dyn Fn(Option<String>)>,
    pub keeps: Rc<dyn Fn(String)>,
}
/// Text of several lines that counts as it is typed.
pub fn typed_area(value: &str, name: &'static str, least: usize, set: impl Fn(String) + 'static) {
    let Typed { types, keeps } = draft(value, set);
    text_area(value, move |s: String| keeps(s), name)
        .modifier(wide())
        .least(least)
        .on_draft(move |s: Option<String>| types(s));
}
/// The field for a key, which the picker on the Keymap page fills. What `types` is drawn as keys, any other action by its
/// name.
pub fn key_field(
    value: Option<String>,
    types: bool,
    name: impl Into<String>,
    pick: impl Fn() + 'static,
) {
    let name = name.into();
    let keys = value.clone().filter(|_| types);
    let value = if keys.is_some() {
        Some(String::new())
    } else {
        value
    };
    let pick = Rc::new(pick);
    boxed()
        .modifier(weight(1.))
        .alignment(Alignment::CenterStart)
        .children(move || {
            let pick = pick.clone();
            single_reference_field(value.clone(), move || pick(), name.clone())
                .placeholder("Choose a key");
            if let Some(keys) = keys.clone() {
                let label = SemanticsArgs::labelled(keys.clone());
                let start = Padding::new(Dp(GAP), Dp(0.), Dp(0.), Dp(0.));
                keycaps(vec![keys]).modifier(
                    Modifier::new()
                        .padding(start)
                        .clear_and_set_semantics(label),
                );
            }
        });
}
/// A row whose name has a key in it.
pub fn keyed_row(name: Said, value: impl Fn() + 'static) {
    let value = Rc::new(value);
    boxed()
        .modifier(wide())
        .alignment(if Ditto::touch() {
            Alignment::TopStart
        } else {
            Alignment::CenterStart
        })
        .children(move || {
            let value = value.clone();
            property_row("", move || value());
            said(name.clone(), Ditto::types().small, quiet());
        });
}
/// Whether a binding types a key, alone or with others held.
pub fn is_key(code: u16) -> bool {
    code < 0x2000
}
/// A key legend. Lit keys carry a shadow, so that it reads on any colour.
pub fn legend_at(m: Modifier, s: &str, kind: Type, ink: u32, shadow: bool) {
    let label = compost_components::md3::text::text(s)
        .modifier(m)
        .style(kind.style())
        .color(color(ink))
        .single_line(true);
    if shadow {
        label.shadow(compost_components::md3::text::TextShadow {
            color: faint(BLACK, 0.75),
            offset: compost_ui::PxPosition::from_f32_xy(1., 1.),
            blur_sigma: 0.,
        });
    }
}
/// The coloured square beside a legend entry.
pub fn swatch(shade: u32, side: f64, radius: f64) {
    spacer().modifier(size(side, side).background_with_shape(color(shade), rounded(radius)));
}
/// Presses without Material's 48 dp minimum target, which would push the
/// design's 28 and 32 dp controls apart.
pub fn press(
    m: Modifier,
    label: impl Into<String>,
    enabled: bool,
    interaction: State<InteractionState>,
    click: impl Fn() + 'static,
) -> Modifier {
    m.clickable(ClickableArgs {
        label: Some(label.into()),
        role: Some(compost_ui::accesskit::Role::Button),
        enabled,
        interaction_state: Some(interaction),
        on_click: click.into(),
        ..Default::default()
    })
}
/// A ground that answers the pointer, as every control's does.
pub fn grounded(
    m: Modifier,
    ground: Color,
    interaction: State<InteractionState>,
    radius: f64,
) -> Modifier {
    let colors = Ditto::colors();
    let layer = interaction.with(|s| {
        if s.is_pressed() {
            colors.state_pressed
        } else if s.is_hovered() {
            colors.state_hover
        } else {
            Color::TRANSPARENT
        }
    });
    m.background_with_shape(ground, rounded(radius))
        .background_with_shape(layer, rounded(radius))
}
fn ring(m: Modifier, interaction: State<InteractionState>, radius: f64) -> Modifier {
    if interaction.with(|s| s.is_focused() && !s.is_hovered() && !s.is_pressed()) {
        m.border_with_shape(Dp(EDGE), Ditto::colors().primary, rounded(radius))
    } else {
        m
    }
}

/// Page from a complete row, even after a partial wheel or touch scroll.
/// Keep one row in common so no binding can fall between pages.
fn picker_page(offset: f32, pitch: f32, forward: bool) -> f32 {
    let rows = offset / pitch;
    let step = (PICKER_ROWS - 1) as f32;
    let start = if forward {
        rows.floor() + step
    } else {
        rows.ceil() - step
    };
    start.max(0.) * pitch
}

/// Keep both scroll controls outside the key grid and reserve their width
/// even at the ends, so the rows never reflow as the controls change.
pub fn picker_rows(content: impl Fn() + 'static) {
    use compost_components::md3::scrollable::remember_scroll_state;
    use compost_ui::Px;
    let scroll = remember_scroll_state();
    // FlowRow rounds each height and gap separately at fractional scaling.
    let key = Px::from(Dp(PICKER_KEY_HEIGHT)).to_f32();
    let gap = Px::from(Dp(GAP_S)).to_f32();
    let pitch = key + gap;
    let height = Dp::from_pixels_f32(PICKER_ROWS as f32 * pitch - gap);
    let content = Rc::new(content);
    row()
        .modifier(wide().height(height))
        .item_spacing(Dp(GAP_S))
        .children(move || {
            let content = content.clone();
            column()
                .modifier(
                    weight(1.)
                        .fill_max_height()
                        .vertical_scroll(scroll.controller()),
                )
                .children(move || content());
            column()
                .modifier(
                    Modifier::new()
                        .width(Ditto::sizes().control)
                        .fill_max_height(),
                )
                .children(move || {
                    if scroll.max_value() <= 0.5 {
                        return;
                    }
                    for forward in [false, true] {
                        let (symbol, label, enabled) = if forward {
                            stretch();
                            (
                                DittoIcons::KEYBOARD_ARROW_DOWN,
                                "Next key rows",
                                scroll.can_scroll_forward(),
                            )
                        } else {
                            (
                                DittoIcons::KEYBOARD_ARROW_UP,
                                "Previous key rows",
                                scroll.can_scroll_backward(),
                            )
                        };
                        icon_button(symbol, label, move || {
                            let target =
                                picker_page(scroll.value(), pitch, forward).min(scroll.max_value());
                            if crate::editor::motion_enabled() {
                                scroll.animate_scroll_to(target);
                            } else {
                                scroll.scroll_to(target);
                            }
                        })
                        .enabled(enabled);
                    }
                });
        });
}

#[test]
fn picker_pages_align_after_partial_scrolls() {
    for pitch in [34., 43., 51.] {
        for offset in [0., 0.25, 0.75] {
            let at = (8. + offset) * pitch;
            assert_eq!(picker_page(at, pitch, true), 12. * pitch);
            assert_eq!(
                picker_page(at, pitch, false),
                if offset == 0. { 4. * pitch } else { 5. * pitch }
            );
        }
        assert_eq!(picker_page(pitch, pitch, false), 0.);
    }
}

/// A binding in the picker, with a second legend only when it adds information.
pub fn picker_chip(
    m: Modifier,
    ground: Color,
    texts: [String; 2],
    name: String,
    current: bool,
    enabled: bool,
    click: impl Fn() + 'static,
) {
    const RADIUS: f64 = 6.;
    let style = TextStyle {
        font_size: Dp(13.),
        line_height: Some(Dp(18.)),
        ..Ditto::types().key
    };
    let interaction = remember(InteractionState::new);
    let m = m
        .size_in(Some(Dp(30.)), None, None, None)
        .height(Dp(PICKER_KEY_HEIGHT))
        .alpha(if enabled { 1. } else { OFF });
    let m = grounded(m, ground, interaction, RADIUS);
    let m = if current {
        m.border_with_shape(Dp(EDGE), Ditto::colors().primary, rounded(RADIUS))
    } else {
        m
    };
    row()
        .modifier(
            press(
                ring(m, interaction, RADIUS),
                name,
                enabled,
                interaction,
                click,
            )
            .padding_symmetric(Dp(9.), Dp(0.)),
        )
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .item_spacing(Dp(7.))
        .children(move || {
            let [title, caption] = texts.clone();
            text(title).style(style);
            if !caption.is_empty() {
                text(caption).style(Ditto::types().caption).color(quiet());
            }
        });
}

/// Cards side by side in these shares of the width, or under each other
/// where there is no room.
pub fn beside(width: f64, least: f64, parts: Vec<(f64, Part)>) {
    if width < least {
        for (_, part) in parts {
            part(width);
        }
        return;
    }
    let total = parts.iter().map(|p| p.0).sum::<f64>();
    let room = width - CARD_GAP * (parts.len() as f64 - 1.);
    row().item_spacing(Dp(CARD_GAP)).children(move || {
        let mut left = room;
        for (i, (share, part)) in parts.iter().enumerate() {
            let w = if i + 1 == parts.len() {
                left
            } else {
                (room * share / total).round()
            };
            left -= w;
            let part = part.clone();
            column()
                .modifier(Modifier::new().width(Dp(w)))
                .item_spacing(Dp(CARD_GAP))
                .children(move || part(w));
        }
    });
}
/// What a column of cards draws, given its width.
pub type Part = Rc<dyn Fn(f64)>;

pub fn wrap(content: impl Fn() + 'static) {
    flow_row()
        .modifier(wide())
        .item_spacing(Dp(GAP_S))
        .line_spacing(Dp(GAP_S))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}
pub fn line_of(spacing: f64, content: impl Fn() + 'static) {
    row()
        .item_spacing(Dp(spacing))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}

#[test]
fn screens_name_their_colours_and_sizes() {
    fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, found);
                continue;
            }
            let name = path.file_name().unwrap().to_str().unwrap();
            if ["controls.rs", "performance.rs", "position.rs"].contains(&name)
                || name.ends_with("tests.rs")
            {
                continue;
            }
            let source = std::fs::read_to_string(&path).unwrap();
            let screen = source.split("#[cfg(test)]").next().unwrap();
            for (i, text) in screen.lines().enumerate() {
                let size = text.split("Dp(").skip(1).any(|rest| {
                    let value = rest.split(')').next().unwrap();
                    value.parse::<f64>().is_ok_and(|n| n != 0.)
                });
                let colour = ["color(0x", "u32 = 0x"].iter().any(|start| {
                    text.split(start)
                        .skip(1)
                        .any(|rest| rest.bytes().take_while(u8::is_ascii_hexdigit).count() == 6)
                });
                if size || colour {
                    found.push(format!("{name}:{}: {}", i + 1, text.trim()));
                }
            }
        }
    }
    let mut found = Vec::new();
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    scan(std::path::Path::new(root), &mut found);
    assert!(found.is_empty(), "{}", found.join("\n"));
}
