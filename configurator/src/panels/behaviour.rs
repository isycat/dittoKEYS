use super::*;
use keyboard_core::{Keymap, engine::Engine};

#[test]
fn navigation_try_it_uses_firmware_groups_and_game_bypass() {
    let mut e = Editor::default();
    e.edit(|c| {
        c.game.follow = false;
        c.game.active = false;
        c.settings.groups = 31;
    });
    for (mods, key, output, code) in [
        (1, 75, 1, 74),
        (0, 77, 1, 77),
        (3, 80, 2, 74),
        (6, 79, 3, 79),
        (5, 80, 3, 43),
        (5, 79, 1, 43),
        (7, 79, 7, 79),
    ] {
        assert_eq!(preview(&e, mods, key), Some((output, code, false)));
    }
    e.edit(|c| c.settings.groups = 0);
    assert_eq!(preview(&e, 1, 75), Some((1, 75, false)));
    e.edit(|c| {
        c.settings.groups = 31;
        c.game.active = true;
        c.game.bypass = true;
    });
    assert_eq!(preview(&e, 1, 75), Some((1, 75, true)));
}

// Exercise the same modifier ordering, rule priority and bypass as the
// firmware, without depending on the user's physical navigation bindings.
fn preview(e: &Editor, mods: u8, key: u16) -> Option<(u8, u16, bool)> {
    let c = &e.config;
    let built_in = descriptor::Device::offline();
    let current = e.info();
    if current.behaviour.rules != built_in.behaviour.rules
        || current.remap_names != built_in.remap_names
    {
        return None;
    }
    let map = Keymap {
        layers: [c.map.layers[0]],
        keys: [[0xe0, 0xe1, 0xe2, 0xe3, key].map(isycat::binding)],
    };
    let mut engine = Engine::<5>::new(c.settings);
    engine.bypass = e.game_active() && c.game.bypass;
    for i in 0..5 {
        if i == 4 || mods & (1 << i) != 0 {
            engine.change(&map, i, true, i as u32, &mut |_| {});
        }
    }
    let report = engine.report();
    Some((report.mods, report.boot()[2] as u16, engine.bypass))
}

