//! The ditto design in one place. Colours, sizes, text styles and shared
//! controls live here, so that no screen carries its own copy.
//! Numbers follow `standard/tokens/tokens.json` and `standard/01-components.md`
//! in dittoUX-standards.
use super::*;
use compost_components::{
    md3::{
        menus::{MenuController, MenuPlacement, menu_anchor},
        modifier::ShadowArgs,
        theme::TextStyle,
    },
    modifier::ModifierExt as _,
    shape_def::{RoundedCorner, Shape},
};
use compost_foundation::modifier::{ClickableArgs, InteractionState};
use compost_ui::{FocusRequester, modifier::ModifierCapabilityExt as _};
use std::sync::Arc;

mod code;
mod colour;
mod letters;
mod number;
pub use code::code_editor;
pub use colour::{channel, colour_value};
use letters::{Letters, Row, Typing};
pub use number::{number, work_out};

// Grounds, from the window up.
pub const BG: u32 = 0x111118;
pub const WELL: u32 = 0x121219;
pub const PANEL: u32 = 0x1a1a24;
pub const RAISED: u32 = 0x1d1c28;
pub const PIECE: u32 = 0x252433;
pub const HIGH: u32 = 0x242330;
pub const CHIP: u32 = 0x2b2a3a;
pub const POPUP: u32 = 0x15151d;
pub const LINE: u32 = 0x363545;
pub const OUTLINE: u32 = 0x7e7c96;
// Text and accents.
pub const INK: u32 = 0xecebf5;
pub const MUTED: u32 = 0xa9a7c1;
pub const ACCENT: u32 = 0xbcb1f1;
pub const ACCENT_TEXT: u32 = 0xd3caf5;
pub const ACCENT_BG: u32 = 0x37364b;
pub const ON_ACCENT_BG: u32 = 0xe4ddff;
pub const DARK: u32 = 0x1f1650;
pub const TEAL: u32 = 0x9fd0e0;
pub const TEAL_BG: u32 = 0x1e4652;
pub const ON_TEAL_BG: u32 = 0xc7ecf9;
pub const WARN: u32 = 0xf2c14e;
#[cfg(any(windows, target_family = "wasm"))]
pub const GOOD: u32 = 0x9fd9a8;
pub const ERROR: u32 = 0xf2b8b5;
pub const ERROR_BG: u32 = 0x5c1a24;
pub const ON_ERROR_BG: u32 = 0xffd9de;
pub const WHITE: u32 = 0xffffff;
pub const BLACK: u32 = 0x000000;
const STATE: u32 = 0x968cd7;
const HOVER: f32 = 0.11;
const PRESSED: f32 = 0.18;
/// The opacity of anything switched off.
pub const OFF: f32 = 0.38;
/// The ground of anything that floats lets a little through.
const GLASS: f32 = 0.9;

/// The title bar's close button follows Windows, not the palette.
#[cfg(not(target_family = "wasm"))]
pub const CLOSE_HOT: u32 = 0xc42b1c;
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
    pub const NARROWEST: f64 = 600.;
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
    /// A place on the narrow row.
    pub const PLACE_WIDTH: f64 = 84.;
    pub const PLACE: f64 = 56.;
    pub const PLACE_GAP: f64 = 3.;
    pub const MARK: [f64; 2] = [52., 28.];
    pub const ICON: f64 = 20.;
    pub const TOOL: f64 = 36.;
    pub const TOOL_RADIUS: f64 = 9.;
    pub const HEADER: f64 = 42.;
    pub const UNDER_HEADER: f64 = 10.;
    /// The keyboard's name, so the lock lights never move.
    pub const NAME: f64 = 214.;
    pub const NOTICE: [f64; 2] = [660., 48.];
    #[cfg(not(target_family = "wasm"))]
    /// A title bar button and its picture.
    pub const MENU: (f64, f64, f64) = (32., 32., 16.);
    #[cfg(not(target_family = "wasm"))]
    pub const HISTORY: (f64, f64, f64) = (24., 24., 16.);
    #[cfg(not(target_family = "wasm"))]
    pub const OLDER: (f64, f64, f64) = (14., 24., 10.);
    #[cfg(not(target_family = "wasm"))]
    pub const WINDOW: (f64, f64, f64) = (34., super::BAR, 20.);
}

