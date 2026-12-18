use super::*;
use compost_foundation::modifier::{ClickableArgs, PointerEventContext};
use keymap::name;
mod behaviour;
mod lighting;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
use lighting::{colour_selector, set_colour};

fn segments<const N: usize>(
    labels: [&'static str; N],
    selected: usize,
    set: impl Fn(usize) + Send + Sync + 'static,
) {
    let set = std::sync::Arc::new(set);
    surface()
        .shape(rounded(22.))
        .style(fill(WELL))
        .child(move || {
            let set = set.clone();
            row()
                .modifier(Modifier::new().padding_all(Dp(4.)))
                .item_spacing(Dp(2.))
                .children(move || {
                    for (i, label) in labels.into_iter().enumerate() {
                        let active = i == selected;
                        let set = set.clone();
                        let interaction =
                            remember(compost_foundation::modifier::InteractionState::new);
                        let button = motion::indicator(
                            Modifier::new().height(Dp(34.)),
                            active,
                            interaction,
                            ACCENT,
                            WELL,
                            17.,
                        )
                        .clickable(ClickableArgs {
                            label: Some(label.into()),
                            interaction_state: Some(interaction),
                            on_click: (move || set(i)).into(),
                            ..Default::default()
                        });
                        row()
                            .modifier(button.padding_symmetric(Dp(12.), Dp(0.)))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || title(label, 14., if active { DARK } else { MUTED }));
                    }
                });
        });
}

pub fn toolbar(ui: Ui, page: Page, width: f64) {
    match page {
        Page::Behaviour => behaviour::toolbar(ui),
        Page::Lighting => lighting::toolbar(ui, width),
        _ => (),
    }
}

pub fn show(ui: Ui, page: Page, width: f64) {
    let pair = move |left: fn(Ui, f64), right: fn(Ui, f64)| {
        if width >= 986. {
            let w = ((width - 16.) * 5. / 12.).round();
            row().item_spacing(Dp(16.)).children(move || {
                column().item_spacing(Dp(16.)).children(move || left(ui, w));
                column()
                    .item_spacing(Dp(16.))
                    .children(move || right(ui, width - 16. - w));
            });
        } else {
            left(ui, width);
            right(ui, width);
        }
    };
    match page {
        Page::Behaviour => {
            let tab = ui.with(|s| s.behaviour);
            compost_ui::key(tab as usize, || match tab {
                1 => pair(behaviour::dance, behaviour::try_dance),
                2 => pair(behaviour::holds, behaviour::timing),
                _ => pair(behaviour::try_remaps, behaviour::remaps),
            });
        }
        Page::Typing => pair(texts, typing),
        Page::Lighting => pair(lighting::effects, lighting::indicators),
        Page::Game => pair(game, game_light),
        Page::Device => device::show(ui, width),
        Page::Update => files::firmware(ui, width),
        Page::Layout => files::layout::show(ui, width),
        Page::Macros => pair(macro_editor::timeline, macro_editor::actions),
        #[cfg(not(target_family = "wasm"))]
        Page::Ide => files::custom(ui, width, true),
        Page::Keymap => unreachable!(),
    }
}