fn chord(value: &str, output: bool, sent: Option<&str>) {
    for (i, key) in value.split('+').enumerate() {
        if i != 0 {
            title("+", 12., MUTED);
        }
        if matches!(key, "Ctrl" | "Alt" | "Shift" | "Gui")
            && sent.is_some_and(|s| !s.split('+').any(|p| p == key))
        {
            let key = key.to_owned();
            boxed().alignment(Alignment::Center).children(move || {
                badge(&key, CHIP, MUTED);
                surface()
                    .modifier(size(10. + key.len() as f64 * 6., 1.))
                    .style(fill(INK));
            });
            continue;
        }
        badge(
            key,
            if output { ACCENT_BG } else { CHIP },
            if output { ACCENT } else { INK },
        );
    }
}
fn result(e: &Editor, caption: &'static str, mods: u8, key: u16, output: bool) {
    let label = name(&e.config, key | ((mods as u16) << 8));
    surface()
        .modifier(Modifier::new().fill_max_width())
        .style(fill(if output { HIGH } else { BG }))
        .shape(rounded(14.))
        .child(move || {
            let label = label.clone();
            flow_row()
                .modifier(Modifier::new().padding_all(Dp(12.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .item_spacing(Dp(6.))
                .line_spacing(Dp(6.))
                .children(move || {
                    text(caption)
                        .size(Dp(13.))
                        .color(color(MUTED))
                        .modifier(Modifier::new().width(Dp(92.)));
                    chord(&label, output, None);
                });
        });
}
pub(super) fn toolbar(ui: Ui, width: f64) {
    wrap(move || {
        segments(
            ["Navigation remaps", "Pause tap dance", "Tap/Hold keys"],
            ui.with(|s| s.behaviour as usize),
            move |i| ui.with_mut(|s| s.behaviour = i as u8),
        );
        if width > 890. {
            note("Keys using this behaviour light up on the board.", MUTED);
        }
    });
}

pub(super) fn remaps(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let s = e.config.settings;
        heading("Navigation remaps", false);
        let defaults = &e.info().behaviour;
        for (id, label) in e.info().remaps.iter().enumerate() {
            let bit = 1 << id;
            toggle(label, s.groups & bit != 0, move |v| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        if v {
                            c.settings.groups |= bit
                        } else {
                            c.settings.groups &= !bit
                        }
                    })
                })
            });
            for line in defaults.rules[id].lines() {
                if s.groups & bit == 0 {
                    note(line, MUTED);
                    continue;
                }
                let Some((from, to)) = line.split_once(" → ") else {
                    note(line, INK);
                    continue;
                };
                let (to, except) = to.split_once("   ·   ").unwrap_or((to, ""));
                let (from, to, except) = (from.to_owned(), to.to_owned(), except.to_owned());
                wrap(move || {
                    chord(&from, false, Some(&to));
                    title("→", 15., MUTED);
                    chord(&to, true, None);
                    if !except.is_empty() {
                        title(&except, 12., MUTED);
                    }
                });
            }
        }
        let groups = defaults.groups;
        note(
            "Crossed-out modifiers are released before the new key is sent.",
            MUTED,
        );
        button("Reset remaps", false, s.groups != groups, move || {
            ui.with_mut(|s| s.edit(|c| c.settings.groups = groups))
        });
    });
}
pub(super) fn try_remaps(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let mods = remember(|| 1u8);
        let key = remember(|| 75u16);
        wrap(|| {
            weighted("Try it", 17., INK, 600);
            note("Select modifiers, then a key.", MUTED);
        });
        wrap(move || {
            for (i, label) in ["Ctrl", "Shift", "Alt", "Win"].into_iter().enumerate() {
                let mask = 1 << i;
                chip(label, mods.get() & mask != 0, move || {
                    mods.set(mods.get() ^ mask)
                });
            }
        });
        wrap(move || {
            for code in [75, 78, 74, 77, 80, 79] {
                chip(
                    ui.with(|s| name(&s.config, code)),
                    key.get() == code,
                    move || key.set(code),
                );
            }
        });
        result(&e, "You press", mods.get(), key.get(), false);
        if let Some((out, code, bypass)) = preview(&e, mods.get(), key.get()) {
            result(&e, "PC receives", out, code, true);
            if bypass {
                note("Game mode is bypassing remaps.", WARN);
            } else if mods.get() & 4 != 0 && out & 4 == 0 {
                note(
                    format!(
                        "{} is tapped before Alt is hidden.",
                        name(&e.config, e.config.settings.mask as u16)
                    ),
                    MUTED,
                );
            } else if out == mods.get() && code == key.get() {
                note("Unchanged", MUTED);
            }
        } else {
            note(
                "This device uses different rules. See its navigation remaps for the outputs.",
                MUTED,
            );
        }
    });
    card(w, PANEL, move || {
        heading("How modifiers are handled", false);
        let s = ui.with(|e| e.config.settings);
        choose(ui, Target::Mask, s.mask as u16);
        note(
            "Tap the mask key before hiding Alt to keep the Windows menu closed.",
            MUTED,
        );
        toggle("Hide removed modifiers until release", s.hide, move |v| {
            ui.with_mut(|s| s.edit(|c| c.settings.hide = v))
        });
        toggle(
            "Add new modifiers before removing old ones",
            s.add_first,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.add_first = v)),
        );
        let (hide, first) = ui.with(|s| {
            let b = &s.info().behaviour;
            (b.hide, b.add_first)
        });
        button(
            "Reset switches",
            false,
            (s.hide, s.add_first) != (hide, first),
            move || {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.settings.hide = hide;
                        c.settings.add_first = first
                    })
                })
            },
        );
    });
}

