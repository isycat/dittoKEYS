use super::*;

const GAP: f64 = 16.;

pub fn show(ui: Ui, width: f64) {
    if width >= 3. * 280. + 2. * GAP {
        let w = (width - 2. * GAP) / 3.;
        row().item_spacing(Dp(GAP)).children(move || {
            keyboard(ui, w);
            usb(ui, w);
            firmware(ui, w);
        });
    } else {
        keyboard(ui, width);
        usb(ui, width);
        firmware(ui, width);
    }
    capabilities(ui, width);
    if width >= 840. {
        let w = (width - GAP) / 2.;
        row().item_spacing(Dp(GAP)).children(move || {
            column()
                .item_spacing(Dp(GAP))
                .children(move || files::profile(ui, w));
            column()
                .item_spacing(Dp(GAP))
                .children(move || calibration(ui, w));
        });
    } else {
        files::profile(ui, width);
        calibration(ui, width);
    }
}

fn property(label: &'static str, value: impl Into<String>) {
    let value = value.into();
    if value.is_empty() {
        return;
    }
    row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(8.))
        .children(move || {
            text(label)
                .modifier(Modifier::new().width(Dp(84.)))
                .size(Dp(14.))
                .color(color(MUTED));
            text(value.clone())
                .modifier(Modifier::new().weight(1.))
                .size(Dp(14.))
                .color(color(INK));
        });
}

fn keyboard(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        let e = ui.get();
        let live = e.connected;
        row()
            .modifier(Modifier::new().fill_max_width())
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                weighted("This keyboard", 17., INK, 600);
                spacer().modifier(Modifier::new().weight(1.));
                badge(
                    if live { "Connected" } else { "Offline" },
                    CHIP,
                    if live { TEAL } else { MUTED },
                );
            });
        column().item_spacing(Dp(6.)).children(move || {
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
            button(
                if e.connected {
                    "Read keyboard"
                } else {
                    "Connect keyboard"
                },
                true,
                !e.busy && !e.request_read,
                move || transfer(ui, false, false),
            );
            button(
                "Apply",
                false,
                e.connected && e.changed() && !e.busy && !e.request_read && !e.telemetry.read_only,
                move || transfer(ui, true, false),
            );
        });
        wrap(move || {
            for (page, label) in [(Page::Layout, "Hardware layout"), (Page::Macros, "Macros")] {
                chip(label, false, move || ui.with_mut(|s| s.navigate(page)));
            }
        });
    });
}

fn firmware(ui: Ui, w: f64) {
    card(w, PANEL, move || {
        weighted("Update firmware", 17., INK, 600);
        surface()
            .shape(rounded(18.))
            .style(fill(PANEL))
            .modifier(Modifier::new().fill_max_width())
            .child(move || {
                column()
                    .modifier(Modifier::new().fill_max_width().padding_all(Dp(16.)))
                    .item_spacing(Dp(10.))
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        note(
                            "Inspect a .bin or Rust ELF, simulate firmware or export a build.",
                            INK,
                        );
                        chip("Open firmware tools", true, move || {
                            ui.with_mut(|s| s.navigate(Page::Update))
                        });
                    });
            });
        weighted("Build for", 15., INK, 600);
        files::protocol_picker(ui);
        note(
            "Connect with native HID to read and apply settings here. VIA-only builds use VIA.",
            MUTED,
        );
        note(
            "These tools check and export files. Flashing is unavailable.",
            MUTED,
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
    card(w, PANEL, move || {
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
                    let enabled = e.config.power_limit;
                    row()
                        .modifier(Modifier::new().fill_max_width())
                        .item_spacing(Dp(8.))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            let label = label.clone();
                            column()
                                .modifier(Modifier::new().weight(1.))
                                .children(move || {
                                    note(&label, INK);
                                    note(ui.with(|s| usb_shortcuts(&s.config, 0x7e01)), MUTED);
                                });
                            compost_components::md3::switch::switch(enabled)
                                .on_toggle(move |v| ui.with_mut(|s| s.edit(|c| c.power_limit = v)));
                        });
                }
                ("extra_port", "choice") => {
                    let label = field.label.clone();
                    column().children(move || {
                        note(&label, INK);
                        note(ui.with(|s| usb_shortcuts(&s.config, 0x7e00)), MUTED);
                    });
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

        weighted("Port power now", 15., INK, 600);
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

fn feature(label: impl Into<String>, detail: String, source: Option<&str>, w: f64) {
    let label = label.into();
    let source = source.map(str::to_owned);
    column()
        .modifier(Modifier::new().width(Dp(w)))
        .item_spacing(Dp(4.))
        .children(move || {
            if w >= 375. {
                let label = label.clone();
                let source = source.clone();
                row()
                    .modifier(Modifier::new().fill_max_width())
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        weighted(&label, 15., INK, 600);
                        spacer().modifier(Modifier::new().weight(1.));
                        source_badge(source.as_deref());
                    });
            } else {
                weighted(&label, 15., INK, 600);
                source_badge(source.as_deref());
            }
            text(detail.clone()).size(Dp(13.)).color(color(MUTED));
        });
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
    card(width, PANEL, move || {
        let e = ui.get();
        let (heading, description) = match (e.connected, e.device.is_some()) {
            (true, true) => ("Reported by the keyboard", "Read on connect"),
            (_, true) => ("Last keyboard read", "Offline"),
            _ => (
                "Keyboard capabilities",
                "Offline preview of built-in settings",
            ),
        };
        wrap(move || {
            weighted(heading, 17., INK, 600);
            note(description, MUTED);
        });
        let inner = width - 40.;
        if inner >= 774. {
            let w = (inner - 24.) / 2.;
            row().item_spacing(Dp(24.)).children(move || {
                column()
                    .item_spacing(Dp(16.))
                    .children(move || board_features(ui, w));
                column()
                    .item_spacing(Dp(16.))
                    .children(move || personal_features(ui, w));
            });
        } else {
            board_features(ui, inner);
            personal_features(ui, inner);
        }
    });
}
