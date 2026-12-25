use super::*;
use crate::editor::Lights;
use compost_components::image::{ContentScale, ImageData, image};
use std::sync::OnceLock;

// The miniatures are static even when the keyboard animates. Rasterize the
// firmware samples once and reuse Compost's shared pixel data and content hash.
fn tile_pixels(effect: u8) -> ImageData {
    let l = isycat::lighting::Light {
        effect,
        ..Default::default()
    };
    let hit = Some(isycat::lighting::Hit {
        at: 0,
        x: 112,
        y: 32,
    });
    const SCALE: usize = 3;
    let (cols, rows) = (33usize, 9usize);
    let mut pixels = Vec::with_capacity(cols * rows * SCALE * SCALE * 4);
    for r in 0..rows {
        let start = pixels.len();
        for c in 0..cols {
            let mut led = LEDS[0];
            led.key = Some(0);
            led.x = (c * 7) as u8;
            led.y = (r * 8) as u8;
            let time = match effect {
                1 => c * 64,
                2 => c / 11 * 680,
                8 => 0,
                _ => 132,
            } as u32;
            let [red, green, blue] = l.pixel(led, time, hit, None, None);
            // Repeat samples so bilinear scaling keeps the distinct
            // cells visible on the raindrops and splash tiles.
            for _ in 0..SCALE {
                pixels.extend_from_slice(&[red, green, blue, 255]);
            }
        }
        let end = pixels.len();
        for _ in 1..SCALE {
            pixels.extend_from_within(start..end);
        }
    }
    ImageData::from_rgba(pixels, (cols * SCALE) as u32, (rows * SCALE) as u32)
}

fn tile(effect: u8) -> ImageData {
    const N: usize = isycat::lighting::EFFECTS.len();
    static TILES: [OnceLock<ImageData>; N] = [const { OnceLock::new() }; N];
    TILES[effect as usize]
        .get_or_init(|| tile_pixels(effect))
        .clone()
}

