use super::*;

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
    // The brush's colour is what the Paint tab is for, so it starts open.
    let expanded = remember(move || which == 2);
    let open = expanded.get();
    let draft = remember(|| None::<([u8; 3], [u8; 4])>);
    let [r, g, b] = isycat::lighting::rgb([hsv[0], hsv[1], 255]);
    let rgba = draft
        .get()
        .filter(|(stored, _)| *stored == hsv)
        .map_or([r, g, b, hsv[2]], |(_, raw)| raw);
    let [r, g, b, a] = rgba;
    labelled("Colour", move || {
        // The colour itself. A says how bright the LED shows it.
        let shown = keymap::rgb([r, g, b]);
        colour_value(
            wide(),
            label,
            (!rainbow).then_some(([r, g, b], shown)),
            a,
            open,
            move || {
                expanded.set(!open);
                if let 3 | 4 = which {
                    // Point at the key this light belongs to.
                    ui.with_mut(|s| {
                        if let Some(key) = s.info().defaults.locks[which - 3].key {
                            s.key = key
                        }
                    })
                }
            },
        )
    });
    if !open {
        return;
    }
    column()
        .modifier(wide())
        .item_spacing(Dp(GAP_S))
        .children(move || {
            for (i, name) in ["red", "green", "blue", "LED brightness"]
                .into_iter()
                .enumerate()
            {
                if rainbow && i != 3 {
                    continue;
                }
                let limits = bounds
                    .filter(|_| i == 3)
                    .map_or([0, 255, 1], |b| [b.min, b.max, b.step]);
                let endpoint = |value: u32| {
                    let mut rgb = [r, g, b];
                    if i == 3 {
                        rgb = rgb.map(|c| ((u32::from(c) * value) / 255) as u8);
                    } else {
                        rgb[i] = value as u8;
                    }
                    color(keymap::rgb(rgb))
                };
                let [min, max, _] = limits;
                channel(
                    ["R", "G", "B", "A"][i],
                    format!("{label} {name}"),
                    rgba[i].into(),
                    limits,
                    [endpoint(min), endpoint(max)],
                    move |v, gesture| {
                        let mut next = rgba;
                        next[i] = v as u8;
                        if next == rgba {
                            return;
                        }
                        let mut output = encode(next, hsv, i == 3);
                        output[2] = u32::from(output[2]).clamp(min, max) as u8;
                        draft.set(Some((output, next)));
                        set_colour(ui, which, output, gesture);
                    },
                );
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