fn choose(ui: Ui, t: Target, code: u16) {
    let label = ui.with(|s| name(&s.config, code));
    let title = ui.with(|s| s.target_label(t));
    chip(format!("{title}    {label}"), false, move || {
        ui.with_mut(|s| s.pick(t))
    });
}
fn texts(ui: Ui, w: f64) {
    use isycat::typing::Host;
    card(w, PANEL, move || {
        let e = ui.get();
        let free = e
            .config
            .texts
            .iter()
            .position(|t| t == &isycat::Text::EMPTY);
        wrap(move || {
            weighted("Your texts", 17., INK, 600);
            source_badge(None);
            button("+ New text", false, free.is_some(), move || {
                if let Some(i) = free {
                    ui.with_mut(|s| s.load_text(i));
                }
            });
        });
        let capacity = macro_editor::SHARED - e.config.macros.bytes().len();
        // Index bindings in layer and physical-key order once for all slots.
        let mut bindings = e.config.texts.each_ref().map(|_| Vec::new());
        for (layer, keys) in e.config.map.keys.iter().enumerate() {
            for k in KEYS {
                let slot = keys[k.index].code.wrapping_sub(0x7e10) as usize;
                let Some(locations) = bindings.get_mut(slot) else {
                    continue;
                };
                let key = name(&e.config, isycat::board::DEFAULT.keys[0][k.index].code);
                locations.push(if layer == 0 {
                    key
                } else {
                    format!("{} + {key}", keymap::layer(e.config.map.layers[layer].name))
                });
            }
        }
        for (i, (t, locations)) in e.config.texts.iter().zip(bindings).enumerate() {
            if *t == isycat::Text::EMPTY {
                continue;
            }
            let at = if locations.is_empty() {
                "Unassigned".to_owned()
            } else {
                locations.join(", ")
            };
            let caption = if t.shift().is_empty() || t.shift() == t.plain() {
                at
            } else {
                format!("Shift {} · {at}", t.shift())
            };
            let sample = t
                .plain()
                .chars()
                .take(6)
                .map(|ch| method_label(&e.config, e.config.timing.host.method(ch), ch))
                .collect::<std::sync::Arc<[_]>>();
            let plain = keymap::text_label(t, false);
            let selected = i == e.text_slot;
            surface()
                .modifier(Modifier::new().fill_max_width())
                .shape(rounded(12.))
                .style(fill(if selected { HIGH } else { WELL }))
                .accessibility_label(format!("Edit text {plain}"))
                .on_click(move || ui.with_mut(|s| s.load_text(i)))
                .child(move || {
                    let caption = caption.clone();
                    let sample = sample.clone();
                    let plain = plain.clone();
                    row()
                        .modifier(Modifier::new().fill_max_width().padding_all(Dp(8.)))
                        .item_spacing(Dp(10.))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            weighted(plain.chars().take(3).collect::<String>(), 24., INK, 600);
                            let caption = caption.clone();
                            let sample = sample.clone();
                            column()
                                .modifier(Modifier::new().weight(1.))
                                .item_spacing(Dp(4.))
                                .children(move || {
                                    if let [(label, ink)] = sample.as_ref() {
                                        badge(label, CHIP, *ink);
                                    } else {
                                        let sample = sample.clone();
                                        wrap(move || {
                                            for (label, ink) in sample.iter() {
                                                badge(label, CHIP, *ink);
                                            }
                                        });
                                    }
                                    note(caption.clone(), MUTED);
                                });
                            symbol(round::EDIT_SVG, MUTED, 20.);
                        });
                });
        }
        note(
            format!(
                "{} of {capacity} bytes used. Select a text to edit or assign it to any key.",
                e.config.text_bytes()
            ),
            MUTED,
        );
        weighted(
            format!("Edit text · slot {}", e.text_slot + 1),
            17.,
            INK,
            600,
        );
        compost_ui::key(e.epoch, || {
            text_input("Text", e.draft.clone(), true, move |v| {
                ui.with_mut(|s| s.draft = v)
            });
            text_input("With Shift (optional)", e.shift.clone(), true, move |v| {
                ui.with_mut(|s| s.shift = v)
            });
        });
        let k = name(&e.config, isycat::board::DEFAULT.keys[0][e.key].code);
        let links = e
            .config
            .map
            .keys
            .iter()
            .flatten()
            .filter(|b| b.code == 0x7e10 + e.text_slot as u16)
            .count();
        let usage = e.draft.len() + e.shift.len();
        let available = capacity - e.config.text_bytes()
            + e.config.texts[e.text_slot].plain().len()
            + e.config.texts[e.text_slot].shift().len();
        let fits = usage <= available && e.draft.len() <= 255 && e.shift.len() <= 255;
        if !fits {
            note(
                "Each field allows 255 bytes. Text slots and macros share storage.",
                WARN,
            )
        }
        note(
            format!("{usage} of {available} bytes available here   ·   {links} bindings"),
            MUTED,
        );
        let layer = keymap::layer(e.config.map.layers[e.layer].name);
        wrap(move || {
            button("Save text", false, fits && usage != 0, move || {
                ui.with_mut(|s| s.save_text(false))
            });
            button(
                format!("Assign to {k} · {layer}"),
                true,
                fits && usage != 0,
                move || ui.with_mut(|s| s.save_text(true)),
            );
            let e = ui.get();
            if e.config.texts[e.text_slot] != isycat::Text::EMPTY {
                chip(
                    if links == 0 {
                        "Clear slot"
                    } else {
                        "Clear slot and bindings"
                    },
                    false,
                    move || ui.with_mut(|s| s.clear_text()),
                );
            }
        });
    });
    card(w, PANEL, move || {
        let e = ui.get();
        let t = e.config.timing;
        let defaults = &e.info().defaults;
        let timing = defaults.timing;
        heading("How texts are typed", false);
        wrap(move || {
            for (host, label) in [
                (Host::Windows, "Windows"),
                (Host::Linux, "Linux"),
                (Host::Mac, "macOS"),
            ] {
                chip(label, t.host == host, move || {
                    ui.with_mut(|s| s.edit(|c| c.timing.host = host))
                });
            }
        });
        wrap(move || {
            let e = ui.get();
            badge("US keys", CHIP, INK);
            if t.host != Host::Windows {
                badge(
                    if t.host == Host::Linux {
                        "Ctrl+Shift+U"
                    } else {
                        "Option + UTF-16"
                    },
                    CHIP,
                    TEAL,
                );
                return;
            }
            for method in &e.info().defaults.methods {
                badge(
                    match method.as_str() {
                        "alt_code_cp1252" => "Alt + numpad (CP1252)",
                        "alt_x" => "Unicode Alt+X",
                        other => other,
                    },
                    CHIP,
                    TEAL,
                );
            }
        });
        match t.host {
            Host::Windows => note("Num Lock is restored after typing.", MUTED),
            Host::Linux => note(
                "Use a US layout and an input method that supports Ctrl+Shift+U, followed by hexadecimal digits and Enter.",
                MUTED,
            ),
            Host::Mac => note(
                "Select Unicode Hex Input as the macOS input source. Option stays held across both UTF-16 units for characters such as emoji.",
                MUTED,
            ),
        }
        range("Key delay", t.key_ms, 1, 100, 1, " ms", move |v, id| {
            ui.with_mut(|s| s.adjust(id, |c| c.timing.key_ms = v))
        });
        if t.host == Host::Windows {
            range(
                "Num Lock wait",
                t.confirm_ms,
                10,
                2500,
                10,
                " ms",
                move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.timing.confirm_ms = v)),
            );
            range(
                "Restore after",
                t.restore_ms,
                0,
                5000,
                10,
                " ms",
                move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.timing.restore_ms = v)),
            );
        }
        button("Reset host and timing", false, t != timing, move || {
            ui.with_mut(|s| s.edit(|c| c.timing = timing))
        });
    });
}
fn method_label(config: &Config, how: isycat::typing::Method, ch: char) -> (String, u32) {
    use isycat::typing::Method;
    match how {
        Method::Key(code) => (name(config, code), INK),
        Method::AltCode(n) => (format!("{ch}   Alt + 0{n:03}"), TEAL),
        Method::AltX(c) => (format!("{ch}   {:04X} Alt+X", c as u32), WARN),
        Method::LinuxUnicode(c) => (
            format!("{ch}   Ctrl+Shift+U  {:04X}  Enter", c as u32),
            TEAL,
        ),
        Method::MacUnicode(c) => {
            let hex = c
                .encode_utf16(&mut [0u16; 2])
                .iter()
                .map(|unit| format!("{unit:04X}"))
                .collect::<Vec<_>>()
                .join(" ");
            (format!("{ch}   Hold Option  {hex}"), TEAL)
        }
    }
}
fn typing(ui: Ui, w: f64) {
    use isycat::typing::Method;
    card(w, PANEL, move || {
        let e = ui.get();
        heading("Try any text", false);
        text_input("Preview text", e.trial.clone(), true, move |v| {
            ui.with_mut(|s| s.trial = v)
        });
        let mut warning = false;
        let timing = e.config.timing;
        let mut duration = 0u64;
        for ch in e.trial.chars() {
            let how = timing.host.method(ch);
            warning |= matches!(how, Method::AltX(_));
            duration += how.estimate_ms(timing.key_ms);
        }
        wrap(move || {
            let e = ui.get();
            for ch in e.trial.chars().take(48) {
                let (label, ink) = method_label(&e.config, timing.host.method(ch), ch);
                badge(label, CHIP, ink);
            }
            if e.trial.chars().count() > 48 {
                badge("…", CHIP, MUTED)
            }
        });
        note(
            format!(
                "About {} ms for {} characters, excluding lock changes",
                duration,
                e.trial.chars().count()
            ),
            MUTED,
        );
        if warning {
            note(
                "Alt+X requires an application that supports Unicode conversion.",
                WARN,
            )
        }
        button("Save as text", false, !e.trial.is_empty(), move || {
            ui.with_mut(Editor::save_trial)
        });
    });
    card(w, PANEL, move || {
        heading("Character packs", false);
        note(
            "Add missing letters as text actions. Removing a pack clears those letters and their bindings.",
            MUTED,
        );
        wrap(move || {
            for (label, a, b) in [
                ("Swedish", "åäö", "ÅÄÖ"),
                ("Danish & Norwegian", "æøå", "ÆØÅ"),
                ("German", "äöüß", "ÄÖÜẞ"),
                ("Spanish", "ñ¿¡áéíóú", "Ñ¿¡ÁÉÍÓÚ"),
                ("French", "éèàçêëôù", "ÉÈÀÇÊËÔÙ"),
                ("Symbols", "°€£©™±×", ""),
                ("Dashes & quotes", "—–…“”‘’", ""),
            ] {
                let added = ui.with(|s| {
                    a.chars().all(|ch| {
                        let mut bytes = [0; 4];
                        let needle: &str = ch.encode_utf8(&mut bytes);
                        s.config.texts.iter().any(|t| t.plain() == needle)
                    })
                });
                chip(
                    format!("{} {label}", if added { "−" } else { "+" }),
                    added,
                    move || {
                        ui.with_mut(|s| {
                            if added {
                                s.remove_pack(a)
                            } else {
                                s.pack(a, b)
                            }
                        })
                    },
                );
            }
        });
    });
    card(w, PANEL, move || {
        heading("AltGr", false);
        let e = ui.get();
        let s = e.config.settings;
        let assigned = name(&e.config, isycat::board::DEFAULT.keys[0][e.key].code);
        toggle("Enable text on AltGr", s.altgr_enabled, move |v| {
            ui.with_mut(|s| s.edit(|c| c.settings.altgr_enabled = v))
        });
        toggle(
            "Use plain Right Alt bindings for AltGr",
            s.plain_ralt,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.plain_ralt = v)),
        );
        toggle(
            format!(
                "Additional letter keys   {}",
                s.extra_keys
                    .iter()
                    .map(|&code| name(&e.config, code))
                    .collect::<Vec<_>>()
                    .join("   ")
            ),
            s.altgr_extra,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.altgr_extra = v)),
        );
        toggle("Send Right Alt when tapped alone", s.tap_ralt, move |v| {
            ui.with_mut(|s| s.edit(|c| c.settings.tap_ralt = v))
        });
        toggle(
            "Hold Right Alt on inherited keys",
            e.config.map.layers[1].fallback_mods & 64 != 0,
            move |v| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        let mask = &mut c.map.layers[1].fallback_mods;
                        if v { *mask |= 64 } else { *mask &= !64 }
                    })
                })
            },
        );
        wrap(move || {
            chip("Edit AltGr layer", false, move || {
                ui.with_mut(|s| {
                    s.layer = 1;
                    s.navigate(Page::Keymap)
                })
            });
            chip(
                format!("Assign AltGr to {assigned} on Base"),
                false,
                move || {
                    ui.with_mut(|s| {
                        s.layer = 0;
                        s.assign(0x5221);
                        s.navigate(Page::Keymap)
                    })
                },
            );
        });
    });
}

