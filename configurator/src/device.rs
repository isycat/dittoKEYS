use super::*;

pub fn show(ui: Ui, width: f64) {
    let stack = |cards: Vec<fn(Ui, f64)>| -> Part {
        std::sync::Arc::new(move |w| {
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
    card(w, move || {
        let e = ui.get();
        let live = e.connected;
        titled("This keyboard", move || {
            badge(
                if live { "Connected" } else { "Offline" },
                if live { ACCENT_BG } else { PIECE },
                if live { ON_ACCENT_BG } else { MUTED },
            )
        });
        column().item_spacing(Dp(GAP_S)).children(move || {
            let e = ui.get();
            let d = e.info();
            property("Board", format!("{} ({})", d.name, d.id));
            property("Chip", d.chip.to_uppercase());
            property("Firmware", "isycat on keyboard-core");
            property(
                "Connection",
                format!("USB, {:04X}:{:04X} · {}", d.vid, d.pid, d.release),
            );
            property("Protocol", "Native HID");
            property("Settings", format!("Schema {}", isycat::VERSION));
            property("Bootloader", &d.bootloader);
            property(
                "Screens",
                if e.device.is_some() {
                    "Keyboard description"
                } else {
                    "Built-in board description"
                },
            );
        });
        if e.connected && e.telemetry.read_only {
            note(
                "Storage is read-only. Export your edits as a profile.",
                WARN,
            );
        }
        if e.connected && e.telemetry.save_failed {
            note("Saving to keyboard storage failed.", WARN);
        }
        if e.connected && e.telemetry.pending {
            note("Waiting for the keyboard to save. Keep it connected.", WARN);
        }
        wrap(move || {
            let e = ui.get();
            icon_text(
                Look::Plain,
                round::DOWNLOAD_SVG,
                if e.connected {
                    "Read keyboard"
                } else {
                    "Connect keyboard"
                },
                !e.busy && !e.request_read,
                move || transfer(ui, false, false),
            );
            icon_text(
                Look::Plain,
                round::UPLOAD_SVG,
                "Apply",
                e.connected && e.changed() && !e.busy && !e.request_read && !e.telemetry.read_only,
                move || transfer(ui, true, false),
            );
        });
        wrap(move || {
            for (page, icon, label) in [
                (Page::Layout, round::GRID_VIEW_SVG, "Hardware layout"),
                (Page::Macros, round::KEYBOARD_COMMAND_KEY_SVG, "Macros"),
            ] {
                icon_text(Look::Plain, icon, label, true, move || {
                    ui.with_mut(|s| s.navigate(page))
                });
            }
        });
    });
}

fn firmware(ui: Ui, w: f64) {
    card(w, move || {
        card_title("Firmware");
        files::protocol_picker(ui);
        note(
            "Connect with native HID to read and apply settings here. VIA-only builds use VIA.",
            MUTED,
        );
        icon_text(
            Look::Plain,
            round::MEMORY_SVG,
            "Open firmware tools",
            true,
            move || ui.with_mut(|s| s.navigate(Page::Update)),
        );
    });
}

// The v12 map puts the port action on both Fn+U and Fn+I. Show direct
// bindings from the edited layers, including the modifiers required by isycat.
fn usb_shortcuts(config: &Config, code: u16) -> String {
    let mut keys = Vec::new();
    for (layer, bindings) in config.map.layers.iter().zip(&config.map.keys) {
        for key in KEYS {
            if bindings[key.index].code == code {
                let position = keymap::name(config, isycat::board::DEFAULT.keys[0][key.index].code);
                keys.push(format!("{}+{position}", keymap::layer(layer.name)));
                if keys.len() == 3 {
                    return format!("Ctrl+Shift with {} or {} and more", keys[0], keys[1]);
                }
            }
        }
    }
    if keys.is_empty() {
        "No key assigned".into()
    } else {
        format!("Ctrl+Shift with {}", keys.join(" or "))
    }
}

#[test]
fn v12_port_keys_follow_remaps() {
    let mut c = Config::default();
    let hints = usb_shortcuts(&c, 0x7e00);
    assert!(hints.contains("Fn+U") && hints.contains("Fn+I"));
    assert_eq!(usb_shortcuts(&c, 0x7e01), "No key assigned");
    let i = KEYS
        .iter()
        .find(|k| isycat::board::DEFAULT.keys[0][k.index].code == 12)
        .unwrap()
        .index;
    c.map.keys[2][i] = isycat::binding(0x7e01);
    assert_eq!(usb_shortcuts(&c, 0x7e01), "Ctrl+Shift with Fn+I");
    assert_eq!(usb_shortcuts(&c, 0x7e00), "Ctrl+Shift with Fn+U");
}

fn usb(ui: Ui, w: f64) {
    card(w, move || {
        let e = ui.get();
        let d = e.info();
        group_title(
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
                    let label = field.label.clone();
                    toggle_row(
                        label.clone(),
                        e.config.power_limit,
                        true,
                        move |v| ui.with_mut(|s| s.edit(|c| c.power_limit = v)),
                        move || {
                            para(&label, BODY, INK);
                            para(
                                ui.with(|s| usb_shortcuts(&s.config, 0x7e01)),
                                CAPTION,
                                MUTED,
                            );
                        },
                    );
                }
                ("extra_port", "choice") => {
                    let label = field.label.clone();
                    let options = field
                        .options
                        .iter()
                        .filter_map(|item| match item.as_str() {
                            "auto" => Some(("Auto", false)),
                            "always_on" => Some(("Always on", true)),
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    let selected = e.config.extra_port;
                    row()
                        .modifier(wide())
                        .item_spacing(Dp(GAP))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            let label = label.clone();
                            column().modifier(weight(1.)).children(move || {
                                para(&label, BODY, INK);
                                para(
                                    ui.with(|s| usb_shortcuts(&s.config, 0x7e00)),
                                    CAPTION,
                                    MUTED,
                                );
                            });
                            let picks = options.clone();
                            track(
                                options
                                    .iter()
                                    .map(|(name, value)| {
                                        (name.to_string(), selected == *value, true)
                                    })
                                    .collect(),
                                move |i| ui.with_mut(|s| s.edit(|c| c.extra_port = picks[i].1)),
                            );
                        });
                }
                _ => {}
            }
        }

        subtitle("Port power now");
        if e.connected {
            let t = e.telemetry;
            if e.voltage > 0 {
                line(format!("VBUS   {} mV", e.voltage), STRONG, INK)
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
                    PIECE,
                    MUTED,
                );
                badge(if t.debug { "Debug on" } else { "Debug off" }, PIECE, MUTED);
                if t.limited {
                    badge("Current reduced", PIECE, WARN);
                }
                if t.recovering {
                    badge("LEDs paused for power recovery", PIECE, WARN);
                }
            });
        } else {
            note("Connect to read voltage and port status.", MUTED);
        }
        toggle("N-key rollover", e.config.nkro, move |v| {
            ui.with_mut(|s| s.edit(|c| c.nkro = v))
        });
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
}

fn calibration(ui: Ui, w: f64) {
    card(w, move || {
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
        let value = work_out(&e.calibration, "")
            .map(f64::round)
            .filter(|n| (2200. ..=4095.).contains(n))
            .map(|n| n as u16);
        let wrong = value.is_none() && !e.calibration.trim().is_empty();
        labelled("Reference count", move || {
            written(
                wide(),
                "Reference count (2200–4095)".into(),
                ui.with(|s| s.calibration.clone()),
                "2200 to 4095",
                wrong,
                move |v| ui.with_mut(|s| s.calibration = v),
            )
        });
        if wrong {
            note("Enter a whole number from 2200 to 4095.", WARN);
        }
        wrap(move || {
            button(
                "Set reference",
                false,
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
}

fn feature(label: impl Into<String>, detail: String, source: Option<&str>, w: f64) {
    fact(w, label.into(), detail, source.map(str::to_owned));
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
    card(width, move || {
        let e = ui.get();
        let (heading, description) = match (e.connected, e.device.is_some()) {
            (true, true) => ("Reported by the keyboard", "Read on connect"),
            (_, true) => ("Last keyboard read", "Offline"),
            _ => (
                "Keyboard capabilities",
                "Offline preview of built-in settings",
            ),
        };
        titled(heading, move || line(description, CAPTION, MUTED));
        const TRAY: f64 = 260.;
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
    });
}