fn pad(ui: Ui, slot: Option<usize>) {
    let start = remember(|| None::<compost_ui::time::Instant>);
    let measured = remember(|| None::<u32>);
    let result = remember(String::new);
    let label = if slot.is_some() {
        "Press and hold"
    } else {
        "Tap once or twice"
    };
    let modifier = Modifier::new()
        .fill_max_width()
        .height(Dp(72.))
        .clickable(ClickableArgs {
            label: Some(label.into()),
            on_press: Some(
                (move |p: PointerEventContext| {
                    let previous = start.get();
                    start.set(Some(p.timestamp));
                    if slot.is_none() {
                        let elapsed =
                            previous.map(|t| p.timestamp.saturating_duration_since(t).as_millis());
                        let e = ui.get();
                        let s = e.config.settings;
                        let double = elapsed.is_some_and(|delta| delta < s.dance_ms as u128);
                        measured.set(if double {
                            elapsed.map(|ms| ms as u32)
                        } else {
                            Some(0)
                        });
                        if double {
                            start.set(None)
                        }
                        result.set(format!(
                            "{}   ·   {}",
                            if double { "Double tap" } else { "Single tap" },
                            name(&e.config, s.dance[usize::from(double)])
                        ));
                    }
                })
                .into(),
            ),
            on_release: Some(
                (move |p: PointerEventContext| {
                    if let (Some(i), Some(t)) = (slot, start.get()) {
                        let ms = p.timestamp.saturating_duration_since(t).as_millis();
                        measured.set(Some(ms.min(u32::MAX as u128) as u32));
                        let e = ui.get();
                        let s = e.config.settings;
                        let (tap, hold) = s.tap_hold[i];
                        let (op, code) = if ms >= s.hold_ms as u128 {
                            ("Hold", hold)
                        } else {
                            ("Tap", tap)
                        };
                        result.set(format!(
                            "{op}   ·   {ms} ms   ·   {}",
                            name(&e.config, code)
                        ));
                    }
                })
                .into(),
            ),
            ..Default::default()
        });
    surface()
        .style(fill(ACCENT))
        .modifier(modifier)
        .shape(rounded(24.))
        .content_alignment(Alignment::Center)
        .child(move || {
            weighted(
                if slot.is_some() {
                    "Press and hold the pad"
                } else {
                    "Tap here like the Pause key"
                },
                17.,
                DARK,
                600,
            )
        });
    let threshold = ui.with(|s| {
        if slot.is_some() {
            s.config.settings.hold_ms
        } else {
            s.config.settings.dance_ms
        }
    });
    let end = 1200.max(threshold + 250);
    let point = measured.get();
    row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(2.))
        .children(move || {
            for i in 0..32 {
                let marker = point
                    .is_some_and(|t| t.min(end - 1) * 32 / end == i || (slot.is_none() && i == 0));
                let colour = if marker {
                    TEAL
                } else if i * end < threshold * 32 {
                    ACCENT_BG
                } else {
                    CHIP
                };
                surface()
                    .modifier(Modifier::new().weight(1.).height(Dp(18.)))
                    .shape(rounded(3.))
                    .style(fill(colour));
            }
        });
    row()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            title("0", 12., MUTED);
            spacer().modifier(Modifier::new().weight(threshold as f32));
            weighted(format!("{threshold} ms"), 13., ACCENT, 600);
            spacer().modifier(Modifier::new().weight((end - threshold) as f32));
            title(format!("{:.2} s", end as f64 / 1000.), 12., MUTED);
        });
    let log = result.get();
    if log.is_empty() {
        note("Local preview only. No keystrokes are sent.", MUTED);
    } else {
        note(log, TEAL);
    }
}

fn assignments(config: &Config, code: u16) -> String {
    let mut keys = Vec::new();
    for (layer, bindings) in config.map.keys.iter().enumerate() {
        for k in KEYS {
            if bindings[k.index].code == code {
                keys.push(format!(
                    "{} ({})",
                    name(config, isycat::board::DEFAULT.keys[0][k.index].code),
                    keymap::layer(config.map.layers[layer].name)
                ));
            }
        }
    }
    if keys.is_empty() {
        "Assign this action in Keymap.".into()
    } else {
        format!("On {}", keys.join(", "))
    }
}

