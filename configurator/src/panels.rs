use super::*;
use compost_foundation::modifier::{ClickableArgs, PointerEventContext};
use keymap::name;

pub fn show(ui: Ui, page: Page, width: f64) {
    let pair = move |left: fn(Ui, f64), right: fn(Ui, f64)| {
        if width >= 860. {
            let w = (width - 14.) / 2.;
            row().item_spacing(Dp(14.)).children(move || {
                column().item_spacing(Dp(14.)).children(move || left(ui, w));
                column()
                    .item_spacing(Dp(14.))
                    .children(move || right(ui, w));
            });
        } else {
            left(ui, width);
            right(ui, width);
        }
    };
    match page {
        Page::Behaviour => pair(remaps, taps),
        Page::Typing => pair(texts, typing),
        Page::Lighting => pair(effects, colours),
        Page::Game => pair(game, game_light),
        Page::Device => pair(device, usb),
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
fn remaps(ui: Ui, w: f64) {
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
            note(
                &defaults.rules[id],
                if s.groups & bit != 0 { TEAL } else { MUTED },
            );
        }
        let groups = defaults.groups;
        button("Reset remaps", false, s.groups != groups, move || {
            ui.with_mut(|s| s.edit(|c| c.settings.groups = groups))
        });
    });
    card(w, PANEL, move || {
        heading("Modifier handling", false);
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
    let result = remember(String::new);
    let label = if slot.is_some() {
        "Press and hold"
    } else {
        "Tap once or twice"
    };
    let modifier = Modifier::new()
        .fill_max_width()
        .height(Dp(52.))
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
        .style(fill(ACCENT_BG))
        .modifier(modifier)
        .shape(rounded(15.))
        .content_alignment(Alignment::Center)
        .child(move || {
            let s = result.get();
            title(
                if s.is_empty() { label.to_string() } else { s },
                14.,
                ACCENT,
            );
        });
}
fn taps(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        heading("Tap dance", false);
        let s = ui.with(|s| s.config.settings);
        wrap(move || {
            for (i, code) in s.dance.into_iter().enumerate() {
                choose(ui, Target::Dance(i), code)
            }
        });
        let e = ui.get();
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
        pad(ui, None);
        button("Reset window", false, s.dance_ms != b.default, move || {
            ui.with_mut(|s| s.edit(|c| c.settings.dance_ms = b.default))
        });
    });
    card(w, PANEL, move || {
        heading("Tap or hold", false);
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
        for (i, (tap, hold)) in s.tap_hold.into_iter().enumerate() {
            wrap(move || {
                choose(ui, Target::Tap(i), tap);
                choose(ui, Target::Hold(i), hold)
            });
            pad(ui, Some(i));
        }
        note(
            "Test pads show the action locally. No keystrokes are sent.",
            MUTED,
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
}
fn texts(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        heading("Type text", false);
        let capacity = macro_editor::SHARED - e.config.macros.bytes().len();
        note(
            format!(
                "{} of {capacity} bytes used   ·   Select a slot to edit",
                e.config.text_bytes()
            ),
            MUTED,
        );
        wrap(move || {
            let e = ui.get();
            for (i, t) in e.config.texts.iter().enumerate() {
                let s = if t == &isycat::Text::EMPTY {
                    format!("+ {}", i + 1)
                } else {
                    format!("{}   {}", i + 1, keymap::text_label(t, false))
                };
                chip(s, i == e.text_slot, move || ui.with_mut(|s| s.load_text(i)));
            }
        });
        title(format!("Slot {}", e.text_slot + 1), 16., INK);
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
                ("Spanish", "ñ¿¡", "Ñ¿¡"),
                ("Punctuation", "—–…“”", "—–…“”"),
            ] {
                let added = ui.with(|s| {
                    a.chars()
                        .all(|ch| s.config.texts.iter().any(|t| t.plain() == ch.to_string()))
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
}
fn typing(ui: Ui, w: f64) {
    use isycat::typing::{Host, Method};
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
                let (label, ink) = match timing.host.method(ch) {
                    Method::Key(code) => (name(&e.config, code), INK),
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
                };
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
        let e = ui.get();
        let t = e.config.timing;
        let defaults = &e.info().defaults;
        let timing = defaults.timing;
        heading("Host system", false);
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
        heading(&game.name, false);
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
                    badge(
                        format!(
                            "{}   ·   {}",
                            if active { "On" } else { "Off" },
                            if e.connected {
                                "Live · Num Lock"
                            } else {
                                "Num Lock preview"
                            }
                        ),
                        CHIP,
                        if active { TEAL } else { MUTED },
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
                ("follow_num_lock", "toggle") => toggle(label, g.follow, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.follow = v))
                }),
                ("bypass", "toggle") => toggle(label, g.bypass, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.bypass = v))
                }),
                ("f1_swap", "toggle") => toggle(label, g.swap, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.swap = v))
                }),
                ("f1_target", "keycode") => {
                    note(label, MUTED);
                    choose(ui, Target::Game, g.target);
                }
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
        heading("F1 indicator", false);
        for field in &game.items {
            let label = &field.label;
            if !field.visible(&e.config) {
                continue;
            }
            let hsv = e.config.light.game.unwrap_or(e.info().defaults.game_colour);
            match (field.id.as_str(), field.kind.as_str()) {
                ("led", "toggle") => toggle(label, e.config.game.led, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.game.led = v))
                }),
                ("led_colour", "colour") => {
                    note(label, MUTED);
                    colour_sliders(ui, 5, hsv);
                }
                ("led_brightness", "range") => {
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
    });
}