// Sizes, in dp. Screens name these rather than writing their own.
pub const HAIR: f64 = 1.;
/// The line under a value, and round what has the focus.
pub const EDGE: f64 = 2.;
/// Inside a value that stands on its own bar.
pub const VALUE_PAD: f64 = 5.;
pub const GAP_XS: f64 = 4.;
pub const GAP_S: f64 = 6.;
pub const GAP: f64 = 8.;
pub const GAP_L: f64 = 12.;
pub const GAP_XL: f64 = 16.;
pub const CARD_GAP: f64 = 10.;
pub const CARD_PAD: f64 = 16.;
pub const CARD_RADIUS: f64 = 16.;
/// Between a picture and the words about it.
pub const CARD_ICON_GAP: f64 = 14.;
#[cfg(not(target_family = "wasm"))]
pub const BAR: f64 = 40.;
pub const BUTTON: f64 = 32.;
pub const FIELD: f64 = 28.;
pub const CHOICE: f64 = 30.;
pub const RADIUS: f64 = 8.;
pub const ICON: f64 = 16.;
pub const ICON_L: f64 = 18.;
pub const ICON_S: f64 = 14.;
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
pub const HELD: f64 = 104.;
/// A firmware file and its button.
pub const TRAY: f64 = 260.;
/// The label column in front of a field.
pub const LABEL: f64 = 104.;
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
pub fn fill(rgb: u32) -> SurfaceStyle {
    SurfaceStyle::Filled { color: color(rgb) }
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
/// A shape with its own top and bottom corners, as in a joined list.
fn ends(top: f64, bottom: f64) -> Shape {
    Shape::RoundedRectangle {
        top_left: corner(top),
        top_right: corner(top),
        bottom_left: corner(bottom),
        bottom_right: corner(bottom),
    }
}
fn top_corners(radius: f64) -> Shape {
    Shape::RoundedRectangle {
        top_left: corner(radius),
        top_right: corner(radius),
        bottom_left: corner(0.),
        bottom_right: corner(0.),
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
pub const BODY: Type = Type(13., 18., 400);
pub const LABEL_TEXT: Type = Type(13., 18., 500);
pub const STRONG: Type = Type(13., 18., 600);
/// A unit, at nine tenths of the number before it.
const UNIT: Type = Type(13. * 0.9, 18., 400);
pub const NOTE: Type = Type(12., 17., 400);
pub const SMALL: Type = Type(12., 16., 500);
pub const SMALL_STRONG: Type = Type(12., 16., 600);
pub const CAPTION: Type = Type(11., 14., 400);
const BADGE: Type = Type(11., 14., 600);
pub const CARD_TITLE: Type = Type(14., 20., 600);
pub const VALUE: Type = Type(16., 22., 600);
#[cfg(any(windows, target_family = "wasm"))]
pub const PAGE_TITLE: Type = Type(28., 34., 500);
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
        }
    }
}
/// One line of text.
pub fn line(s: impl Into<String>, kind: Type, ink: u32) {
    line_at(Modifier::new(), s, kind, ink)
}
pub fn line_at(m: Modifier, s: impl Into<String>, kind: Type, ink: u32) {
    text(s.into())
        .modifier(m)
        .style(kind.style())
        .color(color(ink))
        .single_line(true);
}
/// A key legend. Lit keys carry a shadow, so that it reads on any colour.
pub fn legend_at(m: Modifier, s: &str, kind: Type, ink: u32, shadow: bool) {
    let label = text(s)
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
/// Text that wraps.
pub fn para(s: impl Into<String>, kind: Type, ink: u32) {
    para_at(Modifier::new(), s, kind, ink)
}
pub fn para_at(m: Modifier, s: impl Into<String>, kind: Type, ink: u32) {
    text(s.into())
        .modifier(m)
        .style(kind.style())
        .color(color(ink));
}
pub fn note(s: impl Into<String>, ink: u32) {
    para(s, NOTE, ink)
}
/// A result or an error under the control that caused it.
pub fn outcome(result: Result<String, String>) {
    match result {
        Ok(s) => note(s, TEAL),
        Err(s) => note(s, WARN),
    }
}
pub fn symbol(asset: Asset, ink: u32, sz: f64) {
    icon().painter(asset).size(Dp(sz)).tint(color(ink));
}
/// Material's eraser, which the icon set that Compost ships leaves out.
pub const ERASER: Asset = Asset::embedded(
    "dittokeys/eraser.svg",
    include_bytes!("../icons/eraser.svg"),
);
/// The coloured square beside a legend entry.
pub fn swatch(shade: u32, side: f64, radius: f64) {
    spacer().modifier(size(side, side).background_with_shape(color(shade), rounded(radius)));
}
pub fn dot(shade: u32) {
    swatch(shade, GAP, GAP / 2.)
}
pub fn divider() {
    spacer().modifier(
        wide()
            .height(Dp(HAIR))
            .background_with_shape(color(LINE), rounded(0.)),
    );
}
/// A colour to paint with. The one in use turns round inside a ring; no
/// colour is the striped one, which leaves a key dark.
pub fn brush(
    shade: Option<u32>,
    name: String,
    chosen: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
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
/// A lighting effect: what it looks like, over its name.
pub fn effect_tile(
    width: f64,
    name: &'static str,
    chosen: bool,
    click: impl Fn() + Send + Sync + 'static,
    preview: impl Fn(f64) + Send + Sync + 'static,
) {
    const EDGE: f64 = 5.;
    let preview = Arc::new(preview);
    let interaction = remember(InteractionState::new);
    let ground = if chosen { ACCENT_BG } else { PIECE };
    let m = size(width, EFFECT_TILE[1])
        .background_with_shape(state_ground(Some(ground), interaction), rounded(RADIUS));
    let m = if chosen {
        m.border_with_shape(Dp(HAIR), color(ACCENT), rounded(RADIUS))
    } else {
        m
    };
    column()
        .modifier(
            press(ring(m, interaction, RADIUS), name, true, interaction, click)
                .padding_all(Dp(EDGE)),
        )
        .item_spacing(Dp(1.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            preview(width - 2. * EDGE);
            line(name, LABEL_TEXT, if chosen { ON_ACCENT_BG } else { INK });
        });
}
/// The upright line between groups in a tool row.
pub fn rule() {
    spacer().modifier(size(HAIR, 20.).background_with_shape(color(LINE), rounded(0.)));
}

/// Presses without Material's 48 dp minimum target, which would push the
/// design's 28 and 32 dp controls apart.
pub fn press(
    m: Modifier,
    label: impl Into<String>,
    enabled: bool,
    interaction: State<InteractionState>,
    click: impl Fn() + Send + Sync + 'static,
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

pub fn icon_button(
    asset: Asset,
    label: &'static str,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    icon_toggle(asset, label, false, enabled, click)
}
pub fn icon_toggle(
    asset: Asset,
    label: &'static str,
    on: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let interaction = remember(InteractionState::new);
    let m = size(FIELD, FIELD)
        .background_with_shape(
            state_ground(on.then_some(ACCENT_BG), interaction),
            rounded(RADIUS),
        )
        .alpha(if enabled { 1. } else { OFF });
    boxed()
        .modifier(press(
            ring(m, interaction, RADIUS),
            label,
            enabled,
            interaction,
            click,
        ))
        .alignment(Alignment::Center)
        .children(move || symbol(asset, if on { ACCENT_TEXT } else { MUTED }, ICON_L));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// The one main action of its place, a pill.
    Main,
    Plain,
    /// A plain button on the bare window rather than on a card.
    Ground,
    /// No ground of its own.
    Text,
}
pub fn button(
    s: impl Into<String>,
    primary: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let s = s.into();
    let kind = if primary { Look::Main } else { Look::Plain };
    act(kind, None, s.clone(), s, enabled, click)
}
pub fn icon_text(
    kind: Look,
    asset: Asset,
    s: impl Into<String>,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let s = s.into();
    act(kind, Some(asset), s.clone(), s, enabled, click)
}
/// A button whose spoken name says more than its label.
pub fn act(
    kind: Look,
    asset: Option<Asset>,
    s: impl Into<String>,
    name: impl Into<String>,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let (s, name) = (s.into(), name.into());
    let interaction = remember(InteractionState::new);
    // What can't be pressed yet isn't the main thing on the page.
    let kind = if enabled || kind != Look::Main {
        kind
    } else {
        Look::Plain
    };
    let main = kind == Look::Main;
    let ground = match kind {
        Look::Main => Some(ACCENT),
        Look::Plain => Some(PIECE),
        Look::Ground => Some(RAISED),
        Look::Text => None,
    };
    let ink = match kind {
        Look::Main => DARK,
        Look::Text => ACCENT_TEXT,
        _ => INK,
    };
    let radius = if main { BUTTON / 2. } else { RADIUS };
    let m = Modifier::new()
        .height(Dp(BUTTON))
        .alpha(if enabled { 1. } else { OFF });
    let m = if main {
        motion::squaring(m, interaction, ACCENT, [radius, RADIUS])
    } else {
        m.background_with_shape(state_ground(ground, interaction), rounded(radius))
    };
    let side = if kind == Look::Text { CARD_GAP } else { 14. };
    row()
        .modifier(
            press(
                ring(m, interaction, radius),
                name,
                enabled,
                interaction,
                click,
            )
            .padding_symmetric(Dp(side), Dp(0.)),
        )
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            if let Some(asset) = asset {
                symbol(asset, ink, ICON);
            }
            line(s.clone(), if main { STRONG } else { LABEL_TEXT }, ink);
        });
}

pub fn badge(label: impl Into<String>, bg: u32, ink: u32) {
    tag(None, label, bg, ink)
}
fn tag(asset: Option<Asset>, label: impl Into<String>, bg: u32, ink: u32) {
    let label = label.into();
    row()
        .modifier(
            Modifier::new()
                .height(Dp(20.))
                .background_with_shape(color(bg), rounded(RADIUS))
                .padding_symmetric(Dp(GAP), Dp(0.)),
        )
        .item_spacing(Dp(GAP_XS))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            if let Some(asset) = asset {
                symbol(asset, ink, GAP_L);
            }
            line(label.clone(), BADGE, ink);
        });
}
pub fn source_badge(source: Option<&str>) {
    match source {
        Some(id) => tag(
            Some(outlined::MEMORY_SVG),
            format!("Board · {id}"),
            TEAL_BG,
            ON_TEAL_BG,
        ),
        None => tag(
            Some(outlined::PERSON_SVG),
            "Yours · isycat",
            ACCENT_BG,
            ON_ACCENT_BG,
        ),
    }
}

