use super::*;

pub fn show(ui: Ui, width: f64) {
    let stack = |cards: Vec<fn(Ui, f64)>| -> Part {
        std::rc::Rc::new(move |w| {
            for card in &cards {
                card(ui, w)
            }
        })
    };
    if width >= THREE_COLUMNS {
        beside(
            width,
            THREE_COLUMNS,
            vec![
                (1., stack(vec![keyboard, firmware])),
                (1., stack(vec![usb, calibration])),
                (1., stack(vec![files::profile, custom])),
            ],
        );
    } else {
        beside(
            width,
            TWO_COLUMNS,
            vec![
                (1., stack(vec![keyboard, firmware, files::profile])),
                (1., stack(vec![usb, calibration, custom])),
            ],
        );
    }
    capabilities(ui, width);
}
fn custom(ui: Ui, w: f64) {
    files::custom(ui, w, false)
}

fn keyboard(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        let live = e.connected;
        titled("This keyboard", move || {
            badge(if live { "Connected" } else { "Offline" }).tone(if live {
                Tone::Chosen
            } else {
                Tone::Quiet
            });
        });
        column().item_spacing(Dp(GAP_S)).children(move || {
            let e = ui.get();
            let d = e.info();
            described("Board", format!("{} ({})", d.name, d.id));
            described("Chip", d.chip.to_uppercase());
            described("Firmware", "isycat on keyboard-core");
            described(
                "Connection",
                format!("USB, {:04X}:{:04X} · {}", d.vid, d.pid, d.release),
            );
            described("Protocol", "Native HID");
            described("Settings", format!("Schema {}", isycat::VERSION));
            described("Bootloader", &d.bootloader);
            described(
                "Screens",
                if e.device.is_some() {
                    "Keyboard description"
                } else {
                    "Built-in board description"
                },
            );
        });
        if e.connected && e.telemetry.read_only {
            warn("Storage is read-only. Export your edits as a profile.");
        }
        if e.connected && e.telemetry.save_failed {
            warn("Saving to keyboard storage failed.");
        }
        if e.connected && e.telemetry.pending {
            warn("Waiting for the keyboard to save. Keep it connected.");
        }
        wrap(move || {
            let e = ui.get();
            button(
                if e.connected {
                    "Read keyboard"
                } else {
                    "Connect keyboard"
                },
                move || transfer(ui, false, false),
            )
            .icon(DittoIcons::DOWNLOAD)
            .enabled(!e.busy && !e.request_read && !e.live.active());
            if e.paired.is_some() {
                button("Forget pairing", move || ui.with_mut(pairing::forget))
                    .kind(ButtonKind::Text)
                    .enabled(!e.busy);
            }
        });
        wrap(move || {
            for (page, icon, label) in [
                (Page::Layout, DittoIcons::GRID_VIEW, "Hardware layout"),
                (Page::Macros, icons::KEYBOARD_COMMAND_KEY, "Macros"),
            ] {
                button(label, move || ui.with_mut(|s| s.navigate(page))).icon(icon);
            }
        });
    })
    .modifier(Modifier::new().width(Dp(w)));
}

fn firmware(ui: Ui, w: f64) {
    card(move || {
        files::protocol_picker(ui);
        note("Edits sync while connected. VIA-only builds use VIA.");
        button("Open firmware tools", move || {
            ui.with_mut(|s| s.navigate(Page::Update))
        })
        .icon(icons::MEMORY);
    })
    .title("Firmware")
    .modifier(Modifier::new().width(Dp(w)));
}

// The v12 map puts the port action on both Fn+U and Fn+I. Show direct
// bindings from the edited layers, including the modifiers required by isycat.
fn usb_shortcuts(config: &Config, code: u16) -> Said {
    let held = || Said::default().keys(["Ctrl", "Shift"]).words("with");
    let mut keys = Vec::new();
    for (layer, bindings) in config.map.layers.iter().zip(&config.map.keys) {
        for key in KEYS {
            if bindings[key.index].code == code {
                let position = keymap::name(config, isycat::board::DEFAULT.keys[0][key.index].code);
                keys.push(Said::default().keys([keymap::layer(layer.name).to_owned(), position]));
                if keys.len() == 3 {
                    let some = keys[0].clone().words("or").and(keys[1].clone());
                    return held().and(some).words("and more");
                }
            }
        }
    }
    match keys
        .into_iter()
        .reduce(|all, next| all.words("or").and(next))
    {
        Some(keys) => held().and(keys),
        None => "No key assigned".into(),
    }
}

#[test]
fn v12_port_keys_follow_remaps() {
    let mut c = Config::default();
    let hints = usb_shortcuts(&c, 0x7e00).plain();
    assert!(hints.contains("Fn+U") && hints.contains("Fn+I"));
    assert_eq!(usb_shortcuts(&c, 0x7e01).plain(), "No key assigned");
    let i = KEYS
        .iter()
        .find(|k| isycat::board::DEFAULT.keys[0][k.index].code == 12)
        .unwrap()
        .index;
    c.map.keys[2][i] = isycat::binding(0x7e01);
    assert_eq!(usb_shortcuts(&c, 0x7e01).plain(), "Ctrl+Shift with Fn+I");
    assert_eq!(usb_shortcuts(&c, 0x7e00).plain(), "Ctrl+Shift with Fn+U");
}