fn usb(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let d = e.info();
        group_title(
            if d.usb.name.is_empty() {
                "USB and scanning".into()
            } else {
                format!("{} and scanning", d.usb.name)
            },
            Some(&d.id),
        );
        toggle("N-key rollover", e.config.nkro, move |v| {
            ui.with_mut(|s| s.edit(|c| c.nkro = v))
        });
        for field in &d.usb.items {
            if !field.visible(&e.config) {
                continue;
            }
            match (field.id.as_str(), field.kind.as_str()) {
                ("power_limit", "toggle") => toggle(&field.label, e.config.power_limit, move |v| {
                    ui.with_mut(|s| s.edit(|c| c.power_limit = v))
                }),
                ("extra_port", "choice") => {
                    note(&field.label, INK);
                    let options = field.options.clone();
                    let selected = e.config.extra_port;
                    wrap(move || {
                        for item in &options {
                            let (name, value) = match item.as_str() {
                                "auto" => ("Auto", false),
                                "always_on" => ("Always on", true),
                                _ => continue,
                            };
                            chip(name, selected == value, move || {
                                ui.with_mut(|s| s.edit(|c| c.extra_port = value))
                            });
                        }
                    });
                }
                _ => {}
            }
        }
        range(
            "Debounce",
            e.config.settings.debounce,
            0,
            100,
            1,
            " ms",
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.debounce = v)),
        );
    });
    files::firmware(ui, w);
}
fn device(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let d = e.info();
        group_title("Device", Some(&d.id));
        title(&d.name, 24., INK);
        note(
            if e.connected && e.device.is_some() {
                "Reported by the keyboard"
            } else if e.device.is_some() {
                "Offline · Description from the last successful keyboard read"
            } else {
                "Offline preview of built-in settings"
            },
            TEAL,
        );
        note(
            format!(
                "{} keys   ·   {} × {} matrix   ·   {} LEDs   ·   {} layers",
                d.keys, d.rows, d.cols, d.led_count, d.layer_count
            ),
            MUTED,
        );
        note(
            [d.chip.as_str(), d.leds.as_str(), d.hub.as_str()]
                .into_iter()
                .filter(|v| !v.is_empty())
                .collect::<Vec<_>>()
                .join("   ·   ")
                .to_uppercase(),
            TEAL,
        );
        note(format!("{}   ·   {}", d.manufacturer, d.product), INK);
        note(
            format!("USB {:04X}:{:04X}   ·   {}", d.vid, d.pid, d.release),
            MUTED,
        );
        if !d.bootloader.is_empty() {
            note(format!("Bootloader   {}", d.bootloader), MUTED)
        }
        if e.connected {
            let t = e.telemetry;
            if e.voltage > 0 {
                title(format!("VBUS   {} mV", e.voltage), 16., INK)
            }
            if t.adc > 0 {
                note(format!("VBUS sensor   {} ADC counts", t.adc), TEAL)
            } else if e.voltage == 0 {
                note("VBUS reading unavailable", MUTED)
            }
            wrap(move || {
                badge(
                    if t.extra {
                        "Extra port on"
                    } else {
                        "Extra port off"
                    },
                    CHIP,
                    INK,
                );
                badge(if t.debug { "Debug on" } else { "Debug off" }, CHIP, MUTED);
                if t.limited {
                    badge("Current reduced", CHIP, WARN);
                }
                if t.recovering {
                    badge("LEDs paused for power recovery", CHIP, WARN);
                }
            });
            if t.read_only {
                note(
                    "Storage is read-only. Apply is unavailable. You can export your edits as a profile.",
                    WARN,
                );
            }
            if t.save_failed {
                note("Saving to keyboard storage failed.", WARN);
            }
            if t.pending {
                note("Waiting for the keyboard to save. Keep it connected.", WARN);
            }
        }
        if !e.connected {
            note(
                "Connect to native firmware to read settings. VIA-only builds use the VIA configurator.",
                MUTED,
            );
        }
    });
    files::profile(ui, w);
    card(w, PANEL, move || {
        let e = ui.get();
        group_title("VBUS calibration", Some(&e.info().id));
        let reference = e.config.vbus_at_5v;
        if reference == 0 {
            note(
                "No reference set. The keyboard can report raw ADC counts.",
                MUTED,
            );
        } else {
            note(
                format!("Editor reference   {reference} counts at 5.000 V"),
                TEAL,
            );
        }
        note(
            "Use the ADC count observed on this keyboard at a measured 5.000 V. Leave this blank without a measured reference. Profiles retain this value.",
            MUTED,
        );
        field(
            "Reference count (2200–4095)",
            e.calibration.clone(),
            move |v| ui.with_mut(|s| s.calibration = v),
        );
        let value = e
            .calibration
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|n| (2200..=4095).contains(n));
        if value.is_none() && !e.calibration.trim().is_empty() {
            note("Enter a whole number from 2200 to 4095.", WARN);
        }
        wrap(move || {
            button(
                "Set reference",
                true,
                value.is_some_and(|v| v != reference) && !e.busy,
                move || {
                    if let Some(v) = value {
                        ui.with_mut(|s| s.edit(|c| c.vbus_at_5v = v));
                    }
                },
            );
            button(
                "Clear reference",
                false,
                reference != 0 && !e.busy,
                move || ui.with_mut(|s| s.edit(|c| c.vbus_at_5v = 0)),
            );
        });
    });
    files::custom(ui, w, false);
}