/// An outlined toggle or tag. A check stands before the word when it is on.
pub fn chip(s: impl Into<String>, selected: bool, click: impl Fn() + Send + Sync + 'static) {
    let s = s.into();
    chip_named(s.clone(), s, selected, click)
}
pub fn chip_named(
    s: impl Into<String>,
    name: impl Into<String>,
    selected: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    chip_of(None, s.into(), String::new(), name.into(), selected, click)
}
/// A chip that stands for a step: its number, its kind and what it does.
pub fn step(
    number: usize,
    asset: Asset,
    s: String,
    selected: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let name = format!("{number}   {s}");
    chip_of(
        Some((number, asset)),
        s,
        String::new(),
        name,
        selected,
        click,
    )
}
fn chip_of(
    step: Option<(usize, Asset)>,
    s: String,
    detail: String,
    name: String,
    selected: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let interaction = remember(InteractionState::new);
    let height = if step.is_some() { BUTTON } else { CHOICE };
    let m = Modifier::new().height(Dp(height)).background_with_shape(
        state_ground(selected.then_some(ACCENT_BG), interaction),
        rounded(RADIUS),
    );
    let m = if selected {
        m
    } else {
        m.border_with_shape(Dp(HAIR), color(LINE), rounded(RADIUS))
    };
    row()
        .modifier(
            press(ring(m, interaction, RADIUS), name, true, interaction, click)
                .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
        )
        .item_spacing(Dp(GAP_S))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let ink = if selected { ON_ACCENT_BG } else { INK };
            if let Some((number, asset)) = step {
                line(number.to_string(), CAPTION, MUTED);
                symbol(asset, ink, ICON_S);
            } else if selected {
                symbol(outlined::CHECK_SVG, ON_ACCENT_BG, ICON_S);
            }
            line(s.clone(), LABEL_TEXT, ink);
            if !detail.is_empty() {
                line(detail.clone(), NOTE, MUTED);
            }
        });
}

/// A chip with a quieter example after its word.
pub fn chip_with(
    s: impl Into<String>,
    detail: impl Into<String>,
    name: impl Into<String>,
    selected: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    chip_of(None, s.into(), detail.into(), name.into(), selected, click)
}
/// One row of a list whose rows open something to edit.
#[derive(Clone)]
pub struct Entry {
    pub id: usize,
    /// The few characters that tell the rows apart at a glance.
    pub lead: String,
    pub name: String,
    pub tags: Vec<(String, u32)>,
    pub caption: String,
    pub chosen: bool,
}
pub fn list(entries: Vec<Entry>, verb: &'static str, open: impl Fn(usize) + Send + Sync + 'static) {
    const LEAD: Type = Type(20., 24., 600);
    const LEAST: f64 = 44.;
    const LEAD_WIDTH: f64 = 48.;
    let open = Arc::new(open);
    let count = entries.len();
    column()
        .modifier(wide())
        .item_spacing(Dp(2.))
        .children(move || {
            for (i, entry) in entries.iter().cloned().enumerate() {
                let interaction = remember(InteractionState::new);
                let open = open.clone();
                let id = entry.id;
                let ground = if entry.chosen { ACCENT_BG } else { PIECE };
                // The first and last row round off the whole list.
                let [top, bottom] = [i == 0, i + 1 == count]
                    .map(|end| if end || entry.chosen { GAP_L } else { GAP_XS });
                let m = wide()
                    .default_min_size(Dp(0.), Dp(LEAST))
                    .background_with_shape(
                        state_ground(Some(ground), interaction),
                        ends(top, bottom),
                    );
                row()
                    .modifier(
                        press(
                            m,
                            format!("{verb} {}", entry.name),
                            true,
                            interaction,
                            move || open(id),
                        )
                        .padding_symmetric(Dp(GAP_L), Dp(GAP_XS)),
                    )
                    .item_spacing(Dp(GAP))
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        let (tags, caption) = (entry.tags.clone(), entry.caption.clone());
                        boxed()
                            .modifier(Modifier::new().size_in(
                                Some(Dp(LEAD_WIDTH)),
                                None,
                                None,
                                None,
                            ))
                            .children({
                                let lead = entry.lead.clone();
                                move || line(lead.clone(), LEAD, INK)
                            });
                        column()
                            .modifier(weight(1.))
                            .item_spacing(Dp(2.))
                            .children(move || {
                                let tags = tags.clone();
                                wrap(move || {
                                    for (label, ink) in &tags {
                                        badge(label, CHIP, *ink);
                                    }
                                });
                                para(caption.clone(), CAPTION, MUTED);
                            });
                        symbol(outlined::EDIT_SVG, MUTED, ICON);
                    });
            }
        });
}
/// An action to choose from a palette, such as a key: what it is, over its name.
pub fn tile(
    m: Modifier,
    ground: u32,
    texts: [String; 2],
    name: String,
    current: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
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
            line(title, TITLE, INK);
            line(caption, CAPTION, MUTED);
        });
}

