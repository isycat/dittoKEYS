use super::*;
use compost_components::md3::{slider::slider, switch::switch, text_field::text_field};
pub const BG: u32 = 0x111118;
pub const PANEL: u32 = 0x1d1c28;
pub const WELL: u32 = 0x15151d;
pub const HIGH: u32 = 0x242330;
pub const CHIP: u32 = 0x2b2a3a;
pub const ACCENT: u32 = 0xbcb1f1;
pub const ACCENT_BG: u32 = 0x322e63;
pub const DARK: u32 = 0x1f1650;
pub const TEAL: u32 = 0x9fd0e0;
pub const INK: u32 = 0xecebf5;
pub const MUTED: u32 = 0xa9a7c1;
pub const WARN: u32 = 0xf2c14e;
pub fn color(rgb: u32) -> Color {
    Color::from_srgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}
pub fn fill(rgb: u32) -> SurfaceStyle {
    SurfaceStyle::Filled { color: color(rgb) }
}
pub fn rounded(radius: f64) -> Shape {
    let c = RoundedCorner::relative(0., Dp(radius), 2.);
    Shape::RoundedRectangle {
        top_left: c,
        top_right: c,
        bottom_left: c,
        bottom_right: c,
    }
}
pub fn size(w: f64, h: f64) -> Modifier {
    Modifier::new().size(Dp(w), Dp(h))
}
pub fn title(s: impl Into<String>, sz: f64, ink: u32) {
    weighted(s, sz, ink, 400);
}
pub fn weighted(s: impl Into<String>, sz: f64, ink: u32, weight: u16) {
    weighted_at(Modifier::new(), s, sz, ink, weight, false)
}
pub fn weighted_at(
    m: Modifier,
    s: impl Into<String>,
    sz: f64,
    ink: u32,
    weight: u16,
    shadow: bool,
) {
    let label = text(s.into())
        .modifier(m)
        .style(compost_components::md3::theme::TextStyle {
            font_size: Dp(sz),
            line_height: Some(Dp((sz * 1.2).round())),
            font_weight: weight,
            font_family: Some("Roboto"),
            letter_spacing: Dp(0.),
        })
        .color(color(ink))
        .single_line(true);
    if shadow {
        label.shadow(compost_components::md3::text::TextShadow {
            color: Color::from_srgba8(0, 0, 0, 190),
            offset: compost_ui::PxPosition::from_f32_xy(1., 1.),
            blur_sigma: 0.,
        });
    }
}
pub fn note(s: impl Into<String>, ink: u32) {
    text(s.into()).size(Dp(14.)).color(color(ink));
}
pub fn symbol(asset: Asset, ink: u32, sz: f64) {
    icon().painter(asset).size(Dp(sz)).tint(color(ink));
}
pub fn icon_button(
    asset: Asset,
    label: &'static str,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    surface()
        .style(fill(BG))
        .shape(rounded(20.))
        .modifier(size(44., 44.))
        .enabled(enabled)
        .accessibility_label(label)
        .content_alignment(Alignment::Center)
        .on_click(click)
        .child(move || symbol(asset, if enabled { MUTED } else { 0x4b4a58 }, 22.));
}
pub fn badge(label: impl Into<String>, bg: u32, ink: u32) {
    let label = label.into();
    surface()
        .shape(rounded(14.))
        .style(fill(bg))
        .content_alignment(Alignment::Center)
        .child(move || {
            let label = label.clone();
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(11.), Dp(5.)))
                .children(move || title(label.clone(), 12., ink));
        });
}
pub fn button(
    s: impl Into<String>,
    selected: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    action(Modifier::new(), s, selected, enabled, click);
}
pub fn action(
    modifier: Modifier,
    s: impl Into<String>,
    selected: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let s = s.into();
    let interaction = remember(compost_foundation::modifier::InteractionState::new);
    surface()
        .shape(rounded(12.))
        .modifier(motion::button(
            modifier.height(Dp(36.)),
            selected && enabled,
            interaction,
            ACCENT,
            CHIP,
            [12., 18.],
        ))
        .interaction_state(interaction)
        .style(SurfaceStyle::default())
        .content_alignment(Alignment::Center)
        .accessibility_label(s.clone())
        .enabled(enabled)
        .on_click(click)
        .child(move || {
            let name = s.clone();
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(13.), Dp(2.)))
                .children(move || {
                    title(
                        name.clone(),
                        13.,
                        if !enabled {
                            MUTED
                        } else if selected {
                            DARK
                        } else {
                            INK
                        },
                    )
                });
        });
}
pub fn chip(s: impl Into<String>, selected: bool, click: impl Fn() + Send + Sync + 'static) {
    button(s, selected, true, click)
}
pub fn card(width: f64, bg: u32, content: impl Fn() + Send + Sync + 'static) {
    let content = std::sync::Arc::new(content);
    surface()
        .modifier(Modifier::new().width(Dp(width)))
        .style(fill(if bg == PANEL { WELL } else { bg }))
        .shape(rounded(28.))
        .child(move || {
            let content = content.clone();
            column()
                .item_spacing(Dp(12.))
                .modifier(Modifier::new().fill_max_width().padding_all(Dp(20.)))
                .children(move || content());
        });
}
pub fn heading(name: impl Into<String>, board: bool) {
    group_title(name, board.then_some("drop-ctrl-v1"));
}
pub fn source_badge(source: Option<&str>) {
    let (label, bg, ink, icon) = match source {
        Some(id) => (
            format!("Board · {id}"),
            0x1e4652,
            0xc7ecf9,
            round::MEMORY_SVG,
        ),
        None => (
            "Yours · isycat".to_owned(),
            ACCENT_BG,
            0xe3ddff,
            round::PERSON_SVG,
        ),
    };
    surface().shape(rounded(8.)).style(fill(bg)).child(move || {
        let label = label.clone();
        row()
            .modifier(Modifier::new().padding_symmetric(Dp(10.), Dp(4.)))
            .item_spacing(Dp(4.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                symbol(icon, ink, 15.);
                weighted(label.clone(), 12., ink, 600);
            });
    });
}
pub fn group_title(name: impl Into<String>, source: Option<&str>) {
    let name = name.into();
    let source = source.map(str::to_string);
    row()
        .modifier(Modifier::new().fill_max_width())
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .item_spacing(Dp(8.))
        .children(move || {
            text(name.clone())
                .modifier(Modifier::new().weight(1.))
                .style(compost_components::md3::theme::TextStyle {
                    font_size: Dp(17.),
                    line_height: Some(Dp(20.)),
                    font_weight: 600,
                    ..Default::default()
                })
                .color(color(INK));
            source_badge(source.as_deref());
        });
}
pub fn field(
    placeholder: &'static str,
    value: String,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    text_input(placeholder, value, false, changed)
}
pub fn text_input(
    placeholder: &'static str,
    value: String,
    multiline: bool,
    changed: impl Fn(String) + Send + Sync + 'static,
) {
    use compost_components::md3::text_field::TextFieldLineLimit;
    text_field()
        .modifier(Modifier::new().fill_max_width())
        .line_limit(if multiline {
            TextFieldLineLimit::MultiLine
        } else {
            TextFieldLineLimit::SingleLine
        })
        .min_width(Dp(0.))
        .min_height(Dp(44.))
        .font_size(Dp(15.))
        .initial_text(value)
        .accessibility_label(placeholder)
        .placeholder(placeholder)
        .show_scrollbar(false)
        .background_color(color(CHIP))
        .text_color(color(INK))
        .shape(rounded(12.))
        .on_change(move |s: String| {
            changed(s.clone());
            s
        });
}
pub fn toggle(label: impl Into<String>, value: bool, set: impl Fn(bool) + Send + Sync + 'static) {
    let label = label.into();
    let set = std::sync::Arc::new(set);
    row()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp(0.), Dp(4.)),
        )
        .item_spacing(Dp(8.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            text(label.clone())
                .modifier(Modifier::new().weight(1.))
                .size(Dp(15.))
                .color(color(INK));
            let set = set.clone();
            switch(value).on_toggle(move |v| set(v));
        });
}
pub fn range(
    label: impl Into<String>,
    value: u32,
    min: u32,
    max: u32,
    step: u32,
    suffix: &'static str,
    set: impl Fn(u32, std::sync::Arc<()>) + Send + Sync + 'static,
) {
    let set = std::sync::Arc::new(set);
    let label = label.into();
    let above = label.chars().count() > 18;
    if above {
        note(label.clone(), INK);
    }
    row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(12.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            if !above {
                title(label.clone(), 14., INK);
            }
            let set = set.clone();
            let gesture = remember(|| std::sync::Arc::new(()));
            slider(value.clamp(min, max) as f32)
                .modifier(Modifier::new().weight(1.))
                .value_range(min as f32..=max as f32)
                .on_change(move |v: f32| {
                    set(
                        if v >= max as f32 {
                            max
                        } else {
                            (min + ((v - min as f32) / step as f32).round() as u32 * step)
                                .clamp(min, max)
                        },
                        gesture.get(),
                    )
                })
                .on_change_finished(move || gesture.set(std::sync::Arc::new(())));
            title(format!("{value}{suffix}"), 13., ACCENT);
        });
}
pub fn wrap(content: impl Fn() + Send + Sync + 'static) {
    flow_row()
        .item_spacing(Dp(6.))
        .line_spacing(Dp(6.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}

use compost_components::shape_def::{RoundedCorner, Shape};
