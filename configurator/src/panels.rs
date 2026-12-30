use super::*;
use keymap::name;
mod behaviour;
mod lighting;
pub use lighting::underglow;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
use lighting::{colour_selector, set_colour};

fn part(ui: Ui, draw: fn(Ui, f64)) -> Part {
    std::rc::Rc::new(move |w| draw(ui, w))
}
pub fn toolbar(ui: Ui, page: Page, width: f64) {
    match page {
        Page::Behaviour => behaviour::toolbar(ui),
        Page::Lighting => lighting::toolbar(ui, width),
        _ => (),
    }
}
pub fn paint_tools(ui: Ui) {
    lighting::tools(ui)
}

pub fn show(ui: Ui, page: Page, width: f64) {
    let pair = move |shares: [f64; 2], left: Vec<fn(Ui, f64)>, right: Vec<fn(Ui, f64)>| {
        let stack = move |cards: Vec<fn(Ui, f64)>| -> Part {
            std::rc::Rc::new(move |w| {
                for card in &cards {
                    card(ui, w)
                }
            })
        };
        beside(
            width,
            TWO_COLUMNS,
            vec![(shares[0], stack(left)), (shares[1], stack(right))],
        );
    };
    match page {
        Page::Behaviour => {
            let tab = ui.with(|s| s.behaviour);
            compost_ui::key(tab as usize, || match tab {
                1 => pair(
                    [560., 770.],
                    vec![behaviour::dance],
                    vec![behaviour::try_dance],
                ),
                2 => pair(
                    [620., 710.],
                    vec![behaviour::holds],
                    vec![behaviour::timing],
                ),
                _ => pair(
                    [520., 810.],
                    vec![behaviour::try_remaps],
                    vec![behaviour::remaps],
                ),
            });
        }
        Page::Typing if width >= THREE_COLUMNS => beside(
            width,
            THREE_COLUMNS,
            vec![
                (480., part(ui, texts)),
                (440., part(ui, host_and_trial)),
                (400., part(ui, typing)),
            ],
        ),
        Page::Typing => pair([1., 1.], vec![texts], vec![host_and_trial, typing]),
        Page::Lighting => lighting::show(ui, width),
        Page::Game => pair([1., 1.], vec![game], vec![game_light]),
        Page::Device => device::show(ui, width),
        Page::Update => files::firmware(ui, width),
        Page::Layout => files::layout::show(ui, width),
        Page::Macros => {
            page_header(
                vec![
                    Crumb::new("Device", move || ui.with_mut(|s| s.navigate(Page::Device))),
                    Crumb::new("Macros", || {}),
                ],
                || {},
            );
            ditto::looking(
                ui.with(|s| s.sequence.has_selection()),
                move || {
                    ui.with_mut(Editor::cancel_selection);
                },
                move || {
                    pair(
                        [770., 560.],
                        vec![macro_editor::timeline],
                        vec![macro_editor::actions],
                    )
                },
            )
            .modifier(list_keys(ui));
        }
        #[cfg(not(target_family = "wasm"))]
        Page::Ide => files::custom(ui, width, true),
        Page::Keymap => unreachable!(),
    }
}

/// The field that shows what a target sends and opens the picker for it.
pub fn choose(ui: Ui, label: impl Into<String>, target: Target, code: u16) {
    let defaults = isycat::SETTINGS;
    let default = match target {
        Target::Mask => defaults.mask.into(),
        Target::Tap(i) => defaults.tap_hold[i].0,
        Target::Hold(i) => defaults.tap_hold[i].1,
        Target::Dance(i) => defaults.dance[i],
        Target::Game => isycat::GAME.target,
        Target::Key | Target::Macro => unreachable!(),
    };
    let changed = (code != default).then(|| ui.with(|s| name(&s.config, default)));
    let set = move |v| ui.with_mut(|s| s.set_binding(target, v));
    property_row(label, move || {
        let (value, title) = ui.with(|s| (name(&s.config, code), s.target_label(target)));
        key_field(
            (code != 0).then_some(value),
            is_key(code),
            title,
            move || ui.with_mut(|s| s.pick(target)),
        );
    })
    .changed_optional(changed)
    .on_back(move || set(default))
    .menu(move || {
        setting_menu(
            code,
            Some(default),
            format!("0x{code:04X}"),
            move |s| {
                let key = u16::from_str_radix(s.strip_prefix("0x")?, 16).ok()?;
                target.accepts(key).then_some(key)
            },
            set,
        )
    })
    .tip_optional((target == Target::Mask).then(|| {
        "The keyboard taps this key before hiding Alt to keep the Windows menu closed.".to_owned()
    }));
}
fn text_changed(e: &Editor) -> bool {
    let saved = &e.config.texts[e.text_slot];
    saved.plain() != e.draft || saved.shift() != e.shift
}

