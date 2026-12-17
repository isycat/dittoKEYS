use super::*;
use compost_components::alignment::MainAxisAlignment;
use compost_foundation::modifier::InteractionState;
const SECONDARY: u32 = 0x37364b;
const ON_SECONDARY: u32 = 0xe4ddff;
const HEADER_INSET: f64 = if cfg!(target_family = "wasm") {
    12.
} else {
    8.
};
fn locks(ui: Ui, enabled: bool) {
    let e = ui.get();
    row()
        .item_spacing(Dp(4.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            for (index, label, asset) in [
                (0, "Num", round::DIALPAD_SVG),
                (1, "Caps", round::KEYBOARD_CAPSLOCK_SVG),
                if e.locks & 4 != 0 {
                    (2, "Mic muted", round::MIC_OFF_SVG)
                } else {
                    (2, "Scroll", round::LOCK_SVG)
                },
            ] {
                let on = e.locks & (1 << index) != 0;
                let (bg, ink) = match (on, index) {
                    (true, 2) => (0x5c1a24, 0xffd9de),
                    (true, _) => (SECONDARY, ON_SECONDARY),
                    _ => (HIGH, MUTED),
                };
                surface()
                    .style(fill(bg))
                    .shape(rounded(18.))
                    .modifier(Modifier::new().height(Dp(36.)))
                    .accessibility_label(format!("{label} {}", if on { "on" } else { "off" }))
                    .enabled(enabled)
                    .content_alignment(Alignment::Center)
                    .on_click(move || {
                        ui.with_mut(|s| {
                            if !s.connected && !s.busy && !s.files.loader_running() {
                                s.locks ^= 1 << index;
                            }
                        })
                    })
                    .child(move || {
                        row()
                            .modifier(Modifier::new().padding_symmetric(Dp(10.), Dp(0.)))
                            .item_spacing(Dp(4.))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                symbol(asset, ink, 18.);
                                weighted(label, 13., ink, 600);
                            })
                    });
            }
        });
}
fn device_details(ui: Ui, small: bool, enabled: bool) {
    let e = ui.get();
    let name = e
        .device
        .as_ref()
        .map_or_else(|| isycat::NAME.to_string(), |d| d.name.clone());
    surface()
        .shape(rounded(24.))
        .style(fill(HIGH))
        .child(move || {
            let name = name.clone();
            let connected = e.connected;
            column()
                .item_spacing(Dp(6.))
                .modifier(Modifier::new().padding_symmetric(Dp(8.), Dp(6.)))
                .children(move || {
                    let name = name.clone();
                    row()
                        .item_spacing(Dp(10.))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            surface()
                                .modifier(size(36., 36.))
                                .shape(rounded(18.))
                                .style(fill(ACCENT_BG))
                                .content_alignment(Alignment::Center)
                                .accessibility_label("Device settings")
                                .enabled(enabled)
                                .on_click(move || ui.with_mut(|s| s.navigate(Page::Device)))
                                .child(|| symbol(round::KEYBOARD_ALT_SVG, ON_SECONDARY, 22.));
                            let name = name.clone();
                            column()
                                .modifier(Modifier::new().width(Dp(if small {
                                    208.
                                } else {
                                    232.
                                })))
                                .children(move || {
                                    weighted(name.clone(), 15., INK, 700);
                                    title(
                                        if connected {
                                            "USB · firmware “isycat” · native protocol"
                                        } else {
                                            "Offline · firmware “isycat”"
                                        },
                                        13.,
                                        MUTED,
                                    );
                                });
                            if !small {
                                surface()
                                    .style(fill(0x363545))
                                    .modifier(size(1., 28.))
                                    .child(|| {});
                                locks(ui, enabled);
                            }
                        });
                    if small {
                        locks(ui, enabled);
                    }
                });
        });
}
fn dismiss(ui: Ui) {
    ui.with_mut(|s| {
        s.request_read = false;
        s.status.clear();
    });
}

fn read_choice(ui: Ui, small: bool) {
    let prompt = move || {
        row()
            .item_spacing(Dp(8.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(|| {
                symbol(round::KEYBOARD_SVG, ACCENT, 20.);
                weighted("Unsent edits", 14., INK, 600);
            });
    };
    let actions = move || {
        row()
            .item_spacing(Dp(6.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                for (keep, label, name, w) in [
                    (
                        true,
                        if small {
                            "Keep edits"
                        } else {
                            "Keep local edits"
                        },
                        "Keep local edits",
                        if small { 92. } else { 124. },
                    ),
                    (
                        false,
                        "Use keyboard",
                        "Replace with keyboard settings",
                        110.,
                    ),
                ] {
                    surface()
                        .modifier(size(w, 36.))
                        .shape(rounded(18.))
                        .style(fill(if keep { ACCENT } else { SECONDARY }))
                        .content_alignment(Alignment::Center)
                        .accessibility_label(name)
                        .on_click(move || transfer(ui, false, keep))
                        .child(move || weighted(label, 13., if keep { DARK } else { INK }, 600));
                }
                icon_button(round::CLOSE_SVG, "Cancel", true, move || dismiss(ui));
            });
    };
    if small {
        column()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                prompt();
                actions();
            });
    } else {
        row()
            .item_spacing(Dp(20.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                prompt();
                actions();
            });
    }
}

