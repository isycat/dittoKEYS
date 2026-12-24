//! What stands round every page: the keyboard and its state at the top, the
//! rail at the left, and one notice at a time over both.
use super::*;
use compost_components::modifier::ModifierExt as _;
use compost_foundation::modifier::InteractionState;

/// From this width the pages stand in a rail beside the editor.
pub const WIDE: f64 = 900.;
pub const RAIL: f64 = 88.;
/// The top section's own height, and what it keeps clear under it.
const TOP: f64 = 42.;
const UNDER: f64 = 10.;
const PLACE: f64 = 56.;
const MARK: [f64; 2] = [52., 28.];
const TOOLS: f64 = 36.;
const ICON_RAIL: f64 = 20.;
/// Names take this much, so the state beside them never shifts.
const NAME: f64 = 214.;

fn locks(ui: Ui, enabled: bool) {
    row().item_spacing(Dp(GAP_XS)).children(move || {
        let e = ui.get();
        for (index, label, asset) in [
            (0, "Num", outlined::DIALPAD_SVG),
            (1, "Caps", outlined::KEYBOARD_CAPSLOCK_SVG),
            if e.locks & 4 != 0 {
                (2, "Mic muted", outlined::MIC_OFF_SVG)
            } else {
                (2, "Scroll", outlined::LOCK_SVG)
            },
        ] {
            let on = e.locks & (1 << index) != 0;
            let (bg, ink) = match (on, index) {
                (true, 2) => (ERROR_BG, ON_ERROR_BG),
                (true, _) => (ACCENT_BG, ON_ACCENT_BG),
                _ => (RAISED, MUTED),
            };
            let interaction = remember(InteractionState::new);
            row()
                .modifier(
                    press(
                        Modifier::new().height(Dp(FIELD)).background_with_shape(
                            state_ground(Some(bg), interaction),
                            rounded(RADIUS),
                        ),
                        format!("{label} {}", if on { "on" } else { "off" }),
                        enabled,
                        interaction,
                        move || {
                            ui.with_mut(|s| {
                                if !s.connected && !s.busy && !s.files.loader_running() {
                                    s.locks ^= 1 << index;
                                }
                            })
                        },
                    )
                    .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
                )
                .item_spacing(Dp(GAP_S))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    symbol(asset, ink, ICON);
                    line(label, SMALL_STRONG, ink);
                });
        }
    });
}
fn device(ui: Ui, enabled: bool) {
    let e = ui.get();
    let name = e
        .device
        .as_ref()
        .map_or_else(|| isycat::NAME.to_string(), |d| d.name.clone());
    let detail = if e.connected {
        "USB · firmware “isycat” · native protocol"
    } else {
        "Offline · firmware “isycat”"
    };
    line_of(GAP, move || {
        icon_button(
            outlined::KEYBOARD_SVG,
            "Device settings",
            enabled,
            move || ui.with_mut(|s| s.navigate(Page::Device)),
        );
        let name = name.clone();
        column()
            .modifier(Modifier::new().width(Dp(NAME)))
            .children(move || {
                line(name.clone(), STRONG, INK);
                line(detail, CAPTION, MUTED);
            });
    });
}
fn dismiss(ui: Ui) {
    ui.with_mut(|s| {
        s.request_read = false;
        s.status.clear();
    });
}

/// Connecting while edits wait. The question takes the place of the top row
/// and asks nothing twice.
fn read_choice(ui: Ui) {
    line_of(GAP, move || {
        symbol(outlined::KEYBOARD_SVG, ACCENT, ICON_L);
        line("Unsent edits", STRONG, INK);
    });
    let message = ui.with(|s| s.status.clone());
    para_at(
        Modifier::new().weight_with_fill(1., true),
        message,
        BODY,
        MUTED,
    );
    line_of(GAP, move || {
        act(
            Look::Main,
            None,
            "Keep local edits",
            "Keep local edits",
            true,
            move || transfer(ui, false, true),
        );
        act(
            Look::Ground,
            None,
            "Use keyboard",
            "Replace with keyboard settings",
            true,
            move || transfer(ui, false, false),
        );
        icon_button(outlined::CLOSE_SVG, "Cancel", true, move || dismiss(ui));
    });
}

