use super::*;
use compost_components::canvas::{DrawScope, canvas};

// Use the firmware's actual pixel renderer on a miniature grid. Freeze time
// so the tiles remain legible even with preview motion disabled.
fn thumbnail(effect: u8, width: f64) {
    canvas(move |scope: DrawScope| {
        let l = isycat::lighting::Light {
            effect,
            ..Default::default()
        };
        let hit = Some(isycat::lighting::Hit {
            at: 0,
            x: 112,
            y: 32,
        });
        let (cols, rows) = (33, 9);
        for r in 0..rows {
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
                };
                let x = scope.width / cols as f32;
                let y = scope.height / rows as f32;
                let rgb = keymap::rgb(l.pixel(led, time, hit, None, None));
                scope.draw_rect([x * c as f32, y * r as f32], [x + 0.5, y + 0.5], color(rgb));
            }
        }
        if effect == 8 {
            scope.draw_circle(
                [scope.width * 0.5, scope.height * 0.5],
                scope.height * 0.26,
                color(0xf3374b),
            );
            scope.draw_circle(
                [scope.width * 0.5, scope.height * 0.5],
                scope.height * 0.12,
                color(0xffffff),
            );
        }
    })
    .modifier(size(width, 28.).clip_shape(rounded(12.)));
}
pub(super) fn toolbar(ui: Ui, width: f64) {
    wrap(move || {
        let e = ui.get();
        segments(
            ["Effect", "Paint keys"],
            usize::from(e.painting),
            move |i| {
                ui.with_mut(|s| {
                    s.painting = i == 1;
                    if !s.painting {
                        s.paint_until = None;
                    }
                })
            },
        );
        segments(
            isycat::lighting::ZONES,
            e.config.light.zone.into(),
            move |i| ui.with_mut(|s| s.edit(|c| c.light.zone = i as u8)),
        );
        chip(
            if e.animate {
                "Pause preview"
            } else {
                "Play preview"
            },
            false,
            move || ui.with_mut(|s| s.animate = !s.animate),
        );
        if width > 850. {
            note(
                if e.painting {
                    "Drag to paint. Right-click a key to clear it."
                } else {
                    "Live preview at your brightness."
                },
                MUTED,
            );
        }
    });
}