fn effects(ui: Ui, w: f64) {
    use isycat::lighting::{EFFECTS, ZONES};
    card(w, PANEL, move || {
        group_title("Effects", Some(&ui.with(|s| s.info().id.clone())));
        let light = ui.with(|s| s.config.light);
        wrap(move || {
            for (i, z) in ZONES.into_iter().enumerate() {
                chip(z, i == light.zone as usize, move || {
                    ui.with_mut(|s| s.edit(|c| c.light.zone = i as u8))
                })
            }
        });
        wrap(move || {
            for (i, label) in EFFECTS.into_iter().enumerate() {
                let active = light.effect == i as u8;
                surface()
                    .modifier(size(116., 64.))
                    .style(fill(if active { ACCENT_BG } else { CHIP }))
                    .shape(rounded(14.))
                    .content_alignment(Alignment::Center)
                    .accessibility_label(label)
                    .on_click(move || ui.with_mut(|s| s.edit(|c| c.light.effect = i as u8)))
                    .child(move || {
                        column()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(6.))
                            .children(move || {
                                row().item_spacing(Dp(2.)).children(move || {
                                    let mut l = light;
                                    l.effect = i as u8;
                                    l.zone = 0;
                                    for j in 0..10 {
                                        let mut led = LEDS[0];
                                        led.key = Some(0);
                                        led.x = 25 * j;
                                        led.y = 8 * j;
                                        let hit = isycat::lighting::Hit {
                                            at: 0,
                                            x: 100,
                                            y: 32,
                                        };
                                        let rgb =
                                            keymap::rgb(l.pixel(led, 130, Some(hit), None, None));
                                        surface()
                                            .modifier(size(7., 11.))
                                            .style(fill(rgb))
                                            .shape(rounded(2.));
                                    }
                                });
                                title(label, 14., if active { ACCENT } else { INK });
                            });
                    });
            }
        });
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
fn set_colour(ui: Ui, which: usize, hsv: [u8; 3], id: std::sync::Arc<()>) {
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
fn colour_sliders(ui: Ui, which: usize, hsv: [u8; 3]) {
    surface()
        .modifier(Modifier::new().fill_max_width().height(Dp(8.)))
        .style(fill(keymap::rgb(isycat::lighting::rgb(hsv))))
        .shape(rounded(4.));
    for (i, label) in ["Hue", "Saturation", "Brightness"].into_iter().enumerate() {
        // The game brightness range has independent visibility and bounds.
        if which == 5 && i == 2 {
            continue;
        }
        range(label, hsv[i].into(), 0, 255, 1, "", move |v, id| {
            let mut next = hsv;
            next[i] = v as u8;
            set_colour(ui, which, next, id);
        });
    }
}
fn colours(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        heading("Paint keys", false);
        toggle(
            &e.info().defaults.paint_label,
            e.config.light.show_paint,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.show_paint = v)),
        );
        wrap(move || {
            let e = ui.get();
            for (i, hsv) in e.config.palette.into_iter().enumerate() {
                surface()
                    .modifier(size(30., 30.))
                    .style(fill(keymap::rgb(isycat::lighting::rgb(hsv))))
                    .shape(rounded(if e.slot == Some(i) { 6. } else { 15. }))
                    .accessibility_label(format!("Colour {}", i + 1))
                    .on_click(move || {
                        ui.with_mut(|s| {
                            s.painting = true;
                            s.slot = Some(i);
                            s.brush = Some(hsv)
                        })
                    });
            }
        });
        wrap(move || {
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
                ui.with_mut(|s| s.painting = false)
            });
            chip("Fill", false, move || ui.with_mut(|s| s.paint(None)));
            chip("Reset palette", false, move || {
                ui.with_mut(Editor::reset_palette)
            });
            chip("Clear all", false, move || {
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
    });
    card(w, PANEL, move || {
        let e = ui.get();
        group_title("Lock indicators", Some(&e.info().id));
        let l = e.config.light;
        toggle(
            "Keep indicators visible when lighting is off",
            l.indicators_over_off,
            move |v| ui.with_mut(|s| s.edit(|c| c.light.indicators_over_off = v)),
        );
        for (i, indicator) in e.info().defaults.locks.iter().enumerate() {
            let which = i + 3;
            let col = [l.caps, l.scroll][i];
            let default_colour = indicator.colour;
            if indicator.personal {
                badge("isycat defaults", ACCENT_BG, ACCENT);
            }
            toggle(&indicator.label, col.is_some(), move |v| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        if which == 3 {
                            c.light.caps = v.then_some(default_colour)
                        } else {
                            c.light.scroll = v.then_some(c.scroll_hsv)
                        }
                    })
                })
            });
            if let Some(hsv) = col {
                colour_sliders(ui, which, hsv)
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
        }
        if !e.connected {
            title("Offline lock preview", 14., MUTED);
            wrap(move || {
                for (bit, label) in [(1, "Num"), (2, "Caps"), (4, "Mic muted")] {
                    chip(label, e.locks & bit != 0, move || {
                        ui.with_mut(|s| {
                            if !s.connected {
                                s.locks ^= bit
                            }
                        })
                    });
                }
            });
        }
    });
}
