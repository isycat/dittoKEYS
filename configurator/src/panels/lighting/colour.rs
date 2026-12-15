use super::*;
use std::sync::Arc;

// Keep the exact channels while editing. The wire format folds RGB intensity
// and the LED brightness multiplier into one value.
fn encode([r, g, b, a]: [u8; 4], previous: [u8; 3], brightness_only: bool) -> [u8; 3] {
    let high = r.max(g).max(b);
    let v = ((u16::from(high) * u16::from(a) + 127) / 255) as u8;
    if brightness_only || high == 0 {
        return [previous[0], previous[1], v];
    }
    let delta = f32::from(high - r.min(g).min(b));
    if delta == 0. {
        return [previous[0], 0, v];
    }
    let [red, green, blue] = [r, g, b].map(f32::from);
    let sector = if high == r {
        (green - blue) / delta
    } else if high == g {
        2. + (blue - red) / delta
    } else {
        4. + (red - green) / delta
    };
    [
        (sector.rem_euclid(6.) * 42.5).round() as u8,
        (delta * 255. / f32::from(high)).round() as u8,
        v,
    ]
}

pub(in crate::panels) fn colour_selector(ui: Ui, which: usize, hsv: [u8; 3]) {
    let slot = if which == 2 {
        ui.with(|s| s.slot)
    } else {
        None
    };
    let rainbow = which == 1 && ui.with(|s| s.config.light.under == 3);
    compost_ui::key((which, slot, rainbow), || picker(ui, which, hsv, rainbow));
}

fn picker(ui: Ui, which: usize, hsv: [u8; 3], rainbow: bool) {
    let label = [
        "Effect colour",
        "Underglow colour",
        "Paint colour",
        "Caps Lock colour",
        "Scroll Lock colour",
        "F1 colour",
    ][which];
    let bounds = if which == 5 {
        ui.with(|s| {
            s.info()
                .game
                .items
                .iter()
                .find(|f| f.id == "led_brightness" && f.visible(&s.config))
                .map(|f| f.bounds)
        })
    } else {
        None
    };
    let expanded = remember(|| false);
    let open = expanded.get();
    let draft = remember(|| None::<([u8; 3], [u8; 4])>);
    let [r, g, b] = isycat::lighting::rgb([hsv[0], hsv[1], 255]);
    let rgba = draft
        .get()
        .filter(|(stored, _)| *stored == hsv)
        .map_or([r, g, b, hsv[2]], |(_, raw)| raw);
    let [r, g, b, a] = rgba;
    surface()
        .modifier(Modifier::new().height(Dp(44.)))
        .shape(rounded(22.))
        .style(fill(if open { ACCENT_BG } else { CHIP }))
        .accessibility_label(label)
        .on_click(move || expanded.set(!open))
        .content_alignment(Alignment::Center)
        .child(move || {
            row()
                .modifier(Modifier::new().padding_all(Dp(8.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .item_spacing(Dp(10.))
                .children(move || {
                    if rainbow {
                        title("Rainbow", 14., INK);
                    } else {
                        surface()
                            .modifier(size(28., 28.))
                            .shape(rounded(14.))
                            .style(fill(keymap::rgb(isycat::lighting::rgb(hsv))));
                        weighted(format!("#{r:02X}{g:02X}{b:02X}"), 14., INK, 600);
                    }
                    title(format!("A {a}"), 14., ACCENT);
                    symbol(
                        if open {
                            round::ARROW_DROP_UP_SVG
                        } else {
                            round::ARROW_DROP_DOWN_SVG
                        },
                        ACCENT,
                        20.,
                    );
                });
        });
    if !open {
        return;
    }
    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            for (i, name) in ["red", "green", "blue", "LED brightness"]
                .into_iter()
                .enumerate()
            {
                if rainbow && i != 3 {
                    continue;
                }
                let (min, max, step) = bounds
                    .filter(|_| i == 3)
                    .map_or((0, 255, 1), |b| (b.min, b.max, b.step));
                let endpoint = |value: u32| {
                    let mut rgb = [r, g, b];
                    if i == 3 {
                        rgb = rgb.map(|c| ((u32::from(c) * value) / 255) as u8);
                    } else {
                        rgb[i] = value as u8;
                    }
                    color(keymap::rgb(rgb))
                };
                let stops = [(0., endpoint(min)), (1., endpoint(max))];
                row()
                    .modifier(Modifier::new().fill_max_width())
                    .item_spacing(Dp(10.))
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        boxed()
                            .modifier(Modifier::new().width(Dp(16.)))
                            .children(move || title(["R", "G", "B", "A"][i], 14., INK));
                        boxed()
                            .modifier(Modifier::new().weight(1.))
                            .alignment(Alignment::Center)
                            .children(move || {
                                let gradient =
                                    Brush::linear_gradient([0., 0.], [f32::INFINITY, 0.], stops);
                                spacer().modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .height(Dp(14.))
                                        .clip_shape(rounded(7.))
                                        .background(gradient),
                                );
                                let gesture = remember(|| Arc::new(()));
                                compost_components::md3::slider::slider(
                                    u32::from(rgba[i]).clamp(min, max) as f32,
                                )
                                .modifier(Modifier::new().fill_max_width())
                                .value_range(min as f32..=max as f32)
                                .accessibility_label(format!("{label} {name}"))
                                .active_track_color(Color::TRANSPARENT)
                                .inactive_track_color(Color::TRANSPARENT)
                                .thumb_color(color(INK))
                                .show_stop_indicator(false)
                                .on_change(move |v: f32| {
                                    let mut next = rgba;
                                    next[i] = if v >= max as f32 {
                                        max
                                    } else {
                                        (min + ((v - min as f32) / step as f32).round() as u32
                                            * step)
                                            .min(max)
                                    } as u8;
                                    if next == rgba {
                                        return;
                                    }
                                    let mut output = encode(next, hsv, i == 3);
                                    output[2] = u32::from(output[2]).clamp(min, max) as u8;
                                    draft.set(Some((output, next)));
                                    set_colour(ui, which, output, gesture.get());
                                })
                                .on_change_finished(move || gesture.set(Arc::new(())));
                            });
                        boxed()
                            .modifier(Modifier::new().width(Dp(28.)))
                            .alignment(Alignment::Center)
                            .children(move || title(rgba[i].to_string(), 13., ACCENT));
                    });
            }
            note("A · LED brightness", MUTED);
        });
}

#[test]
fn led_brightness_and_rgb() {
    for (rgb, hue) in [([255, 0, 0], 0), ([0, 255, 0], 85), ([0, 0, 255], 170)] {
        let [r, g, b] = rgb;
        for a in [0, 1, 128, 255] {
            assert_eq!(encode([r, g, b, a], [0; 3], false), [hue, 255, a]);
        }
    }
    assert_eq!(encode([128, 0, 0, 128], [0; 3], false), [0, 255, 64]);
    assert_eq!(
        encode([255, 255, 255, 120], [96, 20, 255], false),
        [96, 0, 120]
    );
    assert_eq!(encode([0, 0, 0, 255], [96, 20, 255], false), [96, 20, 0]);
    for h in 0..=255 {
        let [r, g, b] = isycat::lighting::rgb([h, 127, 255]);
        assert_eq!(encode([r, g, b, 0], [h, 127, 255], true), [h, 127, 0]);
    }
}
