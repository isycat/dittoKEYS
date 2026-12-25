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
use compost_foundation::modifier::{ClickableArgs, InteractionState};
use std::{cell::RefCell, rc::Rc, sync::Arc};

mod code;
pub use code::code_editor;

// Grounds, from the window up.
pub const BG: u32 = 0x111118;
pub const WELL: u32 = 0x121219;
pub const PANEL: u32 = 0x1a1a24;
pub const PIECE: u32 = 0x252433;
// Text and accents.
pub const INK: u32 = 0xecebf5;
pub const MUTED: u32 = 0xa9a7c1;
pub const ACCENT: u32 = 0xbcb1f1;
pub const ACCENT_BG: u32 = 0x37364b;
pub const DARK: u32 = 0x1f1650;
pub const TEAL: u32 = 0x9fd0e0;
pub const TEAL_BG: u32 = 0x1e4652;
pub const ON_TEAL_BG: u32 = 0xc7ecf9;
pub const WARN: u32 = 0xf2c14e;
pub const WHITE: u32 = 0xffffff;
pub const BLACK: u32 = 0x000000;
const STATE: u32 = 0x968cd7;
const HOVER: f32 = 0.11;
const PRESSED: f32 = 0.18;
/// The opacity of anything switched off.
pub const OFF: f32 = 0.38;

/// The drawn keyboard. Its own light colours come from the LEDs.
pub mod board {
    pub const GROUND: u32 = 0x14131b;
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
    /// The unlit colour with its stripes, for a brush that puts a key out.
    pub const STRIPE: [u32; 2] = [0x14131b, 0x3a3847];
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
    /// The key drawn large beside its description.
    pub const CAP: f64 = 64.;
    pub const CAP_RADIUS: f64 = 11.;
    pub const CAP_LEGEND: f64 = 17.;
}

/// Source code, in the colours of the ditto code editor.
mod syntax {
    pub const GROUND: u32 = 0x131212;
    pub const PLAIN: u32 = 0xcccccc;
    pub const KEYWORD: u32 = 0x9a74b1;
    pub const DECLARATION: u32 = 0xdddddd;
    pub const FUNCTION: u32 = 0xc0a5dc;
    pub const FIELD_NAME: u32 = 0xdfd1fa;
    pub const LOCAL: u32 = 0xc8b9ea;
    pub const PARAMETER: u32 = 0xe5e5e5;
    pub const ANNOTATION: u32 = 0xa9a0e2;
    pub const STRING: u32 = 0x9b8dc6;
    pub const NUMBER: u32 = 0xaf9bd2;
    pub const COMMENT: u32 = 0x8a87be;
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
    /// The least window that has a rail rather than a bar at its foot.
    pub const RAIL_FROM: f64 = 600.;
    pub const HEADER: f64 = 42.;
    /// What stands between the keyboard's name and its state, over the row's
    /// own gap.
    pub const AFTER_NAME: f64 = 24.;
    pub const NOTICE: f64 = 660.;
}

// Sizes, in dp. Screens name these rather than writing their own.
pub const HAIR: f64 = 1.;
/// The line under a value, and round what has the focus.
pub const EDGE: f64 = 2.;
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
pub const ICON: f64 = 16.;
pub const ICON_L: f64 = 18.;
pub const TILE_RADIUS: f64 = 9.;
/// A key in the picker, and a lighting effect.
pub const TILE: [f64; 2] = [92., 50.];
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
/// Split a width into equal columns with the card gap between them.
pub fn columns(width: f64, count: usize) -> f64 {
    ((width - CARD_GAP * (count as f64 - 1.)) / count as f64).floor()
}

pub const SANS: &str = "Roboto Flex";
pub const MONO: &str = "Source Code Pro";
/// Register the bundled faces once per session, before text is measured.
pub fn load_fonts() {
    let mut fonts = compost_components::md3::text::write_font_system();
    let db = fonts.db_mut();
    for face in [
        &include_bytes!("../fonts/RobotoFlex.ttf")[..],
        // Arrows, Shift, Enter and other key legends absent from Roboto Flex.
        &include_bytes!("../fonts/Inter-Symbols.ttf")[..],
        &include_bytes!("../fonts/SourceCodePro.ttf")[..],
    ] {
        db.load_font_data(face.to_vec());
    }
    db.set_sans_serif_family(SANS);
}