/// One option of a joined choice: what it says, whether it is chosen, and
/// whether it can be.
pub type Choice = (String, bool, bool);
/// Material's connected group, for a choice on a page.
pub fn group(options: Vec<Choice>, pick: impl Fn(usize) + Send + Sync + 'static) {
    let pick = Arc::new(pick);
    let count = options.len();
    row().item_spacing(Dp(2.)).children(move || {
        for (i, (label, chosen, enabled)) in options.iter().enumerate() {
            let interaction = remember(InteractionState::new);
            let (label, chosen, pick) = (label.clone(), *chosen, pick.clone());
            let m = motion::segmented(
                Modifier::new()
                    .height(Dp(FIELD))
                    .alpha(if *enabled { 1. } else { OFF }),
                chosen,
                interaction,
                ACCENT_BG,
                HIGH,
                i == 0,
                i + 1 == count,
            );
            boxed()
                .modifier(
                    press(m, label.clone(), *enabled, interaction, move || pick(i))
                        .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
                )
                .alignment(Alignment::Center)
                .children(move || {
                    line(
                        label.clone(),
                        LABEL_TEXT,
                        if chosen { ON_ACCENT_BG } else { INK },
                    )
                });
        }
    });
}
/// The compact form of the same choice: one outline and no gaps.
pub fn track(options: Vec<Choice>, pick: impl Fn(usize) + Send + Sync + 'static) {
    let pick = Arc::new(pick);
    row()
        .modifier(
            Modifier::new()
                .height(Dp(FIELD))
                .background_with_shape(color(RAISED), rounded(RADIUS))
                .border_with_shape(Dp(HAIR), color(LINE), rounded(RADIUS)),
        )
        .children(move || {
            for (i, (label, chosen, enabled)) in options.iter().enumerate() {
                let interaction = remember(InteractionState::new);
                let (label, chosen, pick) = (label.clone(), *chosen, pick.clone());
                let m = Modifier::new().height(Dp(FIELD)).background_with_shape(
                    state_ground(chosen.then_some(ACCENT_BG), interaction),
                    rounded(RADIUS),
                );
                boxed()
                    .modifier(
                        press(m, label.clone(), *enabled, interaction, move || pick(i))
                            .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
                    )
                    .alignment(Alignment::Center)
                    .children(move || {
                        line(label.clone(), LABEL_TEXT, if chosen { INK } else { MUTED })
                    });
            }
        });
}
/// A place to go: a word that lights up over a line.
pub fn tab(
    label: impl Into<String>,
    detail: Option<String>,
    chosen: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    const HEIGHT: f64 = TABS;
    let label = label.into();
    let interaction = remember(InteractionState::new);
    boxed()
        .modifier(press(
            Modifier::new().height(Dp(HEIGHT)),
            label.clone(),
            true,
            interaction,
            click,
        ))
        .alignment(Alignment::BottomCenter)
        .children(move || {
            let hot = interaction.with(|s| s.is_hovered() || s.is_pressed());
            let ink = if chosen {
                ACCENT_TEXT
            } else if hot {
                INK
            } else {
                MUTED
            };
            let (label, detail) = (label.clone(), detail.clone());
            row()
                .modifier(
                    Modifier::new()
                        .height(Dp(HEIGHT))
                        .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
                )
                .item_spacing(Dp(GAP_S))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    line(label.clone(), LABEL_TEXT, ink);
                    if let Some(detail) = detail.clone() {
                        line(detail, SMALL, MUTED);
                    }
                });
            boxed()
                .modifier(
                    Modifier::new()
                        .match_parent_size()
                        .padding_symmetric(Dp(GAP_L), Dp(0.)),
                )
                .alignment(Alignment::BottomCenter)
                .children(move || {
                    spacer().modifier(motion::underline(
                        wide().height(Dp(3.)),
                        chosen,
                        interaction,
                        top_corners(3.),
                    ));
                });
        });
}