pub(super) fn effects(ui: Ui, w: f64) {
    use isycat::lighting::EFFECTS;
    if ui.with(|s| s.painting) {
        paint(ui, w);
    } else {
        card(w, PANEL, move || {
            group_title("Effect", Some(&ui.with(|s| s.info().id.clone())));
            let light = ui.with(|s| s.config.light);
            let available = (w - 42.).max(100.);
            let cols = ((available + 8.) / 132.).floor().max(1.);
            let tile = ((available + 8.) / cols).floor() - 8.;
            flow_row()
                .item_spacing(Dp(8.))
                .line_spacing(Dp(8.))
                .children(move || {
                    for (i, label) in EFFECTS.into_iter().enumerate() {
                        let active = light.effect == i as u8;
                        surface()
                            .modifier(size(tile, 66.))
                            .style(fill(if active { ACCENT_BG } else { HIGH }))
                            .shape(rounded(if active { 12. } else { 18. }))
                            .content_alignment(Alignment::Center)
                            .accessibility_label(label)
                            .on_click(move || ui.with_mut(|s| s.edit(|c| c.light.effect = i as u8)))
                            .child(move || {
                                column()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .item_spacing(Dp(6.))
                                    .children(move || {
                                        thumbnail(i as u8, tile - 14.);
                                        weighted(
                                            label,
                                            13.,
                                            if active { ACCENT } else { INK },
                                            600,
                                        );
                                    });
                            });
                    }
                });
            if matches!(light.effect, 8 | 9) {
                note("Click the keyboard above to see this effect react.", MUTED);
            }
            range(
                format!(
                    "Brightness  {}%",
                    (u32::from(light.hsv[2]) * 100 + 127) / 255
                ),
                light.hsv[2].into(),
                0,
                255,
                1,
                "",
                move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.light.hsv[2] = v as u8)),
            );
            range("Speed", light.speed.into(), 0, 255, 1, "", move |v, id| {
                ui.with_mut(|s| s.adjust(id, |c| c.light.speed = v as u8))
            });
            range(
                "LED refresh",
                ui.with(|s| s.config.fps.into()),
                10,
                100,
                1,
                " fps",
                move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.fps = v as u8)),
            );
            colour_sliders(ui, 0, light.hsv);
            chip("Reset effect", false, move || {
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
        });
    }
    card(w, PANEL, move || {
        let e = ui.get();
        let d = &e.info().defaults;
        heading(&d.under_name, false);
        let l = e.config.light;
        let choices = d.under_choices.clone();
        let (under, hsv) = (d.under, d.under_hsv);
        wrap(move || {
            for &i in &choices {
                chip(descriptor::UNDER[i as usize].1, l.under == i, move || {
                    ui.with_mut(|s| s.edit(|c| c.light.under = i))
                });
            }
        });
        if (1..=3).contains(&l.under) {
            colour_sliders(ui, 1, l.under_hsv);
        }
        note(
            format!(
                "{} LEDs around the case edge.",
                LEDS.iter().filter(|l| l.key.is_none()).count()
            ),
            MUTED,
        );
        button(
            "Reset underglow",
            false,
            l.under != under || l.under_hsv != hsv,
            move || {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.light.under = under;
                        c.light.under_hsv = hsv
                    })
                })
            },
        );
    });
}
pub(super) fn set_colour(ui: Ui, which: usize, hsv: [u8; 3], id: std::sync::Arc<()>) {
    ui.with_mut(|s| {
        if which == 2 {
            s.update_colour(hsv, id);
            s.painting = true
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
pub(super) fn colour_sliders(ui: Ui, which: usize, hsv: [u8; 3]) {
    if which == 1 && ui.with(|s| s.config.light.under == 3) {
        range("Brightness", hsv[2].into(), 0, 255, 1, "", move |v, id| {
            set_colour(ui, which, [hsv[0], hsv[1], v as u8], id)
        });
        return;
    }
    row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(10.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            surface()
                .modifier(size(28., 28.))
                .style(fill(keymap::rgb(isycat::lighting::rgb(hsv))))
                .shape(rounded(12.));
            boxed()
                .modifier(Modifier::new().weight(1.))
                .alignment(Alignment::Center)
                .children(move || {
                    canvas(move |scope: DrawScope| {
                        let stops = [
                            0xff4040, 0xffe93d, 0x3bef64, 0x32e5ef, 0x4545ff, 0xfb3be4, 0xff4040,
                        ];
                        let gradient: [(f32, Color); 7] =
                            std::array::from_fn(|i| (i as f32 / 6., color(stops[i])));
                        scope.draw_linear_gradient([0., 0.], [scope.width, 0.], &gradient);
                    })
                    .modifier(
                        Modifier::new()
                            .fill_max_width()
                            .height(Dp(14.))
                            .clip_shape(rounded(7.)),
                    );
                    let gesture = remember(|| std::sync::Arc::new(()));
                    compost_components::md3::slider::slider(hsv[0] as f32)
                        .modifier(Modifier::new().fill_max_width())
                        .value_range(0.0..=255.)
                        .accessibility_label("Hue")
                        .active_track_color(Color::TRANSPARENT)
                        .inactive_track_color(Color::TRANSPARENT)
                        .thumb_color(color(INK))
                        .show_stop_indicator(false)
                        .on_change(move |v: f32| {
                            set_colour(ui, which, [v.round() as u8, hsv[1], hsv[2]], gesture.get())
                        })
                        .on_change_finished(move || gesture.set(std::sync::Arc::new(())));
                });
            title(hsv[0].to_string(), 13., ACCENT);
        });
    for (i, label) in [(1, "Saturation"), (2, "Brightness")] {
        // The effect and game modes have separate brightness controls.
        if matches!(which, 0 | 5) && i == 2 {
            continue;
        }
        range(label, hsv[i].into(), 0, 255, 1, "", move |v, id| {
            let mut next = hsv;
            next[i] = v as u8;
            set_colour(ui, which, next, id);
        });
    }
}
fn paint(ui: Ui, w: f64) {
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
    card(w, PANEL, move || {
        let e = ui.get();
        heading("Paint keys", false);
        flow_row()
            .item_spacing(Dp(8.))
            .line_spacing(Dp(8.))
            .children(move || {
                let e = ui.get();
                for (i, hsv) in e.config.palette.into_iter().enumerate() {
                    let active = e.slot == Some(i);
                    surface()
                        .modifier(size(42., 42.))
                        .style(fill(if active { INK } else { PANEL }))
                        .shape(rounded(if active { 14. } else { 22. }))
                        .content_alignment(Alignment::Center)
                        .accessibility_label(format!("Colour {}", i + 1))
                        .on_click(move || {
                            ui.with_mut(|s| {
                                s.painting = true;
                                s.slot = Some(i);
                                s.brush = Some(hsv)
                            })
                        })
                        .child(move || {
                            let side = if active { 36. } else { 42. };
                            let shape = rounded(if active { 10. } else { 21. });
                            if hsv[2] == 0 {
                                canvas(move |scope: DrawScope| {
                                    scope.draw_rect(
                                        [0., 0.],
                                        [scope.width, scope.height],
                                        color(0x17171c),
                                    );
                                    let d = scope.width / 9.;
                                    for i in -5..5 {
                                        let x = i as f32 * d * 2.;
                                        scope.draw_polygon(
                                            &[
                                                [x, 0.],
                                                [x + d, 0.],
                                                [x + d + scope.width, scope.height],
                                                [x + scope.width, scope.height],
                                            ],
                                            color(0x41404a),
                                        );
                                    }
                                })
                                .modifier(size(side, side).clip_shape(shape));
                            } else {
                                surface()
                                    .modifier(size(side, side))
                                    .style(fill(keymap::rgb(isycat::lighting::rgb(hsv))))
                                    .shape(shape);
                            }
                        });
                }
            });
        wrap(move || {
            let e = ui.get();
            chip(
                "Custom",
                e.painting && e.brush.is_some() && e.slot.is_none(),
                move || {
                    ui.with_mut(|s| {
                        s.painting = true;
                        s.brush = Some(s.brush_colour().unwrap_or(s.config.palette[0]));
                        s.slot = None;
                    })
                },
            );
            chip("Erase", e.painting && e.brush.is_none(), move || {
                ui.with_mut(|s| {
                    s.painting = true;
                    s.slot = None;
                    s.brush = None
                })
            });
            chip("Done", !e.painting, move || {
                ui.with_mut(|s| {
                    s.painting = false;
                    s.paint_until = None;
                })
            });
            chip(
                if e.paint_until.is_some() {
                    "Stop keyboard painting"
                } else {
                    "Paint on keyboard · 60 s"
                },
                e.paint_until.is_some(),
                move || {
                    ui.with_mut(|s| {
                        s.paint_until = s.paint_until.is_none().then(|| {
                            compost_ui::time::Instant::now() + std::time::Duration::from_secs(60)
                        });
                    })
                },
            );
            button("Fill", false, e.brush_colour().is_some(), move || {
                ui.with_mut(|s| s.paint(None))
            });
            chip("Reset palette", false, move || {
                ui.with_mut(Editor::reset_palette)
            });
            chip("Clear all paint", false, move || {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.paint.fill(None);
                        c.paint_slots.fill(0)
                    })
                })
            });
        });
        if let Some(i) = e.slot {
            note(
                format!(
                    "Colour {}  ·  Editing changes every key linked to this colour.",
                    i + 1
                ),
                MUTED,
            );
        }
        if let Some(hsv) = e.brush_colour() {
            colour_sliders(ui, 2, hsv)
        }
        toggle(
            &e.info().defaults.paint_label,
            e.config.light.show_paint,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.show_paint = v)),
        );
        let count = e.config.paint.iter().flatten().count();
        note(
            format!(
                "{count} {} painted. Paint sits above the effect.",
                if count == 1 { "key" } else { "keys" }
            ),
            MUTED,
        );
    });
}
pub(super) fn indicators(ui: Ui, w: f64) {
    for (i, lock, bit) in [(1, "Scroll Lock", 4), (0, "Caps Lock", 2)] {
        card(w, PANEL, move || {
            let e = ui.get();
            let l = e.config.light;
            let indicator = &e.info().defaults.locks[i];
            group_title(&indicator.label, Some(&e.info().id));
            let which = i + 3;
            let col = [l.caps, l.scroll][i];
            let default_colour = indicator.colour;
            if indicator.personal {
                badge("isycat defaults", ACCENT_BG, ACCENT);
            }
            toggle(
                format!("Light the {lock} key when it’s on"),
                col.is_some(),
                move |v| {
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
                colour_sliders(ui, which, hsv)
            }
            if !e.connected {
                toggle(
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
                badge(
                    format!(
                        "{lock} is {}",
                        if e.locks & bit != 0 { "on" } else { "off" }
                    ),
                    CHIP,
                    TEAL,
                );
            }
            let default = indicator.enabled.then_some(default_colour);
            button(
                format!("Reset {}", indicator.label),
                false,
                col != default,
                move || {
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
                },
            );
        });
    }
    card(w, PANEL, move || {
        let e = ui.get();
        toggle(
            "Keep indicators visible when lighting is off",
            e.config.light.indicators_over_off,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.indicators_over_off = v)),
        );
        if !e.connected {
            toggle("Preview with Num Lock on", e.locks & 1 != 0, move |v| {
                ui.with_mut(|s| {
                    if !s.connected {
                        if v { s.locks |= 1 } else { s.locks &= !1 }
                    }
                })
            });
        }
    });
}