fn usb(ui: Ui, w: f64) {
    card(move || {
        let (power_limit, nkro) = remember(|| {
            let defaults = Config::default();
            (defaults.power_limit, defaults.nkro)
        })
        .get();
        let e = ui.get();
        let d = e.info();
        titled_from(
            if d.usb.name.is_empty() {
                "USB"
            } else {
                d.usb.name.as_str()
            },
            Some(&d.id),
        );
        for field in &d.usb.items {
            if !field.visible(&e.config) {
                continue;
            }
            match (field.id.as_str(), field.kind.as_str()) {
                ("power_limit", "toggle") => {
                    let (label, on) = (field.label.clone(), e.config.power_limit);
                    explained(usb_shortcuts(&e.config, 0x7e01), move || {
                        setting_switch(&label, on, power_limit, move |v| {
                            ui.with_mut(|s| s.edit(|c| c.power_limit = v))
                        });
                    });
                }
                ("extra_port", "choice") => {
                    let choices = field
                        .options
                        .iter()
                        .filter_map(|item| match item.as_str() {
                            "auto" => Some(Choice::new(false, "Auto")),
                            "always_on" => Some(Choice::new(true, "Always on")),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    let selected = e.config.extra_port;
                    let label = field.label.clone();
                    explained(usb_shortcuts(&e.config, 0x7e00), move || {
                        let choices = choices.clone();
                        property_row(&label, move || {
                            segmented_choice(choices.clone(), selected, move |on: bool| {
                                ui.with_mut(|s| s.edit(|c| c.extra_port = on))
                            });
                        });
                    });
                }
                _ => {}
            }
        }

        section("Port power now", move || {
            let e = ui.get();
            if e.connected {
                let t = e.telemetry;
                if e.voltage > 0 {
                    text(format!("VBUS   {} mV", e.voltage)).style(Ditto::types().label);
                }
                if t.adc > 0 {
                    note(format!("VBUS sensor   {} ADC counts", t.adc))
                } else if e.voltage == 0 {
                    note("VBUS reading unavailable")
                }
                wrap(move || {
                    badge(if t.extra {
                        "Extra port on"
                    } else {
                        "Extra port off"
                    });
                    badge(if t.debug { "Debug on" } else { "Debug off" });
                    if t.limited {
                        badge("Current reduced").tone(Tone::Warning);
                    }
                    if t.recovering {
                        badge("LEDs paused for power recovery").tone(Tone::Warning);
                    }
                });
            } else {
                note("Connect to read voltage and port status.");
            }
        });
        setting_switch("N-key rollover", e.config.nkro, nkro, move |v| {
            ui.with_mut(|s| s.edit(|c| c.nkro = v))
        });
        setting_amount(
            "Debounce",
            (e.config.settings.debounce, isycat::SETTINGS.debounce),
            0..=100,
            1,
            Some(Measure::MILLISECONDS),
            move |v, id| ui.with_mut(|s| s.adjust(id, |c| c.settings.debounce = v)),
        );
    })
    .modifier(Modifier::new().width(Dp(w)));
}

fn reference_count(maths: &ditto::AnyMaths, text: &str) -> Result<Option<u16>, ditto::Refusal> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    match ditto::Maths::work(maths, text, None) {
        ditto::Worked::Value { value, .. } => Ok(Some(value.round() as u16)),
        ditto::Worked::Wrong(reason) => Err(reason),
    }
}

fn calibration(ui: Ui, w: f64) {
    card(move || {
        let e = ui.get();
        titled_from("VBUS calibration", Some(&e.info().id));
        let reference = e.config.vbus_at_5v;
        if reference == 0 {
            note("No reference set. The keyboard can report raw ADC counts.");
        } else {
            note(format!("Editor reference   {reference} counts at 5.000 V"));
        }
        note("Use the ADC count observed on this keyboard at a measured 5.000 V. Leave this blank without a measured reference. Profiles retain this value.");
        // Set reference must reflect every keystroke, even before a commit.
        // Never set the editor's measured value on blur or while typing.
        let maths = whole_numbers(2200, 4095);
        let value = reference_count(&maths, &e.calibration).ok().flatten();
        property_row("Reference count", move || {
            let text = ui.with(|s| s.calibration.clone());
            let Typed { types, keeps } = draft(&text, move |v| ui.with_mut(|s| s.calibration = v));
            let (check, parse) = (maths.clone(), maths.clone());
            field(text, move |v: String| {
                if let Ok(number) = reference_count(&parse, &v) {
                    keeps(number.map_or_else(String::new, |n| n.to_string()));
                }
            }, "Reference count (2200–4095)")
                .modifier(weight(1.))
                .placeholder("2200 to 4095")
                .check(move |v: String| reference_count(&check, &v).err())
                .on_enter(leave_field)
                .on_draft(move |v: Option<String>| types(v));
        });
        wrap(move || {
            button("Set reference", move || {
                    if let Some(v) = value {
                        ui.with_mut(|s| s.edit(|c| c.vbus_at_5v = v));
                    }
                }).enabled(value.is_some_and(|v| v != reference) && !e.busy);
            button("Clear reference", move || ui.with_mut(|s| s.edit(|c| c.vbus_at_5v = 0))).enabled(reference != 0 && !e.busy);
        });
    }).modifier(Modifier::new().width(Dp(w)));
}

fn feature(label: impl Into<String>, detail: String, source: Option<&str>, w: f64) {
    let (label, source) = (label.into(), source.map(str::to_owned));
    card(move || {
        let (label, source) = (label.clone(), source.clone());
        row()
            .modifier(wide())
            .item_spacing(Dp(GAP))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                text(label.clone())
                    .modifier(weight(1.))
                    .style(Ditto::types().label)
                    .lines(2);
                source_badge(source.as_deref());
            });
        note(detail.clone());
    })
    .kind(CardKind::Item)
    .modifier(Modifier::new().width(Dp(w)));
}