fn device(ui: Ui, small: bool) {
    let e = ui.get();
    let running = e.files.loader_running();
    let feedback = !running && (!e.status.is_empty() || e.request_read);
    // Measure the normal capsule even during feedback. Its locked controls
    // are replaced in place, without changing header wrapping or key bounds.
    boxed().children(move || {
        device_details(ui, small, !running && !feedback);
        if !feedback {
            return;
        }
        let busy = e.busy;
        let choosing = e.request_read && !busy;
        let message = e.status.clone();
        surface()
            .modifier(Modifier::new().match_parent_size())
            .shape(rounded(24.))
            .style(fill(if busy || choosing { HIGH } else { 0x412835 }))
            .content_alignment(Alignment::Center)
            .child(move || {
                if choosing {
                    read_choice(ui, small);
                    return;
                }
                let message = message.clone();
                let scroll = remember(ScrollableController::new);
                row()
                    .modifier(
                        Modifier::new()
                            .fill_max_size()
                            .padding_symmetric(Dp(10.), Dp(2.)),
                    )
                    .item_spacing(Dp(10.))
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        symbol(
                            if busy {
                                round::KEYBOARD_SVG
                            } else {
                                round::ERROR_OUTLINE_SVG
                            },
                            if busy { ACCENT } else { 0xffb4ab },
                            22.,
                        );
                        let message = message.clone();
                        boxed()
                            .modifier(Modifier::new().weight(1.).vertical_scroll(scroll))
                            .children(move || note(message.clone(), INK));
                        if !busy {
                            icon_button(round::CLOSE_SVG, "Dismiss", true, move || dismiss(ui));
                        }
                    });
            });
    });
}
fn update(ui: Ui, wide: bool) {
    surface()
        .modifier(if wide {
            size(48., 48.)
        } else {
            size(194., 48.)
        })
        .shape(rounded(24.))
        .style(if wide {
            SurfaceStyle::default()
        } else {
            fill(ACCENT)
        })
        .accessibility_label("Firmware tools")
        .enabled(!ui.with(|s| s.files.loader_running()))
        .content_alignment(Alignment::Center)
        .on_click(move || ui.with_mut(|s| s.navigate(Page::Update)))
        .child(move || {
            if wide {
                surface()
                    .modifier(size(36., 36.))
                    .shape(rounded(12.))
                    .style(fill(ACCENT_BG))
                    .content_alignment(Alignment::Center)
                    .child(|| symbol(round::MEMORY_SVG, ON_SECONDARY, 20.));
                return;
            }
            row()
                .item_spacing(Dp(8.))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    symbol(round::MEMORY_SVG, DARK, 22.);
                    weighted("Firmware tools", 15., DARK, 600);
                });
        });
}
pub(super) fn header(ui: Ui, width: f64, wide: bool) {
    let e = ui.get();
    let margin = (width * 0.015).max(16.);
    let running = e.files.loader_running();
    let ready = !e.busy && !e.request_read && !running;
    let layout = e.page == Page::Layout;
    let (label, ink) = if e.busy && !running {
        ("Working…", TEAL)
    } else if e.connected && e.telemetry.save_failed {
        ("Save failed", WARN)
    } else if e.connected && e.telemetry.read_only {
        ("Read-only", WARN)
    } else if e.connected && e.telemetry.pending {
        ("Saving…", MUTED)
    } else if e.changed() && e.connected {
        ("Apply edits", ACCENT)
    } else if e.changed() {
        ("Unsent edits", WARN)
    } else if e.connected {
        ("Saved on keyboard", MUTED)
    } else {
        ("Connect keyboard", MUTED)
    };
    flow_row()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp(margin), Dp(HEADER_INSET)),
        )
        .item_spacing(Dp(12.))
        .line_spacing(Dp(10.))
        .main_axis_alignment(if wide && !layout && !cfg!(target_family = "wasm") {
            MainAxisAlignment::Center
        } else {
            MainAxisAlignment::Start
        })
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            #[cfg(target_family = "wasm")]
            let area = width - 2. * margin;
            #[cfg(target_family = "wasm")]
            row()
                .modifier(Modifier::new().width(Dp(if !layout && area > 1030. {
                    (area - 860.).max(196.)
                } else {
                    196.
                })))
                .item_spacing(Dp(10.))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(|| {
                    symbol(round::KEYBOARD_SVG, ACCENT, 30.);
                    weighted("dittoKEYS", 22., INK, 700);
                });
            if layout {
                files::layout::header(ui);
                return;
            }
            device(ui, width <= 600.);
            row()
                .item_spacing(Dp(12.))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    surface()
                        .style(fill(BG))
                        .modifier(size(148., 44.))
                        .shape(rounded(22.))
                        .enabled(ready)
                        .content_alignment(Alignment::Center)
                        .accessibility_label(label)
                        .on_click(move || {
                            if ui.with(|s| s.connected && (!s.changed() || s.telemetry.read_only)) {
                                ui.with_mut(|s| s.navigate(Page::Device));
                            } else {
                                transfer(ui, ui.with(|s| s.connected), false);
                            }
                        })
                        .child(move || {
                            row()
                                .modifier(Modifier::new().padding_symmetric(Dp(6.), Dp(0.)))
                                .item_spacing(Dp(6.))
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .children(move || {
                                    surface()
                                        .modifier(size(10., 10.))
                                        .shape(rounded(5.))
                                        .style(fill(if ink == WARN { WARN } else { ACCENT }))
                                        .child(|| {});
                                    title(label, 13., ink);
                                })
                        });
                    #[cfg(target_family = "wasm")]
                    for undo in [true, false] {
                        icon_button(
                            if undo {
                                round::UNDO_SVG
                            } else {
                                round::REDO_SVG
                            },
                            if undo { "Undo" } else { "Redo" },
                            ui.with(|s| s.has(undo) && !s.busy && !s.files.loader_running()),
                            move || ui.with_mut(|s| s.history(undo)),
                        );
                    }
                });
            if !wide {
                update(ui, false);
            }
        });
}
pub(super) fn nav(ui: Ui, wide: bool) {
    let enabled = !ui.with(|s| s.files.loader_running());
    const ITEM_HEIGHT: f64 = 54.;
    const IDE_INSET: f64 = 8.;
    let active = ui.with(|s| s.page);
    let pages = [
        (Page::Keymap, "Keymap", round::KEYBOARD_SVG),
        (Page::Behaviour, "Behaviours", round::BOLT_SVG),
        (Page::Typing, "Typing", round::TEXT_FIELDS_SVG),
        (Page::Lighting, "Lighting", round::PALETTE_SVG),
        (Page::Game, "Game mode", round::SPORTS_ESPORTS_SVG),
        (Page::Device, "Device", round::USB_SVG),
        #[cfg(not(target_family = "wasm"))]
        (Page::Ide, "Firmware IDE", round::CODE_SVG),
    ];
    let count = pages.len() as f64;
    let items = move || {
        if wide {
            update(ui, true);
        }
        for (page, name, asset) in pages {
            let selected = active == page;
            let ink = if selected { ON_SECONDARY } else { MUTED };
            #[cfg(not(target_family = "wasm"))]
            if wide && page == Page::Ide {
                spacer().modifier(size(1., IDE_INSET));
            }
            let interaction = remember(InteractionState::new);
            // Seven 84 dp destinations and six 4 dp gaps fit the 660 dp
            // desktop minimum. Keep scrolling available for smaller browsers.
            surface()
                .modifier(size(84., ITEM_HEIGHT))
                .interaction_state(interaction)
                .shape(rounded(22.))
                .style(SurfaceStyle::default())
                .accessibility_label(name)
                .enabled(enabled)
                .content_alignment(Alignment::Center)
                .on_click(move || ui.with_mut(|s| s.navigate(page)))
                .child(move || {
                    column()
                        .item_spacing(Dp(4.))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            surface()
                                .modifier(motion::indicator(
                                    size(56., 32.),
                                    selected,
                                    interaction,
                                    SECONDARY,
                                    BG,
                                    16.,
                                ))
                                .shape(rounded(16.))
                                .style(SurfaceStyle::default())
                                .content_alignment(Alignment::Center)
                                .child(move || symbol(asset, ink, 22.));
                            weighted(name, 12., if selected { INK } else { MUTED }, 600);
                        });
                });
        }
    };
    let scroll = remember(ScrollableController::new);
    if wide {
        box_with_constraints(move |c: compost_ui::Constraint| {
            // Preserve full hit targets at the desktop minimum height.
            // The update button precedes all pages. The extra desktop
            // spacer before the IDE contributes one additional gap.
            let spacer = if cfg!(target_family = "wasm") { 0. } else { 1. };
            let fixed = count * ITEM_HEIGHT + 48. + spacer * IDE_INSET;
            let gap = c.height.max.map_or(10., |height| {
                ((Dp::from(height).0 - fixed - 2. * HEADER_INSET) / (count + spacer))
                    .floor()
                    .clamp(4., 10.)
            });
            column()
                .modifier(
                    Modifier::new()
                        .width(Dp(96.))
                        .padding_symmetric(Dp(0.), Dp(HEADER_INSET))
                        .vertical_scroll(scroll),
                )
                .item_spacing(Dp(gap))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(items);
        })
        .modifier(Modifier::new().width(Dp(96.)).fill_max_height());
    } else {
        boxed()
            .modifier(Modifier::new().fill_max_width())
            .alignment(Alignment::Center)
            .children(move || {
                row()
                    .modifier(Modifier::new().horizontal_scroll(scroll))
                    .item_spacing(Dp(4.))
                    .children(items);
            });
    }
}