#[test]
fn effect_tiles_share_immutable_pixels_across_redraws() {
    for i in 0..isycat::lighting::EFFECTS.len() {
        let first = tile(i as u8);
        assert_eq!(first.data.len(), (first.width * first.height * 4) as usize);
        assert!(
            first
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        let next = tile(i as u8);
        assert!(std::sync::Arc::ptr_eq(&first.data, &next.data));
    }
}

fn thumbnail(effect: u8, width: f64) {
    let paint = move || {
        image()
            .painter(tile(effect))
            .content_scale(ContentScale::FillBounds)
            .modifier(size(width, EFFECT_HEIGHT).clip_shape(rounded(GAP_S)));
    };
    if effect == 8 {
        // Keep the reactive highlight circular at every tile width.
        boxed().alignment(Alignment::Center).children(move || {
            paint();
            for (side, shade) in DROP.into_iter().zip([HIT, WHITE]) {
                swatch(shade, side, side / 2.);
            }
        });
    } else {
        paint();
    }
}
pub(super) fn toolbar(ui: Ui, width: f64) {
    let e = ui.get();
    view_switch(
        vec![
            Choice::new(Lights::Effect, "Effect"),
            Choice::new(Lights::Paint, "Paint keys"),
            Choice::new(Lights::Indicators, "Indicators"),
        ],
        e.lights,
        move |lights: Lights| ui.with_mut(|s| s.show_lights(lights)),
    );
    stretch();
    let zone = e.config.light.zone;
    segmented_choice(
        isycat::lighting::ZONES
            .into_iter()
            .enumerate()
            .map(|(i, name)| Choice::new(i as u8, name))
            .collect(),
        zone,
        move |zone: u8| ui.with_mut(|s| s.edit(|c| c.light.zone = zone)),
    );
    let toggle = move || ui.with_mut(|s| s.animate = !s.animate);
    let (label, icon) = if e.animate {
        ("Pause preview", DittoIcons::PAUSE)
    } else {
        ("Play preview", DittoIcons::PLAY_ARROW)
    };
    if width < board::NARROWEST {
        icon_button(icon, label, toggle);
    } else {
        button(label, toggle).icon(icon);
    }
}

pub(super) fn show(ui: Ui, width: f64) {
    let lights = ui.with(|s| s.lights);
    compost_ui::key(lights as usize, || match lights {
        Lights::Effect => beside(
            width,
            TWO_COLUMNS,
            vec![(2.325, part(ui, effects)), (1., part(ui, underglow))],
        ),
        Lights::Paint => {
            let colour = ui.with(|s| s.brush_colour().is_some());
            let mut parts = vec![(440., part(ui, paint)), (380., part(ui, underglow))];
            if colour {
                parts.insert(0, (500., part(ui, brush_card)));
            }
            beside(width, THREE_COLUMNS, parts)
        }
        Lights::Indicators => beside(
            width,
            TWO_COLUMNS,
            vec![(1., part(ui, scroll_lock)), (1., part(ui, caps_lock))],
        ),
    });
}

fn effects(ui: Ui, w: f64) {
    use isycat::lighting::EFFECTS;
    card(move || {
        titled_from("Effect", Some(&ui.with(|s| s.info().id.clone())));
        let light = ui.with(|s| s.config.light);
        let room = inside(w);
        let cols = ((room + GAP) / (EFFECT_TILE[0] + GAP))
            .floor()
            .clamp(1., 5.);
        let width = ((room + GAP) / cols).floor() - GAP;
        flow_row()
            .item_spacing(Dp(GAP))
            .line_spacing(Dp(GAP))
            .children(move || {
                for (i, label) in EFFECTS.into_iter().enumerate() {
                    card(move || {
                        thumbnail(i as u8, width - 2. * CARD_GAP);
                        text(label).style(Ditto::types().label);
                    })
                    .kind(CardKind::Item)
                    .chosen(light.effect == i as u8)
                    .on_click(move || ui.with_mut(|s| s.edit(|c| c.light.effect = i as u8)))
                    .modifier(Modifier::new().width(Dp(width)));
                }
            });
        if matches!(light.effect, 8 | 9) {
            note("Click the keyboard above to see this effect react.");
        }
        // Colour and timing stand beside each other where they fit.
        let half = columns(room, 2);
        if room >= TWO_COLUMNS - LABEL {
            row()
                .modifier(wide())
                .item_spacing(Dp(2. * GAP_L))
                .children(move || {
                    column()
                        .modifier(weight(1.))
                        .item_spacing(Dp(CARD_GAP))
                        .children(move || colour_selector(ui, 0, light.hsv));
                    column()
                        .modifier(Modifier::new().width(Dp(half - CARD_GAP)))
                        .item_spacing(Dp(CARD_GAP))
                        .children(move || timing(ui));
                });
        } else {
            colour_selector(ui, 0, light.hsv);
            timing(ui);
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
}
fn timing(ui: Ui) {
    let speed = ui.with(|s| s.config.light.speed);
    amount("Speed", speed.into(), 0, 255, 1, None, move |v, id| {
        ui.with_mut(|s| s.adjust(id, |c| c.light.speed = v as u8))
    });
    amount(
        "LED refresh",
        ui.with(|s| s.config.fps.into()),
        10,
        100,
        1,
        Some(Measure::new("fps", ditto::Kind::Frequency, 1.)),
        move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.fps = v as u8)),
    );
    button("Reset effect", move || {
        ui.with_mut(|s| {
            let d = &s.info().defaults;
            let (effect, hsv, speed, fps) = (d.effect, d.hsv, d.speed, d.fps);
            s.edit(|c| {
                c.light.effect = effect;
                c.light.hsv = hsv;
                c.light.speed = speed;
                c.fps = fps;
            });
        })
    });
}
fn underglow(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let d = &e.info().defaults;
        titled(&d.under_name, || {});
        let l = e.config.light;
        let choices = d.under_choices.clone();
        let (under, hsv) = (d.under, d.under_hsv);
        wrap(move || {
            for &i in &choices {
                chip(descriptor::UNDER[i as usize].1, l.under == i, move |_| {
                    ui.with_mut(|s| s.edit(|c| c.light.under = i))
                });
            }
        });
        if (1..=3).contains(&l.under) {
            colour_selector(ui, 1, l.under_hsv);
        }
        note(format!(
            "{} LEDs around the case edge.",
            LEDS.iter().filter(|l| l.key.is_none()).count()
        ));
        button("Reset underglow", move || {
            ui.with_mut(|s| {
                s.edit(|c| {
                    c.light.under = under;
                    c.light.under_hsv = hsv
                })
            })
        })
        .enabled(l.under != under || l.under_hsv != hsv);
    })
    .modifier(Modifier::new().width(Dp(w)));
}
pub(super) fn set_colour(ui: Ui, which: usize, hsv: [u8; 3], id: std::sync::Arc<()>) {
    ui.with_mut(|s| {
        if which == 2 {
            s.update_colour(hsv, id)
        } else {
            s.adjust(id, |c| match which {
                0 => c.light.hsv = hsv,
                1 => c.light.under_hsv = hsv,
                3 => c.light.caps = Some(hsv),
                4 => {
                    c.scroll_hsv = hsv;
                    c.light.scroll = Some(hsv)
                }
                _ => c.light.game = Some(hsv),
            })
        }
    });
}
mod colour;
pub(super) use colour::colour_selector;

