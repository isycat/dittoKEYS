use super::*;
use compost_foundation::modifier::PointerEventContext;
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

fn chord(value: &str, sent: Option<&str>) {
    for (i, key) in value.split('+').enumerate() {
        if i != 0 {
            text("+").style(Ditto::types().small).color(quiet());
        }
        let released = matches!(key, "Ctrl" | "Alt" | "Shift" | "Gui")
            && sent.is_some_and(|s| !s.split('+').any(|p| p == key));
        keycaps(vec![key.to_owned()]).refused(released);
    }
}
fn result(e: &Editor, caption: &'static str, mods: u8, key: u16) {
    let label = name(&e.config, key | ((mods as u16) << 8));
    property_row(caption, move || {
        let label = label.clone();
        wrap(move || chord(&label, None));
    });
}
pub(super) fn toolbar(ui: Ui) {
    view_switch(
        vec![
            Choice::new(0, "Navigation remaps"),
            Choice::new(1, "Pause tap dance"),
            Choice::new(2, "Tap/Hold keys"),
        ],
        ui.with(|s| s.behaviour),
        move |i: u8| ui.with_mut(|s| s.behaviour = i),
    );
}

pub(super) fn remaps(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let s = e.config.settings;
        let defaults = &e.info().behaviour;
        for (id, label) in e.info().remaps.iter().enumerate() {
            let bit = 1 << id;
            switch_row(label, s.groups & bit != 0, move |v| {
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
            let on = s.groups & bit != 0;
            let rules = defaults.rules[id]
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            // The pairs of a rule share a row where they fit.
            flow_row()
                .modifier(wide())
                .item_spacing(Dp(2. * GAP_L))
                .line_spacing(Dp(GAP_S))
                .children(move || {
                    for rule in &rules {
                        let pair = rule.split_once(" → ").filter(|_| on);
                        let Some((from, to)) = pair else {
                            note(rule);
                            continue;
                        };
                        let (to, except) = to.split_once("   ·   ").unwrap_or((to, ""));
                        let (from, to, except) =
                            (from.to_owned(), to.to_owned(), except.to_owned());
                        line_of(GAP_S, move || {
                            chord(&from, Some(&to));
                            text("→").color(quiet());
                            chord(&to, None);
                            if !except.is_empty() {
                                text(except.clone())
                                    .style(Ditto::types().caption)
                                    .color(quiet());
                            }
                        });
                    }
                });
        }
        let groups = defaults.groups;
        note("Crossed-out modifiers are released before the new key is sent.");
        button("Reset remaps", move || {
            ui.with_mut(|s| s.edit(|c| c.settings.groups = groups))
        })
        .enabled(s.groups != groups);
    })
    .title("Navigation remaps")
    .modifier(Modifier::new().width(Dp(w)));
}
pub(super) fn try_remaps(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let mods = remember(|| 1u8);
        let key = remember(|| 75u16);
        titled("Try it", || {
            text("Select modifiers, then a key.")
                .style(Ditto::types().caption)
                .color(quiet());
        });
        wrap(move || {
            for (i, label) in ["Ctrl", "Shift", "Alt", "Win"].into_iter().enumerate() {
                let mask = 1 << i;
                chip(label, mods.get() & mask != 0, move |_| {
                    mods.set(mods.get() ^ mask)
                });
            }
        });
        wrap(move || {
            for code in [75, 78, 74, 77, 80, 79] {
                chip(
                    ui.with(|s| name(&s.config, code)),
                    key.get() == code,
                    move |_| key.set(code),
                );
            }
        });
        result(&e, "You press", mods.get(), key.get());
        if let Some((out, code, bypass)) = preview(&e, mods.get(), key.get()) {
            result(&e, "PC receives", out, code);
            if bypass {
                warn("Game mode is bypassing remaps.");
            } else if mods.get() & 4 != 0 && out & 4 == 0 {
                note(format!(
                    "{} is tapped before Alt is hidden.",
                    name(&e.config, e.config.settings.mask as u16)
                ));
            } else if out == mods.get() && code == key.get() {
                note("Unchanged");
            }
        } else {
            note("This device uses different rules. See its navigation remaps for the outputs.");
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
    card(move || {
        let s = ui.with(|e| e.config.settings);
        choose(ui, "Alt mask key", Target::Mask, s.mask as u16);
        note("Tap the mask key before hiding Alt to keep the Windows menu closed.");
        switch_row("Hide removed modifiers until release", s.hide, move |v| {
            ui.with_mut(|s| s.edit(|c| c.settings.hide = v))
        });
        switch_row(
            "Add new modifiers before removing old ones",
            s.add_first,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.add_first = v)),
        );
        let (hide, first) = ui.with(|s| {
            let b = &s.info().behaviour;
            (b.hide, b.add_first)
        });
        button("Reset switches", move || {
            ui.with_mut(|s| {
                s.edit(|c| {
                    c.settings.hide = hide;
                    c.settings.add_first = first
                })
            })
        })
        .enabled((s.hide, s.add_first) != (hide, first));
    })
    .title("How modifiers are handled")
    .modifier(Modifier::new().width(Dp(w)));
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
    press_pad(
        label,
        if slot.is_some() {
            "Press and hold the pad"
        } else {
            "Tap here like the Pause key"
        },
        PadEvents {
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
        },
    );
    let threshold = ui.with(|s| {
        if slot.is_some() {
            s.config.settings.hold_ms
        } else {
            s.config.settings.dance_ms
        }
    });
    let end = 1200.max(threshold + 250);
    let point = measured.get();
    const CELLS: u32 = 32;
    ruler(
        (0..CELLS)
            .map(|i| {
                let marker = point.is_some_and(|t| {
                    t.min(end - 1) * CELLS / end == i || (slot.is_none() && i == 0)
                });
                if marker {
                    TEAL
                } else if i * end < threshold * CELLS {
                    ACCENT_BG
                } else {
                    PIECE
                }
            })
            .collect(),
        threshold as f32 / end as f32,
        format!("{threshold} ms"),
        format!("{:.2} s", end as f64 / 1000.),
    );
    let log = result.get();
    if log.is_empty() {
        note("Local preview only. No keystrokes are sent.");
    } else {
        note(log);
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

pub(super) fn dance(ui: Ui, w: f64) {
    // The window's name is the board's own and longer than the page's others.
    property_rows(move || dance_card(ui, w)).names(LabelColumn::remember(Dp(NAMES_LONGEST)));
}
fn dance_card(ui: Ui, w: f64) {
    card(move || {
        let s = ui.with(|s| s.config.settings);
        for (i, code) in s.dance.into_iter().enumerate() {
            choose(ui, ["Tap once", "Tap twice"][i], Target::Dance(i), code);
        }
        let e = ui.get();
        note(assignments(&e.config, 0x7e07));
        let dance = &e.info().behaviour.dance;
        let b = dance.bounds;
        amount(
            &dance.label,
            s.dance_ms,
            b.min,
            b.max,
            b.step,
            Some(Measure::MILLISECONDS),
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.dance_ms = v)),
        );
        note("A second tap inside the window sends the second action immediately.");
        button("Reset window", move || {
            ui.with_mut(|s| s.edit(|c| c.settings.dance_ms = b.default))
        })
        .enabled(s.dance_ms != b.default);
    })
    .title("Pause tap dance")
    .modifier(Modifier::new().width(Dp(w)));
}
pub(super) fn try_dance(ui: Ui, w: f64) {
    card(move || {
        pad(ui, None);
    })
    .title("Try it")
    .modifier(Modifier::new().width(Dp(w)));
}
pub(super) fn holds(ui: Ui, w: f64) {
    card(move || {
        let s = ui.with(|s| s.config.settings);
        for (i, (tap, hold)) in s.tap_hold.into_iter().enumerate() {
            let used = ui.with(|s| assignments(&s.config, 0x7e0a + i as u16));
            section(format!("TH{}", i + 1), move || {
                choose(ui, "Tap", Target::Tap(i), tap);
                choose(ui, "Hold", Target::Hold(i), hold);
                note(used.clone());
            });
        }
    })
    .title("Tap/Hold keys")
    .modifier(Modifier::new().width(Dp(w)));
}
pub(super) fn timing(ui: Ui, w: f64) {
    card(move || {
        let s = ui.with(|s| s.config.settings);
        let e = ui.get();
        let hold = &e.info().behaviour.hold;
        let b = hold.bounds;
        let interrupt = e.info().behaviour.interrupt_hold;
        amount(
            &hold.label,
            s.hold_ms,
            b.min,
            b.max,
            b.step,
            Some(Measure::MILLISECONDS),
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.hold_ms = v)),
        );
        switch_row(
            "Hold when another key is pressed",
            s.interrupt_hold,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.interrupt_hold = v)),
        );
        button("Reset hold timing", move || {
            ui.with_mut(|s| {
                s.edit(|c| {
                    c.settings.hold_ms = b.default;
                    c.settings.interrupt_hold = interrupt;
                })
            })
        })
        .enabled(s.hold_ms != b.default || s.interrupt_hold != interrupt);
    })
    .title("Timing")
    .modifier(Modifier::new().width(Dp(w)));
    card(move || {
        let slot = remember(|| 0usize);
        titled("Try it", move || {
            segmented_choice(
                (0..4)
                    .map(|i| Choice::new(i, format!("TH{}", i + 1)))
                    .collect(),
                slot.get(),
                move |i: usize| slot.set(i),
            );
        });
        compost_ui::key(slot.get(), || pad(ui, Some(slot.get())));
    })
    .modifier(Modifier::new().width(Dp(w)));
}
