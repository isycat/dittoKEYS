//! One channel of a colour: its strip, its thumb and its number.
use super::*;
use compost_components::{
    canvas::{DrawScope, draw_behind},
    modifier::Brush,
};

const SWATCH: f64 = 16.;
const STRIP: f64 = 14.;
const THUMB: [f64; 2] = [6., 22.];
const NUMBER_WIDTH: f64 = 56.;

/// The field that shows a colour and opens its channels.
pub fn colour_value(
    m: Modifier,
    name: &'static str,
    colour: Option<([u8; 3], u32)>,
    alpha: u8,
    open: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    let interaction = remember(InteractionState::new);
    let m = m
        .height(Dp(FIELD))
        .background_with_shape(color(WELL), rounded(RADIUS));
    let m = if interaction.with(|s| s.is_hovered()) {
        m.border_with_shape(Dp(HAIR), color(OUTLINE), rounded(RADIUS))
    } else {
        m
    };
    row()
        .modifier(press(m, name, true, interaction, click).padding_symmetric(Dp(GAP), Dp(0.)))
        .item_spacing(Dp(GAP_S))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            if let Some(([r, g, b], shown)) = colour {
                swatch(shown, SWATCH, GAP_XS);
                line_at(weight(1.), format!("#{r:02X}{g:02X}{b:02X}"), BODY, INK);
            } else {
                line_at(weight(1.), "Rainbow", BODY, INK);
            }
            line(format!("A {alpha}"), CAPTION, MUTED);
            chevron(open);
        });
}

/// R, G, B or A as a strip that shows what each value would give.
pub fn channel(
    letter: &'static str,
    name: String,
    value: u32,
    bounds: [u32; 3],
    ends: [Color; 2],
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
) {
    let set = Arc::new(set);
    let [min, max, _] = bounds;
    row()
        .modifier(wide().height(Dp(FIELD)))
        .item_spacing(Dp(GAP_L))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            line_at(Modifier::new().width(Dp(STRIP)), letter, LABEL_TEXT, MUTED);
            let slide = set.clone();
            let strip = number::scrub(
                weight(1.).height(Dp(THUMB[1])),
                name.clone(),
                value,
                bounds,
                true,
                move |v, g| slide(v, g),
                || {},
            );
            let at = (value.clamp(min, max) - min) as f32 / (max - min).max(1) as f32;
            boxed()
                .modifier(strip)
                .alignment(Alignment::Center)
                .children(move || {
                    // Two round ends in their own colours, and the blend between.
                    boxed()
                        .modifier(draw_behind(
                            wide()
                                .height(Dp(STRIP))
                                .padding_symmetric(Dp(STRIP / 2.), Dp(0.)),
                            move |scope: DrawScope| {
                                let [w, h] = [scope.width, scope.height];
                                for (x, end) in [0., w - 2. * h].into_iter().zip(ends) {
                                    scope.draw_round_rect([x, 0.], [2. * h, h], h / 2., end);
                                }
                            },
                        ))
                        .children(move || {
                            spacer().modifier(wide().height(Dp(STRIP)).background(
                                Brush::linear_gradient(
                                    [0., 0.],
                                    [f32::INFINITY, 0.],
                                    [(0., ends[0]), (1., ends[1])],
                                ),
                            ));
                        });
                    spacer().modifier(draw_behind(
                        Modifier::new().match_parent_size(),
                        move |scope: DrawScope| {
                            let [w, h] = THUMB.map(|v| Dp(v).to_pixels_f32());
                            let edge = Dp(EDGE).to_pixels_f32();
                            let x = (scope.width - w) * at;
                            let radius = w / 2. + edge;
                            scope.draw_round_rect(
                                [x - edge, 0.],
                                [w + 2. * edge, h],
                                radius,
                                color(PANEL),
                            );
                            scope.draw_round_rect([x, 0.], [w, h], w / 2., color(WHITE));
                        },
                    ));
                });
            let typed = set.clone();
            number::plain(
                Modifier::new().width(Dp(NUMBER_WIDTH)),
                format!("{name} value"),
                value,
                bounds,
                move |v, g| typed(v, g),
            );
        });
}