fn texts(ui: Ui, w: f64) {
    ditto::looking(
        ui.with(|s| s.text_selected),
        move || {
            ui.with_mut(Editor::cancel_selection);
        },
        move || text_card(ui, w),
    )
    .modifier(list_keys(ui));
}
fn list_keys(ui: Ui) -> Modifier {
    use compost_ui::winit::keyboard::NamedKey;
    Modifier::new().on_key_event(move |key| {
        if key.is_key_down()
            && let Some(direction @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) = key.named()
        {
            ui.with_mut(|s| s.move_selection(direction == NamedKey::ArrowDown))
        } else {
            false
        }
    })
}
fn select_text(ui: Ui, index: usize) {
    ui.with_mut(|s| {
        if s.text_slot == index {
            s.text_selected = true;
        } else {
            s.load_text(index);
        }
    });
}
fn text_card(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let free = e
            .config
            .texts
            .iter()
            .position(|t| t == &isycat::Text::EMPTY);
        titled("Your texts", move || {
            source_badge(None);
            button("New text", move || {
                if let Some(i) = free {
                    ui.with_mut(|s| s.load_text(i));
                }
            })
            .icon(DittoIcons::ADD)
            .enabled(free.is_some());
        });
        let capacity = e.config.text_capacity();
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
                    Said::default().keys([key])
                } else {
                    let layer = keymap::layer(e.config.map.layers[layer].name);
                    Said::default().keys([layer.to_owned(), key])
                });
            }
        }
        let saved = e
            .config
            .texts
            .iter()
            .zip(bindings)
            .enumerate()
            .filter(|(_, (t, _))| **t != isycat::Text::EMPTY)
            .map(|(i, (t, locations))| {
                let picked = e.text_selected && e.text_slot == i;
                saved_text(&e, i, t, locations, picked)
            })
            .collect::<Vec<_>>();
        let picked = if e.text_selected {
            Shared::Same(e.text_slot)
        } else {
            Shared::Mixed
        };
        item_list(saved, picked, move |i: Option<usize>| {
            if let Some(i) = i {
                select_text(ui, i);
            } else {
                ui.with_mut(Editor::cancel_selection);
            }
        })
        .menu(move |i: usize| {
            select_text(ui, i);
            let e = ui.get();
            let k = name(&e.config, isycat::board::DEFAULT.keys[0][e.key].code);
            let layer = keymap::layer(e.config.map.layers[e.layer].name);
            vec![
                MenuItem::new(format!("Assign to {k} · {layer}"), move || {
                    ui.with_mut(|s| s.save_text(true));
                })
                .enabled(!e.busy && !e.files.loader_running() && !text_changed(&e))
                .into(),
            ]
        })
        .one_column(true)
        .modifier(wide());
        note(format!(
            "{} of {capacity} bytes used. Select a text to edit or assign it to any key.",
            e.config.text_bytes()
        ));
        if e.text_selected {
            column()
                .modifier(ditto::looked_at(wide()))
                .item_spacing(Dp(GAP))
                .children(move || text_details(ui));
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
}
fn text_details(ui: Ui) {
    let e = ui.get();
    let capacity = e.config.text_capacity();
    text(format!("Edit text · slot {}", e.text_slot + 1)).style(Ditto::types().heading);
    compost_ui::key(e.epoch, || {
        for (label, value, shift) in [("Text", &e.draft, false), ("With Shift", &e.shift, true)] {
            let value = value.clone();
            let typed = move || {
                typed_area(&value, label, 1, move |v| {
                    ui.with_mut(|s| {
                        *if shift { &mut s.shift } else { &mut s.draft } = v;
                    })
                });
            };
            if shift {
                keyed_row(Said::marked("With `Shift`"), typed);
            } else {
                property_row(label, typed);
            }
        }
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
    let available = capacity.saturating_sub(e.config.text_bytes())
        + e.config.texts[e.text_slot].plain().len()
        + e.config.texts[e.text_slot].shift().len();
    let fits = usage <= available && e.draft.len() <= 255 && e.shift.len() <= 255;
    if !fits {
        warn("Each field allows 255 bytes. Text slots and macros share storage.")
    }
    note(format!(
        "{usage} of {available} bytes available here   ·   {links} bindings"
    ));
    let layer = keymap::layer(e.config.map.layers[e.layer].name);
    let editable = !e.busy && !e.files.loader_running();
    let ready = editable && fits && usage != 0;
    let changed = text_changed(&e);
    wrap(move || {
        button(format!("Assign to {k} · {layer}"), move || {
            ui.with_mut(|s| s.save_text(true))
        })
        .kind(ButtonKind::Main)
        .enabled(ready);
        button("Save text", move || ui.with_mut(|s| s.save_text(false))).enabled(ready && changed);
        let e = ui.get();
        if e.config.texts[e.text_slot] != isycat::Text::EMPTY {
            let label = if links == 0 {
                "Clear slot"
            } else {
                "Clear slot and bindings"
            };
            button(label, move || ui.with_mut(|s| s.clear_text()))
                .kind(ButtonKind::Text)
                .enabled(editable);
        }
    });
}
/// One saved text: its first characters, how they are typed, and where.
fn saved_text(
    e: &Editor,
    i: usize,
    t: &isycat::Text,
    locations: Vec<Said>,
    picked: bool,
) -> ListItem<usize> {
    let at = (locations
        .into_iter()
        .reduce(|at, next| at.words(",").and(next)))
    .unwrap_or_else(|| "Unassigned".into());
    let caption = if t.shift().is_empty() || t.shift() == t.plain() {
        at
    } else {
        let shift = Said::default().keys(["Shift"]);
        shift.words(format!("{} ·", t.shift())).and(at)
    };
    const SHOWN: usize = 6;
    let how = t
        .plain()
        .chars()
        .take(SHOWN)
        .map(|ch| method_label(&e.config, e.config.timing.host.method(ch), ch).0)
        .reduce(|how, next| how.words("·").and(next))
        .unwrap_or_default();
    let letters = keymap::text_label(t, false);
    // All of it is the picture, as an item's own name and second line have no place for keys.
    ListItem::new(i, "").picture(move || {
        let (how, caption) = (how.clone(), caption.clone());
        let colors = Ditto::colors();
        let ink = if picked {
            colors.on_secondary_container
        } else {
            colors.on_surface_variant
        };
        text(letters.clone())
            .modifier(Modifier::new().width(Dp(LETTERS)))
            .style(Ditto::types().title)
            .lines(1);
        column()
            .modifier(Modifier::new().padding_symmetric(Dp(0.), Dp(TEXT_PAD)))
            .item_spacing(Dp(GAP_S))
            .children(move || {
                said(how.clone(), Ditto::types().small, ink);
                said(caption.clone(), Ditto::types().caption, ink);
            });
    })
}
fn host_and_trial(ui: Ui, w: f64) {
    host(ui, w);
    trial(ui, w);
}
fn host(ui: Ui, w: f64) {
    use isycat::typing::Host;
    card(move || {
        let e = ui.get();
        let t = e.config.timing;
        let defaults = &e.info().defaults;
        let timing = defaults.timing;
        button_group(
            vec![
                Choice::new(Host::Windows, "Windows"),
                Choice::new(Host::Linux, "Linux"),
                Choice::new(Host::Mac, "macOS"),
            ],
            t.host,
            move |host: Host| ui.with_mut(|s| s.edit(|c| c.timing.host = host)),
        );
        wrap(move || {
            let e = ui.get();
            badge("US keys");
            let said = Said::default;
            match t.host {
                Host::Windows => {}
                Host::Linux => return note(said().keys(["Ctrl", "Shift", "U"])),
                Host::Mac => {
                    badge("Option + UTF-16");
                    return;
                }
            }
            for method in &e.info().defaults.methods {
                note(match method.as_str() {
                        "alt_code_cp1252" => said().keys(["Alt"]).words("+ numpad (CP1252)"),
                        "alt_x" => said().words("Unicode").keys(["Alt", "X"]),
                        other => other.into(),
                    });
            }
        });
        match t.host {
            Host::Windows => note("Num Lock is restored after typing."),
            Host::Linux => note(Said::marked("Use a US layout and an input method that supports `Ctrl+Shift+U`, followed by hexadecimal digits and `Enter`.")),
            Host::Mac => note(Said::marked("Select Unicode Hex Input as the macOS input source. Option stays held across both UTF-16 units for characters such as emoji.")),
        }
        setting_amount("Key delay", (t.key_ms, timing.key_ms), 1..=100, 1, Some(Measure::MILLISECONDS), move |v, id| {
            ui.with_mut(|s| s.adjust(id, |c| c.timing.key_ms = v))
        });
        if t.host == Host::Windows {
            setting_amount("Num Lock wait", (t.confirm_ms, timing.confirm_ms), 10..=2500, 10, Some(Measure::MILLISECONDS), move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.timing.confirm_ms = v)));
            setting_amount("Restore after", (t.restore_ms, timing.restore_ms), 0..=5000, 10, Some(Measure::MILLISECONDS), move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.timing.restore_ms = v)));
        }
        button("Reset host and timing", move || {
            ui.with_mut(|s| s.edit(|c| c.timing = timing))
        }).enabled(t != timing);
    }).title("How texts are typed").modifier(Modifier::new().width(Dp(w)));
}
fn method_label(config: &Config, how: isycat::typing::Method, ch: char) -> (Said, Tone) {
    use isycat::typing::Method;
    match how {
        Method::Key(code) => (name(config, code).into(), Tone::Quiet),
        Method::AltCode(n) => (
            Said::from(ch.to_string())
                .keys(["Alt"])
                .words(format!("+ 0{n:03}")),
            Tone::Outside,
        ),
        Method::AltX(c) => (
            Said::from(format!("{ch} {:04X}", c as u32)).keys(["Alt", "X"]),
            Tone::Warning,
        ),
        Method::LinuxUnicode(c) => (
            Said::from(ch.to_string())
                .keys(["Ctrl", "Shift", "U"])
                .words(format!("{:04X}", c as u32))
                .keys(["Enter"]),
            Tone::Outside,
        ),
        Method::MacUnicode(c) => {
            let hex = c
                .encode_utf16(&mut [0u16; 2])
                .iter()
                .map(|unit| format!("{unit:04X}"))
                .collect::<Vec<_>>()
                .join(" ");
            (format!("{ch}   Hold Option  {hex}").into(), Tone::Outside)
        }
    }
}
fn trial(ui: Ui, w: f64) {
    use isycat::typing::Method;
    card(move || {
        let e = ui.get();
        typed_area(&e.trial, "Preview text", 3, move |v| {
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
                let (how, tone) = method_label(&e.config, timing.host.method(ch), ch);
                if how.has_keys() {
                    note(how);
                } else {
                    badge(how.plain()).tone(tone);
                }
            }
            if e.trial.chars().count() > 48 {
                badge("…");
            }
        });
        note(format!(
            "About {} ms for {} characters, excluding lock changes",
            duration,
            e.trial.chars().count()
        ));
        if warning {
            let requires = "`Alt+X` requires an application that supports Unicode conversion.";
            let ink = Ditto::colors().warning;
            said(Said::marked(requires), Ditto::types().small, ink);
        }
        button("Save as text", move || ui.with_mut(Editor::save_trial))
            .enabled(!e.trial.is_empty());
    })
    .title("Try any text")
    .modifier(Modifier::new().width(Dp(w)));
}
fn typing(ui: Ui, w: f64) {
    card(move || {
        note("Add missing letters as text actions. Removing a pack clears those letters and their bindings.");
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
                let letters = a.chars().take(3).map(String::from).collect::<Vec<_>>();
                chip(format!("{label}  {}", letters.join(" ")), added, move |_| {
                    ui.with_mut(|s| {
                        if added {
                            s.remove_pack(a)
                        } else {
                            s.pack(a, b)
                        }
                    })
                });
            }
        });
    }).title("Character packs").modifier(Modifier::new().width(Dp(w)));
    card(move || {
        let e = ui.get();
        let s = e.config.settings;
        let assigned = name(&e.config, isycat::board::DEFAULT.keys[0][e.key].code);
        let defaults = isycat::SETTINGS;
        setting_switch(
            "Enable text on AltGr",
            s.altgr_enabled,
            defaults.altgr_enabled,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.altgr_enabled = v)),
        );
        setting_switch(
            "Use plain Right Alt bindings for AltGr",
            s.plain_ralt,
            defaults.plain_ralt,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.plain_ralt = v)),
        );
        let extra = s
            .extra_keys
            .iter()
            .map(|&code| name(&e.config, code))
            .collect::<Vec<_>>()
            .join("   ");
        setting_switch(
            "Additional letter keys",
            s.altgr_extra,
            defaults.altgr_extra,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.altgr_extra = v)),
        )
        .about(extra);
        setting_switch(
            "Send Right Alt when tapped alone",
            s.tap_ralt,
            defaults.tap_ralt,
            move |v| ui.with_mut(|s| s.edit(|c| c.settings.tap_ralt = v)),
        );
        setting_switch(
            "Hold Right Alt on inherited keys",
            e.config.map.layers[1].fallback_mods & 64 != 0,
            DEFAULT.layers[1].fallback_mods & 64 != 0,
            move |v| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        let mask = &mut c.map.layers[1].fallback_mods;
                        if v { *mask |= 64 } else { *mask &= !64 }
                    })
                })
            },
        );
        let space = e.config.map.keys[0]
            .iter()
            .any(|b| b.code == crate::editor::SPACE);
        let plain = DEFAULT.keys[0]
            .iter()
            .zip(&DEFAULT.keys[1])
            .filter(|(base, _)| base.code == crate::editor::SPACE)
            .all(|(_, altgr)| altgr.code == crate::editor::SPACE);
        setting_switch(
            "Plain Space on AltGr + Space",
            e.plain_space(),
            plain,
            move |v| ui.with_mut(|s| s.set_plain_space(v)),
        )
        .about("Types a normal space, without Right Alt")
        .enabled(space);
        wrap(move || {
            button("Edit AltGr layer", move || {
                ui.with_mut(|s| {
                    s.layer = 1;
                    s.navigate(Page::Keymap)
                })
            });
            button(format!("Assign AltGr to {assigned} on Base"), move || {
                ui.with_mut(|s| {
                    s.layer = 0;
                    s.assign(0x5221);
                    s.navigate(Page::Keymap)
                })
            });
        });
    })
    .title("AltGr")
    .modifier(Modifier::new().width(Dp(w)));
}