#[derive(Clone, Copy, PartialEq)]
pub struct Type(f64, f64, u16);
pub const CAPTION: Type = Type(11., 14., 400);
pub const CARD_TITLE: Type = Type(14., 20., 600);
/// Text sized by the drawing it belongs to, such as a key legend.
pub fn drawn(sz: f64, weight: u16) -> Type {
    Type(sz, (sz * 1.25).round(), weight)
}
impl Type {
    pub fn size(self) -> f64 {
        self.0
    }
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
/// Words that explain what is over them.
pub fn note(words: impl Into<String>) {
    text(words.into())
        .style(Ditto::types().small)
        .color(quiet())
        .lines(LINES);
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
    detail: impl Into<String>,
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
    let name = name.into();
    let gesture = remember(|| Rc::new(RefCell::new(Arc::new(())))).get();
    let set = Rc::new(set);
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
        .step(step.into())
        .decimals(0)
        .on_live(move |v: f64| shows(v.round() as u32, live.borrow().clone()));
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
/// The field for a key, which the picker on the Keymap page fills.
pub fn key_field(
    value: String,
    name: impl Into<String>,
    empty: bool,
    pick: impl Fn() + 'static,
    clear: impl Fn() + 'static,
) {
    let things = if empty {
        Vec::new()
    } else {
        vec![Reference::new(value)]
    };
    reference_field(
        things,
        false,
        move |_| pick(),
        move |_| clear(),
        name,
        "Choose a key",
    )
    .modifier(weight(1.));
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
/// A colour to paint with. The one in use turns round inside a ring; no
/// colour is the striped one, which leaves a key dark.
pub fn brush(shade: Option<u32>, name: String, chosen: bool, click: impl Fn() + 'static) {
    const SIDE: f64 = 26.;
    const GROUND: f64 = 2.;
    const PITCH: f64 = 31.;
    let interaction = remember(InteractionState::new);
    boxed()
        .modifier(press(size(PITCH, BUTTON), name, true, interaction, click))
        .alignment(Alignment::Center)
        .children(move || {
            let radius = if chosen { SIDE / 2. } else { board::RADIUS };
            if chosen {
                let outer = SIDE + 4. * GROUND;
                spacer().modifier(
                    size(outer, outer)
                        .background_with_shape(color(ACCENT), rounded(outer / 2.))
                        .padding_all(Dp(GROUND))
                        .background_with_shape(color(BG), rounded(outer / 2. - GROUND)),
                );
            }
            let m = size(SIDE, SIDE);
            let m = if let Some(shade) = shade {
                m.background_with_shape(color(shade), rounded(radius))
            } else {
                stripes(
                    m.background_with_shape(color(board::STRIPE[0]), rounded(radius)),
                    radius,
                )
            };
            spacer().modifier(m.border_with_shape(Dp(HAIR), faint(WHITE, 0.14), rounded(radius)));
        });
}
/// Slanted lines over a small ground, inside its rounded corners.
fn stripes(m: Modifier, radius: f64) -> Modifier {
    use compost_components::canvas::{DrawScope, draw_behind};
    draw_behind(m.clip_shape(rounded(radius)), move |scope: DrawScope| {
        let step = Dp(1.).to_pixels_f32();
        let rows = (scope.height / step).ceil() as i32;
        // Four on, four off along the diagonal, a row at a time.
        let period = 8. * std::f32::consts::SQRT_2 * step;
        for row in 0..rows {
            let y = row as f32 * step;
            let mut x = (y % period) - period;
            while x < scope.width {
                let from = x.max(0.);
                let to = (x + period / 2.).min(scope.width);
                if to > from {
                    scope.draw_rect([from, y], [to - from, step], color(board::STRIPE[1]));
                }
                x += period;
            }
        }
    })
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
/// The ground of a control, with hover and press laid over it.
pub fn state_ground(ground: Option<u32>, interaction: State<InteractionState>) -> Color {
    let (pressed, hovered) = interaction.with(|s| (s.is_pressed(), s.is_hovered()));
    let layer = if pressed {
        PRESSED
    } else if hovered {
        HOVER
    } else {
        0.
    };
    ground.map_or(faint(STATE, layer), |rgb| {
        color(rgb).lerp(&color(STATE), layer)
    })
}
fn ring(m: Modifier, interaction: State<InteractionState>, radius: f64) -> Modifier {
    if interaction.with(|s| s.is_focused() && !s.is_hovered() && !s.is_pressed()) {
        m.border_with_shape(Dp(EDGE), color(ACCENT), rounded(radius))
    } else {
        m
    }
}

/// An action to choose from a palette, such as a key: what it is, over its name.
pub fn tile(
    m: Modifier,
    ground: u32,
    texts: [String; 2],
    name: String,
    current: bool,
    enabled: bool,
    click: impl Fn() + 'static,
) {
    const TITLE: Type = Type(14., 17., 600);
    let interaction = remember(InteractionState::new);
    let shape = rounded(TILE_RADIUS);
    let m = m
        .height(Dp(TILE[1]))
        .alpha(if enabled { 1. } else { OFF })
        .background_with_shape(state_ground(Some(ground), interaction), shape);
    let m = if current {
        m.border_with_shape(Dp(EDGE), color(ACCENT), shape)
    } else {
        m
    };
    column()
        .modifier(
            press(
                ring(m, interaction, TILE_RADIUS),
                name,
                enabled,
                interaction,
                click,
            )
            .padding_symmetric(Dp(CARD_GAP), Dp(7.)),
        )
        .item_spacing(Dp(5.))
        .children(move || {
            let [title, caption] = texts.clone();
            text(title).style(TITLE.style());
            text(caption).style(Ditto::types().caption).color(quiet());
        });
}

type PadEvent = Option<compost_ui::CallbackWith<compost_foundation::modifier::PointerEventContext>>;
pub struct PadEvents {
    pub on_press: PadEvent,
    pub on_release: PadEvent,
}
/// A main button that answers how it is pressed rather than that it was.
pub fn press_pad(name: &'static str, words: &'static str, events: PadEvents) {
    use compost_foundation::modifier::ClickableArgs;
    let interaction = remember(InteractionState::new);
    let radius = BUTTON / 2.;
    let m = motion::squaring(
        Modifier::new().height(Dp(BUTTON)),
        interaction,
        ACCENT,
        [radius, RADIUS],
    );
    row()
        .modifier(
            ring(m, interaction, radius)
                .clickable(ClickableArgs {
                    label: Some(name.into()),
                    interaction_state: Some(interaction),
                    on_press: events.on_press,
                    on_release: events.on_release,
                    ..Default::default()
                })
                .padding_symmetric(Dp(CARD_ICON_GAP), Dp(0.)),
        )
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || text(words).style(Ditto::types().label).color(color(DARK)));
}
/// A time line in cells, with the limit named where it stands.
pub fn ruler(cells: Vec<u32>, at: f32, limit: String, end: String) {
    row()
        .modifier(wide())
        .item_spacing(Dp(2.))
        .children(move || {
            for &shade in &cells {
                spacer().modifier(
                    weight(1.)
                        .height(Dp(ICON))
                        .background_with_shape(color(shade), rounded(GAP_XS)),
                );
            }
        });
    row().modifier(wide()).children(move || {
        text("0").style(Ditto::types().caption).color(quiet());
        spacer().modifier(weight(at));
        text(limit.clone())
            .style(Ditto::types().heading)
            .color(Ditto::colors().primary);
        spacer().modifier(weight(1. - at));
        text(end.clone())
            .style(Ditto::types().caption)
            .color(quiet());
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