/// A card on the window.
pub fn card(width: f64, content: impl Fn() + Send + Sync + 'static) {
    column()
        .item_spacing(Dp(CARD_GAP))
        .modifier(
            Modifier::new()
                .width(Dp(width))
                .background_with_shape(color(PANEL), rounded(CARD_RADIUS))
                .padding_all(Dp(CARD_PAD)),
        )
        .children(content);
}
/// The room inside a card of this width.
pub fn inside(width: f64) -> f64 {
    width - 2. * CARD_PAD
}
/// A card's title, with the part of the firmware it belongs to.
pub fn group_title(name: impl Into<String>, source: Option<&str>) {
    let source = source.map(str::to_string);
    titled(name, move || source_badge(source.as_deref()))
}
pub fn card_title(name: impl Into<String>) {
    titled(name, || {})
}
pub fn titled(name: impl Into<String>, end: impl Fn() + Send + Sync + 'static) {
    title_row(name.into(), CARD_TITLE, ACCENT, Arc::new(end))
}
fn title_row(name: String, kind: Type, ink: u32, end: Arc<dyn Fn() + Send + Sync>) {
    row()
        .modifier(wide())
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .item_spacing(Dp(GAP))
        .children(move || {
            para_at(weight(1.), name.clone(), kind, ink);
            end();
        });
}
/// A keycap in a sentence. A key that is let go again is struck through.
pub fn keycap(key: &str, output: bool, released: bool) {
    use compost_components::canvas::{DrawScope, draw_behind};
    const HEIGHT: f64 = 24.;
    const CAP: Type = Type(12., 16., 600);
    let (bg, ink) = match (output, released) {
        (true, _) => (ACCENT_BG, ON_ACCENT_BG),
        (_, true) => (PIECE, MUTED),
        _ => (PIECE, INK),
    };
    let key = key.to_owned();
    boxed()
        .modifier(
            Modifier::new()
                .height(Dp(HEIGHT))
                .background_with_shape(color(bg), rounded(GAP_S))
                .padding_symmetric(Dp(GAP), Dp(0.)),
        )
        .alignment(Alignment::Center)
        .children(move || {
            let m = if released {
                draw_behind(Modifier::new(), move |scope: DrawScope| {
                    let thick = Dp(HAIR).to_pixels_f32().max(1.);
                    let y = (scope.height / 2.).round();
                    scope.draw_rect([0., y], [scope.width, thick], color(ink));
                })
            } else {
                Modifier::new()
            };
            line_at(m, key.clone(), CAP, ink);
        });
}
/// What goes in or comes out, in a tray of its own.
pub fn readout(caption: &'static str, output: bool, content: impl Fn() + Send + Sync + 'static) {
    let content = Arc::new(content);
    row()
        .modifier(
            wide()
                .background_with_shape(color(if output { HIGH } else { WELL }), rounded(RADIUS))
                .padding_symmetric(Dp(GAP_L), Dp(CARD_GAP)),
        )
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            line_at(Modifier::new().width(Dp(LABEL - GAP)), caption, BODY, MUTED);
            let content = content.clone();
            boxed().modifier(weight(1.)).children(move || {
                wrap({
                    let content = content.clone();
                    move || content()
                })
            });
        });
}
/// A row of a numbered set, with its number at the left.
pub fn numbered(number: String, content: impl Fn() + Send + Sync + 'static) {
    const NUMBER: f64 = 34.;
    let content = Arc::new(content);
    row()
        .modifier(wide())
        .item_spacing(Dp(CARD_GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            line_at(
                Modifier::new().width(Dp(NUMBER)),
                number.clone(),
                STRONG,
                INK,
            );
            let content = content.clone();
            column()
                .modifier(weight(1.))
                .item_spacing(Dp(GAP_XS))
                .children(move || content());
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
        .children(move || line(words, STRONG, DARK));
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
        line("0", CAPTION, MUTED);
        spacer().modifier(weight(at));
        line(limit.clone(), SMALL_STRONG, ACCENT);
        spacer().modifier(weight(1. - at));
        line(end.clone(), CAPTION, MUTED);
    });
}
/// One of a few things to work on, with a word about it at its end.
pub fn pick_row(
    asset: Asset,
    name: &'static str,
    detail: &'static str,
    chosen: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let interaction = remember(InteractionState::new);
    let m = wide().height(Dp(FIELD + HAIR)).background_with_shape(
        state_ground(chosen.then_some(ACCENT_BG), interaction),
        rounded(RADIUS),
    );
    row()
        .modifier(press(m, name, true, interaction, click).padding_symmetric(Dp(GAP), Dp(0.)))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            symbol(asset, MUTED, ICON);
            line_at(weight(1.), name, BODY, INK);
            line(detail, CAPTION, MUTED);
        });
}
/// Where a row stands in a joined list: whether it is the first and the last.
pub type Place = [bool; 2];
/// A step or an action with its state: an icon, what it is, and its button.
pub fn action_row(
    [first, last]: Place,
    asset: Asset,
    ink: u32,
    name: &'static str,
    detail: String,
    action: impl Fn() + Send + Sync + 'static,
) {
    const LEAST: f64 = 60.;
    const SIGN: f64 = 20.;
    let action = Arc::new(action);
    let [top, bottom] = [first, last].map(|end| if end { GAP_L } else { 0. });
    row()
        .modifier(
            wide()
                .default_min_size(Dp(0.), Dp(LEAST))
                .background_with_shape(color(RAISED), ends(top, bottom))
                .padding_symmetric(Dp(CARD_ICON_GAP), Dp(GAP)),
        )
        .item_spacing(Dp(CARD_ICON_GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            symbol(asset, ink, SIGN);
            let detail = detail.clone();
            column()
                .modifier(weight(1.))
                .item_spacing(Dp(2.))
                .children(move || {
                    para(name, STRONG, INK);
                    if !detail.is_empty() {
                        para(detail.clone(), CAPTION, MUTED);
                    }
                });
            action();
        });
}
/// Rows that belong together, two pixels apart.
#[cfg(any(windows, target_family = "wasm"))]
pub fn joined(rows: impl Fn() + Send + Sync + 'static) {
    column()
        .modifier(wide())
        .item_spacing(Dp(2.))
        .children(rows);
}
/// How far a job is, or only that it runs.
pub fn progress_line(label: &'static str, percent: Option<u8>) {
    const WIDTH: f64 = 180.;
    line_of(CARD_GAP, move || {
        if percent.is_some() || super::editor::motion_enabled() {
            progress(
                label,
                Modifier::new().width(Dp(WIDTH)),
                percent.map(|p| f32::from(p) / 100.),
            );
        }
        match percent {
            Some(value) => line(format!("{value}%"), STRONG, INK),
            None if !super::editor::motion_enabled() => line("Please wait", BODY, MUTED),
            None => {}
        }
    });
}
/// A fact in a tray of its own: what it is, where it comes from, and more.
pub fn fact(width: f64, name: String, detail: String, source: Option<String>) {
    column()
        .modifier(
            Modifier::new()
                .width(Dp(width))
                .background_with_shape(color(PIECE), rounded(TILE_RADIUS))
                .padding_symmetric(Dp(CARD_GAP), Dp(GAP)),
        )
        .item_spacing(Dp(2.))
        .children(move || {
            let (name, source) = (name.clone(), source.clone());
            row()
                .modifier(wide())
                .item_spacing(Dp(GAP))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    para_at(weight(1.), name.clone(), STRONG, INK);
                    source_badge(source.as_deref());
                });
            para(detail.clone(), CAPTION, MUTED);
        });
}
/// Buttons that answer a question, at the end of their row.
#[cfg(any(windows, target_family = "wasm"))]
pub fn answers(content: impl Fn() + Send + Sync + 'static) {
    let content = Arc::new(content);
    row()
        .modifier(wide())
        .item_spacing(Dp(GAP_S))
        .children(move || {
            stretch();
            content();
        });
}
/// The name of a page that another page opens, with the way back.
pub fn page_header(
    name: &'static str,
    back: impl Fn() + Send + Sync + 'static,
    end: impl Fn() + Send + Sync + 'static,
) {
    let back = Arc::new(back);
    let end = Arc::new(end);
    row()
        .modifier(wide().height(Dp(BUTTON)))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let back = back.clone();
            icon_button(outlined::ARROW_BACK_SVG, "Back", true, move || back());
            line(name, VALUE, INK);
            end();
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
pub type Part = Arc<dyn Fn(f64) + Send + Sync>;
/// A name inside a card, over the settings that belong to it.
pub fn subtitle(s: impl Into<String>) {
    line(s, STRONG, INK)
}
/// The same with something at its end.
pub fn titled_by(name: impl Into<String>, end: impl Fn() + Send + Sync + 'static) {
    title_row(name.into(), STRONG, INK, Arc::new(end))
}
/// A name on the bare window, over the cards that follow.
pub fn section_title(s: impl Into<String>) {
    line(s, VALUE, INK)
}

fn field_frame() -> compost_components::md3::text_field::TextFieldBuilder {
    compost_components::md3::text_field::text_field()
        .min_width(Dp(0.))
        .style(BODY.style())
        .show_scrollbar(false)
        .show_indicator(false)
        .background_color(color(WELL))
        .focus_background_color(color(WELL))
        .focus_border_color(color(ACCENT))
        .focus_border_width(Dp(2.))
        .text_color(color(INK))
        .shape(rounded(RADIUS))
}
#[cfg(not(any(windows, target_family = "wasm")))]
pub fn field(label: &'static str, value: String, changed: impl Fn(String) + Send + Sync + 'static) {
    text_input(label, value, false, changed)
}
/// The one frame text is typed in, on one line or several.
pub fn text_input(
    label: &'static str,
    value: String,
    multiline: bool,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    use compost_components::md3::text_field::TextFieldLineLimit;
    field_frame()
        .modifier(if multiline {
            wide()
        } else {
            wide().height(Dp(FIELD))
        })
        .line_limit(if multiline {
            TextFieldLineLimit::MultiLine
        } else {
            TextFieldLineLimit::SingleLine
        })
        .min_height(Dp(FIELD))
        .padding(Dp(5.))
        .horizontal_padding(Dp(GAP))
        .initial_text(value)
        .accessibility_label(label)
        .placeholder_content(move || line(label, BODY, MUTED))
        .on_change(move |s: String| {
            changed(s.clone());
            s
        });
}
/// A field for something written, with its unit. It turns red while it can't
/// be used. Read a number from it with [`work_out`].
pub fn written(
    m: Modifier,
    name: String,
    value: String,
    unit: &'static str,
    wrong: bool,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    let changed = Arc::new(changed);
    boxed().modifier(m.height(Dp(FIELD))).children(move || {
        let changed = changed.clone();
        checked(wide(), name.clone(), value.clone(), wrong, move |s| {
            changed(s)
        });
        unit_behind(value.clone(), unit);
    });
}
/// Draws a unit right behind what a field holds, where the library's own slot
/// would leave it alone at the field's end. A unit that is typed takes its
/// place, and so does text that needs the room.
fn unit_behind(text: String, unit: &'static str) {
    use compost_components::canvas::{DrawScope, TextMeasurer, draw_behind};
    let unit = unit.trim();
    let typed = |c: char| c.is_alphabetic() || matches!(c, '%' | '°');
    if unit.is_empty() || text.trim().is_empty() || text.trim_end().ends_with(typed) {
        return;
    }
    spacer().modifier(draw_behind(
        Modifier::new().match_parent_size(),
        move |scope: DrawScope| {
            let measurer = TextMeasurer::default();
            let value = measurer.measure(&text, Dp(BODY.0), BODY.2);
            let after = measurer.measure(unit, Dp(UNIT.0), UNIT.2);
            let px = |v: f64| Dp(v).to_pixels_f32();
            let x = px(GAP) + value.metrics().size[0] as f32 + px(unit_gap(unit));
            if x + after.metrics().size[0] as f32 <= scope.width - px(GAP) {
                let baseline = (scope.height - value.metrics().size[1] as f32) / 2.
                    + value.metrics().first_baseline;
                scope.draw_text(
                    &after,
                    [x, baseline - after.metrics().first_baseline],
                    color(MUTED),
                );
            }
        },
    ));
}
/// The room between a number and its unit.
fn unit_gap(unit: &str) -> f64 {
    if matches!(unit, "%" | "°" | "×") {
        0.
    } else {
        EDGE
    }
}
/// The same, saying what fits while it is empty.
pub fn hinted(
    name: &'static str,
    value: String,
    hint: &'static str,
    wrong: bool,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    checked(wide(), name.into(), value, wrong, changed)
        .placeholder_content(move || line(hint, BODY, MUTED));
}
fn checked(
    m: Modifier,
    name: String,
    value: String,
    wrong: bool,
    changed: impl Fn(String) + Send + Sync + 'static,
) -> compost_components::md3::text_field::TextFieldBuilder {
    let frame = field_frame()
        .modifier(m.height(Dp(FIELD)))
        .min_height(Dp(FIELD))
        .padding(Dp(5.))
        .horizontal_padding(Dp(GAP))
        .initial_text(value)
        .accessibility_label(name)
        .on_change(move |s: String| {
            changed(s.clone());
            s
        });
    if wrong {
        frame
            .border_width(Dp(2.))
            .border_color(color(ERROR))
            .focus_border_color(color(ERROR))
    } else {
        frame
    }
}
/// A field that narrows what is under it.
pub fn search(
    label: &'static str,
    value: String,
    changed: impl Fn(String) + Send + Sync + 'static,
    clear: impl Fn() + Send + Sync + 'static,
) {
    let (changed, clear) = (Arc::new(changed), Arc::new(clear));
    let filled = !value.is_empty();
    // The library's own icon slots are 48 dp wide, so the icons lie over
    // the field's padding instead.
    boxed()
        .modifier(wide())
        .alignment(Alignment::CenterStart)
        .children(move || {
            let changed = changed.clone();
            field_frame()
                .modifier(wide().height(Dp(FIELD)))
                .min_height(Dp(FIELD))
                .padding(Dp(5.))
                .horizontal_padding(Dp(FIELD + 2.))
                .initial_text(value.clone())
                .accessibility_label(label)
                .placeholder_content(move || line(label, BODY, MUTED))
                .on_change(move |s: String| {
                    changed(s.clone());
                    s
                });
            row()
                .modifier(wide().padding_symmetric(Dp(CARD_GAP), Dp(0.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children({
                    let clear = clear.clone();
                    move || {
                        symbol(outlined::SEARCH_SVG, MUTED, ICON_S);
                        stretch();
                        if filled {
                            let clear = clear.clone();
                            let interaction = remember(InteractionState::new);
                            boxed()
                                .modifier(press(
                                    size(20., 20.),
                                    "Clear search",
                                    true,
                                    interaction,
                                    move || clear(),
                                ))
                                .alignment(Alignment::Center)
                                .children(|| symbol(outlined::CLOSE_SVG, MUTED, ICON_S));
                        }
                    }
                });
        });
}
/// A label in front of its control, or over it where there is no room.
pub fn labelled(label: impl Into<String>, control: impl Fn() + Send + Sync + 'static) {
    let label = label.into();
    let control = Arc::new(control);
    row()
        .modifier(wide())
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            para_at(Modifier::new().width(Dp(LABEL)), label.clone(), BODY, MUTED);
            let control = control.clone();
            boxed().modifier(weight(1.)).children(move || control());
        });
}
/// A labelled field with the button that uses it.
pub fn with_action(
    label: &'static str,
    control: impl Fn() + Send + Sync + 'static,
    action: impl Fn() + Send + Sync + 'static,
) {
    let (control, action) = (Arc::new(control), Arc::new(action));
    labelled(label, move || {
        let (control, action) = (control.clone(), action.clone());
        row()
            .modifier(wide())
            .item_spacing(Dp(GAP_XS))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                let control = control.clone();
                boxed().modifier(weight(1.)).children(move || control());
                action();
            });
    });
}
/// A label over its field, for fields that share a row.
pub fn above(m: Modifier, label: impl Into<String>, control: impl Fn() + Send + Sync + 'static) {
    let label = label.into();
    let control = Arc::new(control);
    column()
        .modifier(m)
        .item_spacing(Dp(GAP_XS))
        .children(move || {
            line(label.clone(), CAPTION, MUTED);
            control();
        });
}
/// The look of a field that opens a list or a picker.
pub fn opener(
    m: Modifier,
    value: String,
    name: String,
    open: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let interaction = remember(InteractionState::new);
    let hot = interaction.with(|s| s.is_hovered());
    let m = m
        .height(Dp(FIELD))
        .background_with_shape(color(WELL), rounded(RADIUS));
    let m = if open {
        m.border_with_shape(Dp(EDGE), color(ACCENT), rounded(RADIUS))
    } else if hot {
        m.border_with_shape(Dp(HAIR), color(OUTLINE), rounded(RADIUS))
    } else {
        m
    };
    row()
        .modifier(press(m, name, true, interaction, click).padding_symmetric(Dp(GAP), Dp(0.)))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            line_at(
                Modifier::new().weight_with_fill(1., true),
                value.clone(),
                BODY,
                INK,
            );
            chevron(open);
        });
}
pub fn chevron(open: bool) {
    symbol(
        if open {
            outlined::KEYBOARD_ARROW_UP_SVG
        } else {
            outlined::KEYBOARD_ARROW_DOWN_SVG
        },
        MUTED,
        ICON_S,
    );
}
/// Whether a menu is open, and what it holds.
#[derive(Clone, Copy)]
pub struct Menu {
    controller: State<MenuController>,
    letters: State<Letters>,
}
impl Menu {
    pub fn new() -> Self {
        Self {
            controller: remember(MenuController::new),
            letters: remember(Letters::default),
        }
    }
    pub fn is_open(self) -> bool {
        self.controller.with(MenuController::is_open)
    }
    pub fn toggle(self) {
        self.controller.with_mut(MenuController::toggle)
    }
}
/// The one look of every menu.
pub fn menu(
    menu: Menu,
    placement: MenuPlacement,
    anchor: impl Fn() + Send + Sync + 'static,
    rows: impl Fn() + Send + Sync + 'static,
) {
    let rows = Arc::new(rows);
    menu_anchor()
        .controller(menu.controller)
        .placement(placement)
        .offset([Dp(0.), Dp(GAP_XS)])
        .container_color(faint(POPUP, GLASS))
        .shape(rounded(CARD_RADIUS))
        // The ten pages, and twelve rows of anything longer, before it scrolls.
        .max_height(compost_ui::Px::from(Dp(12. * BUTTON + 2. * GAP)))
        .anchor_content(anchor)
        .menu_content(move |_| {
            // It opens at the chosen row, or at the first.
            compost_ui::launch_once(async move {
                compost_ui::with_frame_time(|_| ()).await;
                if let Some(row) = menu.letters.with(Letters::start) {
                    row.request_focus();
                }
            });
            let rows = rows.clone();
            row().children(move || {
                gap(GAP_XS, HAIR);
                let rows = rows.clone();
                column()
                    .modifier(Modifier::new().push_keyboard_preview_input(Typing(menu.letters)))
                    .children(move || rows());
                gap(GAP_XS, HAIR);
            });
        });
}
/// The library's own row is never lower than 48 dp, and the design's is 32.
/// Arrows, Tab and Escape still come from the menu around it, and letters from
/// [`Letters`].
pub fn menu_row(
    menu: Menu,
    label: impl Into<String>,
    selected: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    // The library's menu is 280 dp wide.
    const WIDTH: f64 = 272.;
    let label = label.into();
    let interaction = remember(InteractionState::new);
    let focus = remember(FocusRequester::new).get();
    let _row = remember(|| Row(menu.letters, focus));
    let name = label.to_lowercase();
    menu.letters.with_mut(|l| {
        if let Some(row) = l.rows.iter_mut().find(|(row, _)| *row == focus) {
            row.1 = name;
        } else {
            l.rows.push((focus, name));
        }
        if selected {
            l.chosen = Some(focus);
        }
    });
    let at = interaction.with(InteractionState::is_focused);
    let ground = if selected {
        Some(ACCENT_BG)
    } else {
        at.then_some(CHIP)
    };
    let m = size(WIDTH, BUTTON)
        .background_with_shape(state_ground(ground, interaction), rounded(GAP_L));
    let m = m.clickable(ClickableArgs {
        focus_requester: Some(focus),
        role: Some(compost_ui::accesskit::Role::MenuItem),
        label: Some(label.clone()),
        interaction_state: Some(interaction),
        on_click: (move || {
            menu.controller.with_mut(MenuController::close);
            click();
        })
        .into(),
        ..Default::default()
    });
    boxed()
        .modifier(m)
        .alignment(Alignment::CenterStart)
        .children(move || {
            line_at(
                Modifier::new().padding_symmetric(Dp(GAP_L), Dp(0.)),
                label.clone(),
                BODY,
                if selected { ON_ACCENT_BG } else { INK },
            )
        });
}
/// One choice from a list.
pub fn select(
    width: f64,
    name: String,
    value: String,
    options: Vec<Choice>,
    keep_open: bool,
    pick: impl Fn(usize) + Send + Sync + 'static,
) {
    let list = Menu::new();
    let pick = Arc::new(pick);
    menu(
        list,
        MenuPlacement::BelowStart,
        move || {
            opener(
                Modifier::new().width(Dp(width)),
                value.clone(),
                name.clone(),
                list.is_open(),
                move || list.toggle(),
            )
        },
        move || {
            for (i, (label, chosen, enabled)) in options.iter().enumerate() {
                if !enabled {
                    continue;
                }
                let pick = pick.clone();
                menu_row(list, label.clone(), *chosen, move || {
                    pick(i);
                    if keep_open {
                        list.controller.with_mut(MenuController::open);
                    }
                });
            }
        },
    );
}