/// One notice at a time, centred, just under the title bar.
pub(super) fn notice(ui: Ui, width: f64) {
    const LEAST: f64 = 48.;
    const MOST: f64 = 660.;
    let e = ui.get();
    if e.files.loader_running() || e.status.is_empty() || e.request_read && !e.busy {
        return;
    }
    let busy = e.busy;
    let message = e.status.clone();
    let room = (width - 2. * CARD_PAD).min(MOST);
    boxed()
        .modifier(wide().padding_symmetric(Dp(0.), Dp(GAP)))
        .alignment(Alignment::TopCenter)
        .children(move || {
            let message = message.clone();
            // The words decide the width, up to the room there is.
            let words = room - 2. * CARD_PAD - ICON - 2. * GAP - FIELD;
            row()
                .modifier(
                    floating(Modifier::new().default_min_size(Dp(0.), Dp(LEAST)))
                        .block_touch_propagation()
                        .padding_symmetric(Dp(CARD_PAD), Dp(GAP)),
                )
                .item_spacing(Dp(GAP))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    if busy {
                        symbol(outlined::KEYBOARD_SVG, MUTED, ICON);
                    } else {
                        symbol(outlined::ERROR_OUTLINE_SVG, ERROR, ICON);
                    }
                    para_at(
                        Modifier::new().size_in(None, Some(Dp(words)), None, None),
                        message.clone(),
                        BODY,
                        INK,
                    );
                    if !busy {
                        icon_button(outlined::CLOSE_SVG, "Dismiss", true, move || dismiss(ui));
                    }
                });
        });
}

/// Something to do is the main button. Something that is simply so is said.
fn state(ui: Ui) {
    let e = ui.get();
    let running = e.files.loader_running();
    let ready = !e.busy && !e.request_read && !running;
    let (label, icon, asks) = if e.busy && !running {
        ("Working…", None, false)
    } else if e.connected && e.telemetry.save_failed {
        ("Save failed", None, true)
    } else if e.connected && e.telemetry.read_only {
        ("Read-only", None, true)
    } else if e.connected && e.telemetry.pending {
        ("Saving…", None, false)
    } else if e.changed() && e.connected {
        ("Apply edits", Some(outlined::UPLOAD_SVG), true)
    } else if e.changed() {
        ("Unsent edits", Some(outlined::UPLOAD_SVG), true)
    } else if e.connected {
        ("Saved on keyboard", None, false)
    } else {
        ("Connect keyboard", Some(outlined::USB_SVG), true)
    };
    let click = move || {
        if ui.with(|s| s.connected && (!s.changed() || s.telemetry.read_only)) {
            ui.with_mut(|s| s.navigate(Page::Device));
        } else {
            transfer(ui, ui.with(|s| s.connected), false);
        }
    };
    if asks {
        act(Look::Main, icon, label, label, ready, click);
        return;
    }
    let interaction = remember(InteractionState::new);
    row()
        .modifier(
            press(
                Modifier::new()
                    .height(Dp(BUTTON))
                    .background_with_shape(state_ground(None, interaction), rounded(RADIUS)),
                label,
                ready,
                interaction,
                click,
            )
            .padding_symmetric(Dp(CARD_GAP), Dp(0.)),
        )
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            dot(OUTLINE);
            line(label, BODY, MUTED);
        });
}

pub(super) fn header(ui: Ui, width: f64, wide: bool) {
    let running = ui.with(|s| s.files.loader_running());
    let choosing = ui.with(|s| s.request_read && !s.busy) && !running;
    let ready = ui.with(|s| !s.busy && !s.request_read) && !running;
    let margin = if wide { GAP_XS / 2. } else { CARD_PAD };
    // Room for the names, the state and the locks on one line.
    let one_line = width >= 760.;
    if choosing {
        band(margin, one_line, move || read_choice(ui));
        return;
    }
    let tools = move || {
        if !wide {
            icon_text(
                Look::Ground,
                outlined::MEMORY_SVG,
                "Firmware tools",
                !running,
                move || ui.with_mut(|s| s.navigate(Page::Update)),
            );
        }
    };
    if one_line {
        band(margin, true, move || {
            #[cfg(target_family = "wasm")]
            brand();
            device(ui, ready);
            state(ui);
            #[cfg(target_family = "wasm")]
            history(ui);
            tools();
            stretch();
            locks(ui, ready);
            if wide {
                // They end where the page's cards do.
                gap(0., HAIR);
            }
        });
        return;
    }
    // Two rows: what the keyboard is and does, then its locks.
    band(margin, true, move || {
        device(ui, ready);
        stretch();
        state(ui);
        tools();
    });
    band(margin, false, move || {
        locks(ui, ready);
        #[cfg(target_family = "wasm")]
        history(ui);
    });
}
/// The name the title bar shows, where the browser has none.
#[cfg(target_family = "wasm")]
fn brand() {
    line_of(GAP, || {
        symbol(outlined::KEYBOARD_SVG, ACCENT, ICON_L);
        line("dittoKEYS", CARD_TITLE, INK);
    });
}
#[cfg(target_family = "wasm")]
fn history(ui: Ui) {
    line_of(GAP_XS, move || {
        for undo in [true, false] {
            icon_button(
                if undo {
                    outlined::UNDO_SVG
                } else {
                    outlined::REDO_SVG
                },
                if undo { "Undo" } else { "Redo" },
                ui.with(|s| s.has(undo) && !s.busy && !s.files.loader_running()),
                move || ui.with_mut(|s| s.history(undo)),
            );
        }
    });
}
/// One row of the top section, or as many as its parts need.
fn band(margin: f64, single: bool, content: impl Fn() + Send + Sync + 'static) {
    if single {
        row()
            .modifier(inset(margin).height(Dp(TOP)))
            .item_spacing(Dp(GAP_L))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(content);
        if margin < CARD_PAD {
            gap(HAIR, UNDER);
        }
    } else {
        flow_row()
            .modifier(inset(margin).padding_symmetric(Dp(0.), Dp(GAP_XS / 2.)))
            .item_spacing(Dp(GAP))
            .line_spacing(Dp(GAP_S))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(content);
    }
}
fn inset(margin: f64) -> Modifier {
    Modifier::new()
        .fill_max_width()
        .padding_symmetric(Dp(margin), Dp(0.))
}