fn game(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let g = e.config.game;
        let game = &e.info().game;
        if game.items.is_empty() {
            note(
                "This keyboard does not advertise game mode settings.",
                MUTED,
            );
            return;
        }
        wrap(move || {
            weighted(ui.with(|s| s.info().game.name.clone()), 17., INK, 600);
            source_badge(None);
            badge("src/game_mode.rs", CHIP, MUTED);
        });
        for field in &game.items {
            let label = &field.label;
            if !field.visible(&e.config) {
                continue;
            }
            match (field.id.as_str(), field.kind.as_str()) {
                ("active", "toggle") if g.follow => {
                    let active = if e.connected {
                        g.active
                    } else {
                        e.locks & 1 != 0
                    };
                    if e.connected {
                        weighted(
                            if active {
                                "On · Num Lock"
                            } else {
                                "Off · Num Lock"
                            },
                            18.,
                            INK,
                            600,
                        );
                    } else {
                        toggle(if active { "On" } else { "Off" }, active, move |v| {
                            ui.with_mut(|s| s.locks = (s.locks & !1) | v as u8)
                        });
                    }
                    note(
                        "Live state, also available with Fn+G. Follows Num Lock.",
                        MUTED,
                    );
                }
                ("active", "toggle") if !g.follow => toggle(
                    if field.live {
                        format!("{label}   ·   Live")
                    } else {
                        label.clone()
                    },
                    g.active,
                    move |v| ui.with_mut(|s| s.edit(|c| c.game.active = v)),
                ),
                ("follow_num_lock", "toggle") => {
                    toggle(label, g.follow, move |v| {
                        ui.with_mut(|s| s.edit(|c| c.game.follow = v))
                    });
                    note(
                        "Your PC flips Num Lock when a fullscreen game starts.",
                        MUTED,
                    );
                }
                ("bypass", "toggle") => toggle(label, g.bypass, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.bypass = v))
                }),
                _ => {}
            }
        }
    });
}
fn game_light(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let game = &e.info().game;
        if !game.items.iter().any(|f| f.id == "led") {
            return;
        }
        let g = e.config.game;
        heading("F1 key", false);
        for field in &game.items {
            let label = &field.label;
            if !field.visible(&e.config) {
                continue;
            }
            let hsv = e.config.light.game.unwrap_or(e.info().defaults.game_colour);
            match (field.id.as_str(), field.kind.as_str()) {
                ("f1_swap", "toggle") => toggle(label, g.swap, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.swap = v))
                }),
                ("f1_target", "keycode") => {
                    note(label, MUTED);
                    choose(ui, Target::Game, g.target);
                }
                ("led", "toggle") => toggle(label, e.config.game.led, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.led = v))
                }),
                ("led_colour", "colour") => {
                    colour_selector(ui, 5, hsv);
                }
                ("led_brightness", "range")
                    if !game.items.iter().any(|f| {
                        f.id == "led_colour" && f.kind == "colour" && f.visible(&e.config)
                    }) =>
                {
                    let b = field.bounds;
                    range(
                        label,
                        hsv[2].into(),
                        b.min,
                        b.max,
                        b.step,
                        "",
                        move |v, id| set_colour(ui, 5, [hsv[0], hsv[1], v as u8], id),
                    );
                }
                _ => {}
            }
        }
        note(
            "Turn game mode on to see F1 light up on the board above.",
            MUTED,
        );
    });
}