pub fn toggle(label: impl Into<String>, value: bool, set: impl Fn(bool) + Send + Sync + 'static) {
    toggle_enabled(label, value, true, set);
}
pub fn toggle_enabled(
    label: impl Into<String>,
    value: bool,
    enabled: bool,
    set: impl Fn(bool) + Send + Sync + 'static,
) {
    let label = label.into();
    let name = label.clone();
    toggle_row(name, value, enabled, set, move || {
        para(label.clone(), BODY, INK)
    });
}
/// A switch whose whole row presses it.
pub fn toggle_row(
    name: String,
    value: bool,
    enabled: bool,
    set: impl Fn(bool) + Send + Sync + 'static,
    label: impl Fn() + Send + Sync + 'static,
) {
    use compost_foundation::modifier::ToggleableArgs;
    let label = Arc::new(label);
    let interaction = remember(InteractionState::new);
    row()
        .modifier(
            wide()
                .alpha(if enabled { 1. } else { OFF })
                .toggleable(ToggleableArgs {
                    value,
                    on_value_change: set.into(),
                    enabled,
                    role: Some(compost_ui::accesskit::Role::Switch),
                    label: Some(name),
                    interaction_state: Some(interaction),
                    ..Default::default()
                }),
        )
        .item_spacing(Dp(GAP_L))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let label = label.clone();
            column().modifier(weight(1.)).children(move || label());
            let m = size(44., 24.);
            boxed()
                .modifier(ring(
                    motion::knob(m, value, interaction),
                    interaction,
                    GAP_L,
                ))
                .children(|| {});
        });
}

