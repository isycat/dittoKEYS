//! What stands round every page: the places at the left, the keyboard and its
//! state at the top, one notice at a time over both, and the questions that
//! must be answered first.
use super::*;
use ditto::{NavPlace, nav_pages};

fn locks(ui: Ui, enabled: bool) {
    row().item_spacing(Dp(GAP_XS)).children(move || {
        let e = ui.get();
        for (index, label, symbol) in [
            (0, "Num", icons::DIALPAD),
            (1, "Caps", icons::KEYBOARD_CAPSLOCK),
            (2, "Scroll", DittoIcons::LOCK),
        ] {
            let on = e.locks & (1 << index) != 0;
            if e.connected {
                if index == 2 && on {
                    badge("Mic muted").icon(icons::MIC_OFF).tone(Tone::Failed);
                } else {
                    badge(label)
                        .icon(symbol)
                        .tone(if on { Tone::Chosen } else { Tone::Quiet });
                }
                continue;
            }
            let press = move || {
                ui.with_mut(|s| {
                    if !s.connected && !s.busy && !s.files.loader_running() {
                        s.locks ^= 1 << index;
                    }
                })
            };
            if index == 2 && on {
                // The microphone is off. It has to be seen, so it is red.
                chip("Mic muted", on, move |_| press())
                    .icon(icons::MIC_OFF)
                    .tone(Tone::Failed)
                    .enabled(enabled);
            } else {
                chip(label, on, move |_| press())
                    .icon(symbol)
                    .enabled(enabled);
            }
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
    line_of(CARD_GAP, move || {
        icon_button(DittoIcons::KEYBOARD, "Device settings", move || {
            ui.with_mut(|s| s.navigate(Page::Device))
        })
        .enabled(enabled);
        let name = name.clone();
        column()
            .modifier(Modifier::new().padding(Padding::new(
                Dp(0.),
                Dp(0.),
                Dp(frame::AFTER_NAME),
                Dp(0.),
            )))
            .children(move || {
                text(name.clone()).style(Ditto::types().label);
                text(detail).style(Ditto::types().caption).color(quiet());
            });
    });
}
fn dismiss(ui: Ui) {
    ui.with_mut(|s| {
        s.request_read = false;
        s.status.clear();
    });
}

/// The questions that must be answered before going on.
pub(super) fn dialogs(ui: Ui) {
    if files::picker(ui) {
        return;
    }
    let running = ui.with(|s| s.files.loader_running());
    if ui.with(|s| s.request_read && !s.busy) && !running {
        // Connecting while edits wait.
        dialog(
            "Unsent edits",
            "Keep local edits",
            move || transfer(ui, false, true),
            move || dismiss(ui),
        )
        .about(ui.with(|s| s.status.clone()))
        .aside(move || {
            button("Use keyboard", move || transfer(ui, false, false));
        });
        return;
    }
    #[cfg(all(feature = "loader-test", any(windows, target_family = "wasm")))]
    files::review(ui);
    #[cfg(not(target_family = "wasm"))]
    if !ui.with(|s| s.files.firmware_locked()) {
        updates::dialog(ui);
    }
}

/// One notice at a time, centred, just under the title bar.
pub(super) fn notice(ui: Ui, width: f64) {
    let e = ui.get();
    if e.files.loader_running() || e.status.is_empty() || e.request_read && !e.busy {
        return;
    }
    let busy = e.busy;
    let message = e.status.clone();
    let room = (width - 2. * CARD_PAD).min(frame::NOTICE);
    boxed()
        .modifier(wide().padding_symmetric(Dp(0.), Dp(GAP)))
        .alignment(Alignment::TopCenter)
        .children(move || {
            let bar = notice_bar(message.clone()).modifier(Modifier::new().size_in(
                None,
                Some(Dp(room)),
                None,
                None,
            ));
            if busy {
                bar.progress(Progress::Unknown);
            } else {
                bar.tone(Tone::Failed).on_close(move || dismiss(ui));
            }
        });
}

/// Something to do is the main button. Something that is simply so is said.
fn state(ui: Ui) {
    let e = ui.get();
    let running = e.files.loader_running();
    let ready = !e.busy && !e.request_read && !running;
    let (label, symbol) = if e.busy && !running {
        state_dot("Working…", Tone::Quiet);
        return;
    } else if e.connected && e.telemetry.save_failed {
        ("Save failed", None)
    } else if e.connected && e.telemetry.read_only {
        ("Read-only", None)
    } else if e.connected && (e.live.active() || e.telemetry.pending && !e.changed()) {
        state_dot("Saving…", Tone::Quiet);
        return;
    } else if e.changed() && e.connected {
        ("Send to keyboard", Some(icons::UPLOAD))
    } else if e.changed() {
        ("Unsent edits", Some(icons::UPLOAD))
    } else if e.connected {
        state_dot("Saved on keyboard", Tone::Quiet);
        return;
    } else {
        ("Connect keyboard", Some(icons::USB))
    };
    button(label, move || {
        if ui.with(|s| s.connected && (!s.changed() || s.telemetry.read_only)) {
            ui.with_mut(|s| s.navigate(Page::Device));
        } else {
            transfer(ui, ui.with(|s| s.connected), false);
        }
    })
    .kind(ButtonKind::Main)
    .icon_optional(symbol)
    .enabled(ready);
}

fn header(ui: Ui, width: f64) {
    let ready = ui.with(|s| !s.busy && !s.request_read) && !ui.with(|s| s.files.loader_running());
    // Room for the names, the state and the locks on one line.
    if width >= frame::ONE_LINE {
        band(frame::HEADER, move || {
            device(ui, ready);
            state(ui);
            stretch();
            locks(ui, ready);
        });
        return;
    }
    // Two rows: what the keyboard is and does, then its locks.
    band(frame::HEADER, move || {
        device(ui, ready);
        stretch();
        state(ui);
    });
    band(frame::LOCK_ROW, move || locks(ui, ready));
    gap(0., GAP);
}
/// One row of the top section.
fn band(height: f64, content: impl Fn() + 'static) {
    row()
        .modifier(wide().height(Dp(height)))
        .item_spacing(Dp(GAP_L))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(content);
}

/// The places, and the page of the one that shows.
pub(super) fn workspace(ui: Ui, width: f64) {
    use compost_ui::modifier::FocusModifierExt as _;
    let areas = compost_ui::use_context::<shortcuts::Areas>().map(|a| a.get());
    #[cfg(all(target_family = "wasm", feature = "loader-test"))]
    loader_guard::set(ui.with(|s| s.files.loader_running()));
    let page = ui.with(|s| s.page);
    // Macros and the hardware layout are opened from the Device page.
    let at = match page {
        Page::Macros | Page::Layout => Page::Device,
        page => page,
    };
    let places = [
        (Page::Keymap, "Keymap", DittoIcons::KEYBOARD),
        (Page::Behaviour, "Behaviours", icons::BOLT),
        (Page::Typing, "Typing", icons::TITLE),
        (Page::Lighting, "Lighting", icons::PALETTE),
        (Page::Game, "Game mode", icons::SPORTS_ESPORTS),
        (Page::Device, "Device", icons::USB),
        #[cfg(not(target_family = "wasm"))]
        (Page::Ide, "Firmware IDE", DittoIcons::CODE),
    ]
    .map(|(page, name, symbol)| NavPlace::new(page, name, symbol));
    let rail = width >= frame::DESKTOP_FROM;
    let room = width - if rail { frame::RAIL } else { 0. };
    let left = if rail { 0. } else { CARD_PAD };
    let space = (room - left - CARD_PAD).min(PAGE_MAX);
    nav_pages(
        places.into(),
        at,
        move |to: Page| ui.with_mut(|s| s.navigate(to)),
        move |at: Page| {
            let page = match ui.with(|s| s.page) {
                page @ (Page::Macros | Page::Layout) if at == Page::Device => page,
                _ => at,
            };
            // The first tab's hit area extends into the page gutter. Keep
            // the gutter inside the viewport so its hover state isn't clipped.
            let gutter = ditto::VIEW_TAB_INSET;
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .alignment(Alignment::TopCenter)
                .children(move || {
                    column()
                        .modifier(
                            Modifier::new()
                                .width(Dp(space + 2. * gutter.0))
                                .fill_max_height(),
                        )
                        .children(move || {
                            let header_width = space.min(board::WIDEST);
                            boxed()
                                .modifier(wide())
                                .alignment(Alignment::TopCenter)
                                .children(move || {
                                    column()
                                        .modifier(
                                            Modifier::new()
                                                .width(Dp(header_width))
                                                .focus_scope(areas.map(|a| a.device)),
                                        )
                                        .children(move || header(ui, header_width));
                                });
                            compost_ui::key(page as usize, || {
                                // The page's fade would dim the bottom of the independently
                                // scrolling key picker, even when its last row fits.
                                let bar = page == Page::Keymap && width >= frame::DESKTOP_FROM;
                                scroll_column(move || {
                                    boxed()
                                        .modifier(wide().padding_symmetric(gutter, Dp::ZERO))
                                        .children(move || body(ui, page, space));
                                })
                                .kind_optional(bar.then_some(ditto::ScrollKind::Bar))
                                .modifier(wide().weight(1.).focus_scope(areas.map(|a| a.page)))
                            });
                        });
                });
        },
    )
    .modifier(Modifier::new().width(Dp(width)))
    .top(move || {
        icon_button(icons::MEMORY, "Firmware tools", move || {
            ui.with_mut(|s| s.navigate(Page::Update))
        })
        .size(IconSize::Tool)
        .modifier(Modifier::new().focus_scope(areas.map(|a| a.rail)))
        .on(ui.with(|s| s.page == Page::Update))
        .enabled(!ui.with(|s| s.files.loader_running()));
    });
}