/// Colours and tools in one row right under the keyboard.
pub(super) fn tools(ui: Ui) {
    let deadline = ui.with(|s| s.paint_until);
    compost_ui::launch(deadline, async move {
        if let Some(until) = deadline {
            compost_ui::time::sleep_until(until).await;
            ui.with_mut(|s| {
                if s.paint_until == deadline {
                    s.paint_until = None
                }
            });
        }
    });
    wrap(move || {
        let e = ui.get();
        row().children(move || {
            let e = ui.get();
            for (i, hsv) in e.config.palette.into_iter().enumerate() {
                let shade = (hsv[2] > 0).then(|| keymap::rgb(isycat::lighting::rgb(hsv)));
                brush(
                    shade,
                    format!("Colour {}", i + 1),
                    e.slot == Some(i),
                    move || {
                        ui.with_mut(|s| {
                            s.slot = Some(i);
                            s.brush = Some(hsv)
                        })
                    },
                );
            }
        });
        chip("Custom", e.brush.is_some() && e.slot.is_none(), move |_| {
            ui.with_mut(|s| {
                s.brush = Some(s.brush_colour().unwrap_or(s.config.palette[0]));
                s.slot = None;
            })
        });
        icon_button(icons::INK_ERASER, "Erase", move || {
            ui.with_mut(|s| {
                s.slot = None;
                s.brush = None
            })
        })
        .on(e.brush_colour().is_none());
        button("Fill", move || ui.with_mut(|s| s.paint(None)))
            .icon(icons::FORMAT_COLOR_FILL)
            .enabled(e.brush_colour().is_some());
        let running = e.paint_until.is_some();
        button(
            if running {
                "Stop keyboard painting"
            } else {
                "Paint on keyboard · 60 s"
            },
            move || {
                ui.with_mut(|s| {
                    s.paint_until = s.paint_until.is_none().then(|| {
                        compost_ui::time::Instant::now() + std::time::Duration::from_secs(60)
                    });
                })
            },
        )
        .icon(DittoIcons::KEYBOARD);
        button("Done", move || {
            ui.with_mut(|s| s.show_lights(Lights::Effect))
        })
        .kind(ButtonKind::Text)
        .icon(DittoIcons::CHECK);
    });
}
fn brush_card(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        titled(
            e.slot
                .map_or("Custom colour".into(), |i| format!("Colour {}", i + 1)),
            || {},
        );
        if let Some(hsv) = e.brush_colour() {
            colour_selector(ui, 2, hsv)
        }
        if e.slot.is_some() {
            note("Editing changes every key linked to this colour.");
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
}
fn paint(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        switch_row(
            &e.info().defaults.paint_label,
            e.config.light.show_paint,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.show_paint = v)),
        );
        let count = e.config.paint.iter().flatten().count();
        note(format!(
            "{count} {} painted. Paint sits above the effect.",
            if count == 1 { "key" } else { "keys" }
        ));
        wrap(move || {
            button("Reset palette", move || ui.with_mut(Editor::reset_palette))
                .icon(DittoIcons::UNDO);
            button("Clear all paint", move || {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.paint.fill(None);
                        c.paint_slots.fill(0)
                    })
                })
            })
            .icon(DittoIcons::DELETE);
        });
    })
    .title("Paint")
    .modifier(Modifier::new().width(Dp(w)));
}
fn scroll_lock(ui: Ui, w: f64) {
    indicator(ui, w, 1, "Scroll Lock", 4)
}
fn caps_lock(ui: Ui, w: f64) {
    indicator(ui, w, 0, "Caps Lock", 2);
    card(move || {
        let e = ui.get();
        switch_row(
            "Keep indicators visible when lighting is off",
            e.config.light.indicators_over_off,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.indicators_over_off = v)),
        );
        if !e.connected {
            switch_row("Preview with Num Lock on", e.locks & 1 != 0, move |v| {
                ui.with_mut(|s| {
                    if !s.connected {
                        if v { s.locks |= 1 } else { s.locks &= !1 }
                    }
                })
            });
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
}
fn indicator(ui: Ui, w: f64, i: usize, lock: &'static str, bit: u8) {
    card(move || {
        let e = ui.get();
        let l = e.config.light;
        let indicator = &e.info().defaults.locks[i];
        let (personal, id) = (indicator.personal, e.info().id.clone());
        titled(&indicator.label, move || {
            if personal {
                badge("isycat defaults").tone(Tone::Chosen);
            }
            source_badge(Some(&id));
        });
        let which = i + 3;
        let col = [l.caps, l.scroll][i];
        let default_colour = indicator.colour;
        switch_row(
            format!("Light the {lock} key when it’s on"),
            col.is_some(),
            move |v: bool| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        if which == 3 {
                            c.light.caps = v.then_some(default_colour)
                        } else {
                            c.light.scroll = v.then_some(c.scroll_hsv)
                        }
                    })
                })
            },
        );
        if let Some(hsv) = col {
            colour_selector(ui, which, hsv)
        }
        if !e.connected {
            switch_row(
                format!("Preview with {lock} on"),
                e.locks & bit != 0,
                move |v| {
                    ui.with_mut(|s| {
                        if !s.connected {
                            if v { s.locks |= bit } else { s.locks &= !bit }
                        }
                    })
                },
            );
        } else {
            badge(format!(
                "{lock} is {}",
                if e.locks & bit != 0 { "on" } else { "off" }
            ))
            .tone(Tone::Outside);
        }
        let default = indicator.enabled.then_some(default_colour);
        button(format!("Reset {}", indicator.label), move || {
            ui.with_mut(|s| {
                s.edit(|c| {
                    if which == 3 {
                        c.light.caps = default
                    } else {
                        c.light.scroll = default;
                        c.scroll_hsv = default_colour
                    }
                })
            })
        })
        .enabled(col != default);
    })
    .modifier(Modifier::new().width(Dp(w)));
}