/// A number with its label. A drag anywhere on the field is one edit.
pub fn range(
    label: impl Into<String>,
    value: u32,
    min: u32,
    max: u32,
    step: u32,
    suffix: &'static str,
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
) {
    let label = label.into();
    let set = Arc::new(set);
    row()
        .modifier(wide())
        .item_spacing(Dp(GAP_L))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            para_at(weight(1.), label.clone(), BODY, MUTED);
            let set = set.clone();
            number(
                Modifier::new().weight(1.),
                label.clone(),
                value,
                [min, max, step],
                suffix,
                move |v, g| set(v, g),
            );
        });
}
pub fn wrap(content: impl Fn() + Send + Sync + 'static) {
    flow_row()
        .modifier(wide())
        .item_spacing(Dp(GAP_S))
        .line_spacing(Dp(GAP_S))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}
pub fn line_of(spacing: f64, content: impl Fn() + Send + Sync + 'static) {
    row()
        .item_spacing(Dp(spacing))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}
/// A name and its value, as in a description of the keyboard.
pub fn property(label: &'static str, value: impl Into<String>) {
    let value = value.into();
    if value.is_empty() {
        return;
    }
    row().modifier(wide()).children(move || {
        line_at(Modifier::new().width(Dp(LABEL)), label, BODY, MUTED);
        para_at(weight(1.), value.clone(), BODY, INK);
    });
}
pub fn progress(label: &'static str, m: Modifier, fraction: Option<f32>) {
    let bar = compost_components::md3::progress::linear_progress_indicator()
        .modifier(
            m.height(Dp(GAP))
                .background_with_shape(color(WELL), rounded(GAP_XS)),
        )
        .color(color(ACCENT))
        .track_color(color(WELL))
        .draw_stop_indicator(false)
        .accessibility_label(label);
    if let Some(fraction) = fraction {
        bar.progress(fraction);
    }
}
pub fn shadow(m: Modifier, elevation: f64, radius: f64) -> Modifier {
    use compost_components::md3::modifier::ModifierExt as _;
    m.shadow(
        &MaterialColorScheme::dark(),
        &ShadowArgs {
            elevation: Dp(elevation),
            shape: rounded(radius),
            ..Default::default()
        },
    )
}
/// A floating surface: a notice or an opened part.
pub fn floating(m: Modifier) -> Modifier {
    shadow(m, GAP_S, GAP_L)
        .background_with_shape(faint(POPUP, GLASS), rounded(GAP_L))
        .border_with_shape(Dp(HAIR), color(LINE), rounded(GAP_L))
}
pub fn scheme() -> MaterialColorScheme {
    let mut scheme = MaterialColorScheme::dark();
    scheme.primary = color(ACCENT);
    scheme.on_primary = color(DARK);
    scheme.primary_container = color(ACCENT_BG);
    scheme.on_primary_container = color(ON_ACCENT_BG);
    scheme.secondary_container = color(ACCENT_BG);
    scheme.on_secondary_container = color(ON_ACCENT_BG);
    scheme.outline = color(OUTLINE);
    scheme.outline_variant = color(LINE);
    scheme.on_surface_variant = color(MUTED);
    scheme.surface = color(BG);
    scheme.surface_container = color(RAISED);
    scheme.surface_container_high = color(HIGH);
    scheme.surface_container_highest = color(CHIP);
    scheme.on_surface = color(INK);
    scheme.tertiary = color(TEAL);
    scheme.error = color(ERROR);
    scheme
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