fn board_features(ui: Ui, w: f64) {
    let e = ui.get();
    let d = e.info();
    let source = Some(d.id.as_str());
    feature(
        "Layout",
        format!(
            "{} keys, {} × {} matrix, {} LEDs including {} underglow LEDs",
            d.keys,
            d.rows,
            d.cols,
            d.led_count,
            LEDS.iter().filter(|l| l.key.is_none()).count()
        ),
        source,
        w,
    );
    let locks = d
        .defaults
        .locks
        .iter()
        .filter(|l| l.key.is_some())
        .map(|l| l.label.as_str())
        .collect::<Vec<_>>()
        .join(" and ");
    feature(
        "Lighting",
        format!(
            "{} effects, key and underglow zones · {} · {}",
            isycat::lighting::EFFECTS.len(),
            locks,
            d.leds.to_uppercase()
        ),
        source,
        w,
    );
    feature(
        "USB",
        format!(
            "{} {} · {} · {} custom keys",
            d.manufacturer,
            d.product,
            d.hub.to_uppercase(),
            d.custom_keys.iter().filter(|k| k.board).count()
        ),
        source,
        w,
    );
    let names = e
        .config
        .map
        .layers
        .iter()
        .map(|l| keymap::layer(l.name))
        .collect::<Vec<_>>()
        .join(", ");
    feature(
        format!("{} layers", d.layer_count),
        format!("{names} · Configurable parent layers"),
        source,
        w,
    );
}
fn personal_features(ui: Ui, w: f64) {
    let e = ui.get();
    let d = e.info();
    let c = &e.config;
    feature(
        "Navigation remaps",
        format!("{} groups, each with a switch", d.remaps.len()),
        None,
        w,
    );
    let actions = c
        .settings
        .dance
        .map(|code| keymap::name(c, code))
        .join(" / ");
    feature("Tap dance", format!("Pause · {actions}"), None, w);
    feature(
        "Tap/Hold",
        format!(
            "{} slots · {} ms hold time",
            c.settings.tap_hold.len(),
            c.settings.hold_ms
        ),
        None,
        w,
    );
    feature(
        "Typing",
        format!(
            "{} of {} text slots in use",
            c.texts
                .iter()
                .filter(|t| **t != isycat::Text::EMPTY)
                .count(),
            c.texts.len()
        ),
        None,
        w,
    );
    feature(
        "Per-key paint",
        format!(
            "{}-colour palette, paint from the keyboard",
            c.palette.len()
        ),
        None,
        w,
    );
    feature(
        "Game mode",
        format!("Custom Rust code · {} settings", d.game.items.len()),
        None,
        w,
    );
}
fn capabilities(ui: Ui, width: f64) {
    card(move || {
        let e = ui.get();
        let (origin, state) = match (e.connected, e.device.is_some()) {
            (true, true) => ("Reported by the keyboard", "Read on connect"),
            (_, true) => ("Last keyboard read", "Offline"),
            _ => ("", "Offline preview of built-in settings"),
        };
        titled("Keyboard capabilities", move || {
            text(origin).style(Ditto::types().caption).color(quiet());
            badge(state);
        });
        let room = inside(width);
        let count = ((room + GAP) / (TRAY + GAP)).floor().clamp(1., 3.);
        let w = ((room + GAP) / count).floor() - GAP;
        flow_row()
            .item_spacing(Dp(GAP))
            .line_spacing(Dp(GAP))
            .children(move || {
                board_features(ui, w);
                personal_features(ui, w);
            });
    })
    .modifier(Modifier::new().width(Dp(width)));
}