fn game(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let g = e.config.game;
        let game = &e.info().game;
        if game.items.is_empty() {
            note("This keyboard does not advertise game mode settings.");
            return;
        }
        titled(&game.name, || {
            source_badge(None);
            badge("src/game_mode.rs");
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
                        text(if active {
                            "On · Num Lock"
                        } else {
                            "Off · Num Lock"
                        })
                        .style(Ditto::types().title);
                    } else {
                        switch_row(if active { "On" } else { "Off" }, active, move |v| {
                            ui.with_mut(|s| s.locks = (s.locks & !1) | v as u8)
                        });
                    }
                    note(Said::marked(
                        "Live state, also available with `Fn+G`. Follows Num Lock.",
                    ));
                }
                ("active", "toggle") if !g.follow => {
                    setting_switch(
                        if field.live {
                            format!("{label}   ·   Live")
                        } else {
                            label.clone()
                        },
                        g.active,
                        isycat::GAME.active,
                        move |v| ui.with_mut(|s| s.edit(|c| c.game.active = v)),
                    );
                }
                ("follow_num_lock", "toggle") => {
                    setting_switch(label, g.follow, isycat::GAME.follow, move |v| {
                        ui.with_mut(|s| s.edit(|c| c.game.follow = v))
                    })
                    .tip("Your PC flips Num Lock when a fullscreen game starts.");
                }
                ("bypass", "toggle") => {
                    setting_switch(label, g.bypass, isycat::GAME.bypass, move |v| {
                        ui.with_mut(|s| s.edit(|c| c.game.bypass = v))
                    });
                }
                _ => {}
            }
        }
    })
    .modifier(Modifier::new().width(Dp(w)));
}
fn game_light(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let game = &e.info().game;
        if !game.items.iter().any(|f| f.id == "led") {
            return;
        }
        let g = e.config.game;
        for field in &game.items {
            let label = &field.label;
            if !field.visible(&e.config) {
                continue;
            }
            let hsv = e.config.light.game.unwrap_or(e.info().defaults.game_colour);
            match (field.id.as_str(), field.kind.as_str()) {
                ("f1_swap", "toggle") => {
                    setting_switch(label, g.swap, isycat::GAME.swap, move |v| {
                        ui.with_mut(|s| s.edit(|c| c.game.swap = v))
                    });
                }
                ("f1_target", "keycode") => {
                    choose(ui, label, Target::Game, g.target);
                }
                ("led", "toggle") => {
                    setting_switch(label, e.config.game.led, isycat::GAME.led, move |v| {
                        ui.with_mut(|s| s.edit(|c| c.game.led = v))
                    })
                    .tip("Turn game mode on to see F1 light up on the board above.");
                }
                ("led_colour", "colour") => {
                    colour_selector(ui, 5, hsv);
                }
                ("led_brightness", "range")
                    if !game.items.iter().any(|f| {
                        f.id == "led_colour" && f.kind == "colour" && f.visible(&e.config)
                    }) =>
                {
                    let b = field.bounds;
                    setting_amount(
                        label,
                        (hsv[2].into(), b.default),
                        b.min..=b.max,
                        b.step,
                        None,
                        move |v, id| set_colour(ui, 5, [hsv[0], hsv[1], v as u8], id),
                    );
                }
                _ => {}
            }
        }
    })
    .title("F1 key")
    .modifier(Modifier::new().width(Dp(w)));
}