fn tools(ui: Ui, enabled: bool) {
    let active = ui.with(|s| s.page == Page::Update);
    let interaction = remember(InteractionState::new);
    let ground = if active { ACCENT } else { ACCENT_BG };
    boxed()
        .modifier(press(
            size(TOOLS, TOOLS)
                .background_with_shape(state_ground(Some(ground), interaction), rounded(9.)),
            "Firmware tools",
            enabled,
            interaction,
            move || ui.with_mut(|s| s.navigate(Page::Update)),
        ))
        .alignment(Alignment::Center)
        .children(move || {
            symbol(
                outlined::MEMORY_SVG,
                if active { DARK } else { ON_ACCENT_BG },
                ICON_RAIL,
            )
        });
}
pub(super) fn nav(ui: Ui, wide: bool) {
    let enabled = !ui.with(|s| s.files.loader_running());
    // Macros and the hardware layout are opened from the Device page.
    let active = match ui.with(|s| s.page) {
        Page::Macros | Page::Layout => Page::Device,
        page => page,
    };
    let pages = [
        (Page::Keymap, "Keymap", outlined::KEYBOARD_SVG),
        (Page::Behaviour, "Behaviours", outlined::BOLT_SVG),
        (Page::Typing, "Typing", outlined::TITLE_SVG),
        (Page::Lighting, "Lighting", outlined::PALETTE_SVG),
        (Page::Game, "Game mode", outlined::SPORTS_ESPORTS_SVG),
        (Page::Device, "Device", outlined::USB_SVG),
        #[cfg(not(target_family = "wasm"))]
        (Page::Ide, "Firmware IDE", outlined::CODE_SVG),
    ];
    let place_width = if wide { RAIL } else { 84. };
    let items = move || {
        if wide {
            tools(ui, enabled);
        }
        for (page, name, asset) in pages {
            let selected = active == page;
            #[cfg(not(target_family = "wasm"))]
            if wide && page == Page::Ide {
                gap(HAIR, GAP);
            }
            let interaction = remember(InteractionState::new);
            boxed()
                .modifier(press(
                    size(place_width, PLACE),
                    name,
                    enabled,
                    interaction,
                    move || ui.with_mut(|s| s.navigate(page)),
                ))
                .alignment(Alignment::Center)
                .children(move || {
                    column()
                        .item_spacing(Dp(GAP_XS))
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            boxed()
                                .modifier(motion::indicator(
                                    size(MARK[0], MARK[1]),
                                    selected,
                                    interaction,
                                    RADIUS,
                                ))
                                .alignment(Alignment::Center)
                                .children(move || {
                                    symbol(
                                        asset,
                                        if selected { ON_ACCENT_BG } else { MUTED },
                                        ICON_RAIL,
                                    )
                                });
                            if selected {
                                line(name, SMALL_STRONG, ACCENT_TEXT);
                            } else {
                                line(name, SMALL, MUTED);
                            }
                        });
                });
        }
    };
    let scroll = remember(ScrollableController::new);
    if wide {
        column()
            .modifier(
                Modifier::new()
                    .width(Dp(RAIL))
                    .fill_max_height()
                    .vertical_scroll(scroll)
                    .padding_symmetric(Dp(0.), Dp(3.)),
            )
            .item_spacing(Dp(GAP_XS))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(items);
    } else {
        boxed()
            .modifier(Modifier::new().fill_max_width())
            .alignment(Alignment::Center)
            .children(move || {
                row()
                    .modifier(Modifier::new().horizontal_scroll(scroll))
                    .children(items);
            });
    }
}