fn key_button(ui: Ui, target: Target, caption: &'static str, code: u16) {
    let text = ui.with(|s| name(&s.config, code));
    let label = ui.with(|s| s.target_label(target));
    surface()
        .modifier(Modifier::new().weight(1.).height(Dp(56.)))
        .shape(rounded(12.))
        .style(fill(HIGH))
        .accessibility_label(format!("{label}    {text}"))
        .on_click(move || ui.with_mut(|s| s.pick(target)))
        .content_alignment(Alignment::Center)
        .child(move || {
            let text = text.clone();
            column()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .item_spacing(Dp(3.))
                .children(move || {
                    title(caption, 12., MUTED);
                    weighted(&text, 15., ACCENT, 600);
                });
        });
}
pub(super) fn dance(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        heading("Pause tap dance", false);
        let s = ui.with(|s| s.config.settings);
        for (i, code) in s.dance.into_iter().enumerate() {
            row()
                .modifier(Modifier::new().fill_max_width())
                .item_spacing(Dp(12.))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    title(Target::Dance(i).label(), 14., MUTED);
                    key_button(ui, Target::Dance(i), "Sends", code);
                });
        }
        let e = ui.get();
        note(assignments(&e.config, 0x7e07), MUTED);
        let dance = &e.info().behaviour.dance;
        let b = dance.bounds;
        range(
            &dance.label,
            s.dance_ms,
            b.min,
            b.max,
            b.step,
            " ms",
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.dance_ms = v)),
        );
        note(
            "A second tap inside the window sends the second action immediately.",
            MUTED,
        );
        button("Reset window", false, s.dance_ms != b.default, move || {
            ui.with_mut(|s| s.edit(|c| c.settings.dance_ms = b.default))
        });
    });
}
pub(super) fn try_dance(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        weighted("Try it", 17., INK, 600);
        pad(ui, None);
    });
}
pub(super) fn holds(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        heading("Tap/Hold keys", false);
        let s = ui.with(|s| s.config.settings);
        for (i, (tap, hold)) in s.tap_hold.into_iter().enumerate() {
            row()
                .modifier(Modifier::new().fill_max_width())
                .item_spacing(Dp(8.))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    weighted(format!("TH{}", i + 1), 14., INK, 600);
                    key_button(ui, Target::Tap(i), "Tap", tap);
                    key_button(ui, Target::Hold(i), "Hold", hold)
                });
            note(
                ui.with(|s| assignments(&s.config, 0x7e0a + i as u16)),
                MUTED,
            );
        }
    });
}
pub(super) fn timing(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        heading("Timing", false);
        let s = ui.with(|s| s.config.settings);
        let e = ui.get();
        let hold = &e.info().behaviour.hold;
        let b = hold.bounds;
        let interrupt = e.info().behaviour.interrupt_hold;
        range(
            &hold.label,
            s.hold_ms,
            b.min,
            b.max,
            b.step,
            " ms",
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.hold_ms = v)),
        );
        toggle(
            "Hold when another key is pressed",
            s.interrupt_hold,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.interrupt_hold = v)),
        );
        button(
            "Reset hold timing",
            false,
            s.hold_ms != b.default || s.interrupt_hold != interrupt,
            move || {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.settings.hold_ms = b.default;
                        c.settings.interrupt_hold = interrupt;
                    })
                })
            },
        );
    });
    card(w, PANEL, move || {
        weighted("Try it", 17., INK, 600);
        let slot = remember(|| 0usize);
        segments(["TH1", "TH2", "TH3", "TH4"], slot.get(), move |i| {
            slot.set(i)
        });
        compost_ui::key(slot.get(), || pad(ui, Some(slot.get())));
    });
}
