mod builder;
mod bundle;
mod connection;
mod controls;
mod descriptor;
mod editor;
mod files;
mod keymap;
mod macro_editor;
mod panels;
mod profiles;
mod via_layout;

use compost_components::{
    ComponentsPackage,
    alignment::{Alignment, CrossAxisAlignment},
    boxed::{box_with_constraints, boxed},
    column::column,
    flow_row::flow_row,
    md3::{
        icon::icon,
        material_icons::{Asset, round},
        modifier::ModifierExt as _,
        scrollable::ScrollableController,
        surface::{SurfaceStyle, surface},
        text::text,
        theme::{MaterialColorScheme, MaterialTheme, material_theme},
    },
    row::row,
    spacer::spacer,
};
use compost_foundation::modifier::ModifierExt as _;
use compost_ui::{
    Color, Dp, EntryPoint, Modifier, State, compost, remember, renderer::CompostConfig,
};
use controls::*;
use editor::{Editor, Page, Target};
use isycat::{Config, DEFAULT, KEYS, LEDS};
type Ui = State<Editor>;

fn finish_transfer(
    e: &mut Editor,
    result: Result<connection::Read, String>,
    apply: bool,
    keep: bool,
) {
    e.busy = false;
    let update = result.and_then(|read| {
        let groups = if keep {
            let translated = read.device.translate_groups(
                &e.info().remap_names,
                e.config.settings.groups,
                read.snapshot.0.settings.groups,
            );
            Some(translated.map_err(|why| {
                format!("{why} Local edits were kept offline. Export your profile before replacing them.")
            })?)
        } else {
            None
        };
        Ok((read, groups))
    });
    match update {
        Ok((read, groups)) => {
            let draft = e.config.clone();
            if let Some(link) = read.link {
                e.link = Some(link);
                e.telemetry = Default::default();
            }
            e.device = Some(read.device);
            let (config, locks, voltage) = read.snapshot;
            e.read(config, locks, voltage);
            if let Some(groups) = groups {
                e.edit(|c| {
                    let active = c.game.active;
                    *c = (*draft).clone();
                    c.game.active = active;
                    c.settings.groups = groups;
                });
                e.load_text(e.text_slot);
                e.status =
                    "Connected. Review your local settings, then select Apply to send them.".into();
            } else {
                e.status = if apply {
                    "Configuration sent"
                } else {
                    "Read from keyboard"
                }
                .into();
            }
        }
        Err(error) => {
            e.status = error;
            e.link = None;
            e.connected = false;
        }
    }
}

fn transfer(state: Ui, apply: bool, keep: bool) {
    let action = state.with_mut(|e| {
        if e.busy {
            return None;
        }
        if !apply && e.changed() && !e.request_read {
            e.request_read = true;
            e.status =
                "You have unsent edits. Choose what to keep when reading the keyboard.".into();
            return None;
        }
        e.busy = true;
        e.status = if apply {
            "Sending configuration…"
        } else {
            "Reading keyboard…"
        }
        .into();
        Some(apply.then(|| (*e.config).clone()))
    });
    if let Some(action) = action {
        connection::start(state, action, move |result| {
            state.with_mut(|e| finish_transfer(e, result, apply, keep));
        });
    }
}

fn header(ui: Ui, width: f64) {
    let e = ui.get();
    if e.page == Page::Layout {
        return files::layout::header(ui);
    }
    let known = e.device.is_some();
    let wide = width >= 900.;
    flow_row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(10.))
        .line_spacing(Dp(5.))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            surface()
                .shape(rounded(15.))
                .style(fill(ACCENT_BG))
                .modifier(size(46., 46.))
                .content_alignment(Alignment::Center)
                .child(|| symbol(round::KEYBOARD_SVG, ACCENT, 26.));
            column()
                .modifier(Modifier::new().width(Dp(if wide { 176. } else { 148. })))
                .children(move || {
                    title(
                        ui.with(|s| {
                            s.device
                                .as_ref()
                                .map_or_else(|| isycat::NAME.to_string(), |d| d.name.clone())
                        }),
                        20.,
                        INK,
                    );
                    title(
                        if e.connected {
                            "isycat  ·  Native HID"
                        } else if known {
                            "isycat  ·  Disconnected"
                        } else {
                            "isycat  ·  Offline preview"
                        },
                        12.,
                        TEAL,
                    );
                });
            let names = [
                "Num",
                "Caps",
                if e.locks & 4 != 0 {
                    "Mic muted"
                } else {
                    "Scroll"
                },
            ];
            for (index, label) in names.into_iter().enumerate() {
                let active = e.locks & (1 << index) != 0;
                badge(
                    label,
                    if active {
                        if index == 2 { 0x5c1a24 } else { ACCENT_BG }
                    } else {
                        PANEL
                    },
                    if active { INK } else { MUTED },
                );
            }
            let storage = if !e.connected {
                None
            } else if e.telemetry.save_failed {
                Some("Save failed")
            } else if e.telemetry.read_only {
                Some("Read-only")
            } else if e.telemetry.pending {
                Some("Saving…")
            } else {
                None
            };
            if wide {
                spacer().modifier(Modifier::new().width(Dp((width - 895.).max(0.))));
                title(
                    if e.busy {
                        "Working…"
                    } else if let Some(message) = storage {
                        message
                    } else if e.changed() {
                        "Unsent edits"
                    } else if e.connected {
                        "In sync"
                    } else {
                        "Offline"
                    },
                    13.,
                    if e.changed() || storage.is_some() {
                        WARN
                    } else {
                        MUTED
                    },
                );
            } else if let Some(message) = storage {
                title(message, 13., WARN);
            }
            for undo in [true, false] {
                let enabled = e.has(undo) && !e.busy;
                icon_button(
                    if undo {
                        round::UNDO_SVG
                    } else {
                        round::REDO_SVG
                    },
                    if undo { "Undo" } else { "Redo" },
                    enabled,
                    move || ui.with_mut(|s| s.history(undo)),
                );
            }
            button(
                if e.connected || e.request_read {
                    "Read"
                } else {
                    "Connect"
                },
                false,
                !e.request_read && !e.busy,
                move || transfer(ui, false, false),
            );
            button(
                "Apply",
                true,
                e.connected && e.changed() && !e.busy && !e.request_read && !e.telemetry.read_only,
                move || transfer(ui, true, false),
            );
            chip("Firmware", e.page == Page::Device, move || {
                ui.with_mut(|s| s.navigate(Page::Device))
            });
        });
}
fn nav(ui: Ui, wide: bool) {
    let active = ui.with(|s| s.page);
    let items = move || {
        for (page, name, asset) in [
            (Page::Keymap, "Keymap", round::KEYBOARD_SVG),
            (Page::Behaviour, "Behaviours", round::TUNE_SVG),
            (Page::Typing, "Typing", round::TEXT_FIELDS_SVG),
            (Page::Lighting, "Lighting", round::PALETTE_SVG),
            (Page::Game, "Game mode", round::SPORTS_ESPORTS_SVG),
            (Page::Device, "Device", round::USB_SVG),
            (Page::Macros, "Macros", round::REPEAT_SVG),
            #[cfg(not(target_family = "wasm"))]
            (Page::Ide, "Firmware IDE", round::CODE_SVG),
            (Page::Layout, "Layout", round::GRID_VIEW_SVG),
        ] {
            let selected = active == page;
            if wide {
                surface()
                    .modifier(size(93., 61.))
                    .shape(rounded(18.))
                    .style(fill(BG))
                    .accessibility_label(name)
                    .content_alignment(Alignment::Center)
                    .on_click(move || ui.with_mut(|s| s.navigate(page)))
                    .child(move || {
                        column()
                            .item_spacing(Dp(4.))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                surface()
                                    .modifier(size(58., 32.))
                                    .shape(rounded(16.))
                                    .style(fill(if selected { ACCENT_BG } else { BG }))
                                    .content_alignment(Alignment::Center)
                                    .child(move || {
                                        symbol(asset, if selected { ACCENT } else { MUTED }, 22.)
                                    });
                                title(name, 12., if selected { INK } else { MUTED });
                            });
                    });
            } else {
                chip(name, selected, move || ui.with_mut(|s| s.navigate(page)))
            }
        }
    };
    if wide {
        let nav_scroll = remember(ScrollableController::new);
        column()
            .modifier(Modifier::new().vertical_scroll(nav_scroll))
            .item_spacing(Dp(7.))
            .children(items);
    } else {
        flow_row()
            .item_spacing(Dp(4.))
            .line_spacing(Dp(5.))
            .children(items);
    }
}
fn body(ui: Ui, width: f64) {
    let e = ui.get();
    let page = e.page;
    column()
        .modifier(Modifier::new().width(Dp(width)))
        .item_spacing(Dp(14.))
        .children(move || {
            if matches!(page, Page::Keymap | Page::Lighting | Page::Game) {
                keymap::stage(ui, width);
            }
            compost_ui::key(page as usize, || match page {
                Page::Keymap => keymap::panel(ui, width),
                _ => panels::show(ui, page, width),
            });
            spacer().modifier(size(1., 16.));
        });
}
#[compost]
fn app() {
    let ui = remember(Editor::default);
    material_theme()
        .theme(|| {
            let mut scheme = MaterialColorScheme::dark();
            scheme.primary = color(ACCENT);
            scheme.on_primary = color(DARK);
            scheme.primary_container = color(ACCENT_BG);
            scheme.surface = color(PANEL);
            scheme.on_surface = color(INK);
            scheme.tertiary = color(TEAL);
            MaterialTheme::from_color_scheme(scheme)
        })
        .child(move || {
            surface()
                .style(fill(BG))
                .modifier(Modifier::new().fill_max_size())
                .content_alignment(Alignment::TopCenter)
                .child(move || {
                    box_with_constraints(move |c: compost_ui::Constraint| {
                        let width = c
                            .width
                            .max
                            .map(|x| Dp::from(x).0)
                            .unwrap_or(1100.)
                            .min(1560.);
                        let margin = if width >= 760. { 18. } else { 8. };
                        let area = width - 2. * margin;
                        let wide = area >= 965.;
                        column()
                            .modifier(
                                Modifier::new()
                                    .width(Dp(width))
                                    .fill_max_height()
                                    .padding_all(Dp(margin)),
                            )
                            .item_spacing(Dp(14.))
                            .children(move || {
                                header(ui, area);
                                let e = ui.get();
                                if e.page != Page::Layout && !e.status.is_empty() {
                                    note(e.status.clone(), if e.busy { TEAL } else { WARN });
                                }
                                if e.page != Page::Layout && e.request_read && !e.busy {
                                    wrap(move || {
                                        chip("Keep local edits", true, move || {
                                            transfer(ui, false, true)
                                        });
                                        chip("Replace with keyboard settings", false, move || {
                                            transfer(ui, false, false)
                                        });
                                        chip("Cancel", false, move || {
                                            ui.with_mut(|s| {
                                                s.request_read = false;
                                                s.status.clear();
                                            })
                                        });
                                    });
                                }
                                row()
                                    .modifier(Modifier::new().weight(1.).fill_max_width())
                                    .item_spacing(Dp(10.))
                                    .children(move || {
                                        if wide {
                                            nav(ui, true)
                                        }
                                        let space = area - if wide { 103. } else { 0. } - 12.;
                                        let scroll =
                                            compost_ui::key(ui.with(|s| s.page as usize), || {
                                                remember(ScrollableController::new)
                                            });
                                        boxed()
                                            .modifier(
                                                Modifier::new()
                                                    .weight(1.)
                                                    .fill_max_height()
                                                    .vertical_scroll(scroll),
                                            )
                                            .children(move || {
                                                column().item_spacing(Dp(12.)).children(
                                                    move || {
                                                        if !wide {
                                                            nav(ui, false)
                                                        }
                                                        body(ui, space)
                                                    },
                                                );
                                            });
                                    });
                            });
                    })
                    .modifier(Modifier::new().fill_max_size())
                    .alignment(Alignment::TopCenter);
                });
        });
}
fn entry() -> EntryPoint {
    let mut config = CompostConfig {
        window_title: "dittoKEYS".into(),
        ..Default::default()
    };
    config.window.initial_inner_size = Some([Dp(1280.), Dp(900.)]);
    config.window.minimum_outer_size = Some([Dp(660.), Dp(550.)]);
    config.web = config.web.with_canvas_id("configurator");
    EntryPoint::new(app)
        .config(config)
        .package(ComponentsPackage)
}
#[cfg(not(target_family = "wasm"))]
fn main() {
    let result = entry().run_desktop();
    builder::shutdown();
    result.expect("open configurator");
}
#[cfg(target_family = "wasm")]
fn main() {}
#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() -> Result<(), wasm_bindgen::JsValue> {
    entry()
        .run_web()
        .map_err(|e| wasm_bindgen::JsValue::from_str(&e.to_string()))
}
#[cfg(test)]
mod transfer_tests {
    use super::*;
    use std::sync::Arc;
    fn device() -> descriptor::Device {
        descriptor::Device::parse(&std::array::from_fn(|i| {
            isycat::descriptor(i as u8).unwrap().to_string()
        }))
        .unwrap()
    }
    fn read(d: descriptor::Device) -> connection::Read {
        let mut c = Config::default();
        c.settings.groups = 0b110000;
        c.game.active = true;
        connection::Read {
            snapshot: (c, 3, 4990),
            device: Arc::new(d),
            link: None,
        }
    }
    #[test]
    fn keep_reorders_local_switches_and_undo_restores_keyboard() {
        let mut e = Editor::default();
        e.edit(|c| c.settings.groups = 1);
        let mut remote = device();
        remote.remap_names.swap(0, 1);
        remote.remap_names.push("new_group".into());
        finish_transfer(&mut e, Ok(read(remote)), false, true);
        assert!(e.connected && e.config.game.active);
        assert_eq!(e.config.settings.groups, 0b100010);
        assert_eq!(e.saved.settings.groups, 0b110000);
        e.history(true);
        assert_eq!(e.config.settings.groups, 0b110000);
        assert!(!e.changed());
    }
    #[test]
    fn failed_replacement_keeps_draft_with_its_descriptor() {
        let mut e = Editor::default();
        let mut previous = device();
        previous.remap_names.swap(0, 1);
        let previous = Arc::new(previous);
        e.device = Some(previous.clone());
        e.edit(|c| c.settings.groups = 1);
        let draft = e.config.clone();
        let mut remote = device();
        let missing = remote.remap_names.remove(1);
        finish_transfer(&mut e, Ok(read(remote)), false, true);
        assert!(e.status.contains(&missing));
        assert!(!e.connected && e.changed());
        finish_transfer(&mut e, Err("Disconnected".into()), false, true);
        assert!(Arc::ptr_eq(e.device.as_ref().unwrap(), &previous));
        assert!(Arc::ptr_eq(&e.config, &draft));
        finish_transfer(&mut e, Ok(read(device())), false, false);
        assert!(!Arc::ptr_eq(e.device.as_ref().unwrap(), &previous));
        assert!(e.connected && !e.changed());
    }
}
#[cfg(all(test, not(target_family = "wasm")))]
#[test]
#[ignore = "Requires a graphics adapter"]
fn preview_snapshot() {
    use compost_ui::headless::{HeadlessConfig, write_png_file};
    let (width, height) = (1280, 900);
    let mut renderer = entry()
        .into_headless(HeadlessConfig {
            width,
            height,
            ..Default::default()
        })
        .unwrap();
    use compost_ui::{MOUSE_POINTER_ID, PressKeyEventType, PxPosition};
    renderer.render_frames(3);
    for (page, x, y, expected) in [
        ("dittoKEYS", 0., 0., "a: A"),
        ("altgr", 225., 116., "a: å"),
        ("fn", 288., 116., "u: USB port"),
        ("custom-usb", 602., 304., "USB Port"),
        ("custom-game", 492., 362., "Toggle game mode"),
        ("behaviour", 57., 166., "Tap/Hold 1: tap    Alt+F23"),
        ("typing", 57., 235., "Save text"),
        ("lighting", 57., 304., "Breathing"),
        ("game", 57., 373., "F1 replacement    Alt+F23"),
        ("device", 57., 442., "Load YAML"),
        ("macros", 57., 508., "Add delay"),
        ("ide", 57., 576., "Custom Rust"),
        ("layout", 57., 644., "Open hardware layout"),
        ("narrow", 57., 100., "a: FX −"),
        ("narrow-behaviour", 130., 129., "Navigation remaps"),
        ("narrow-game", 385., 129., "Game mode"),
        ("narrow-device", 475., 129., "Load YAML"),
        ("narrow-layout", 225., 166., "Open hardware layout"),
    ] {
        if y > 0. {
            let p = PxPosition::from_f32_xy(x, y);
            renderer.pointer_move(MOUSE_POINTER_ID, p);
            renderer.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
            renderer.step_frame();
            renderer.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
            renderer.render_frames(3);
        }
        if page == "narrow" {
            renderer.resize(530, 840);
            renderer.render_frames(3);
        }
        if matches!(page, "behaviour" | "typing" | "layout") {
            let cases: &[(&str, usize, u32, &str)] = if page == "layout" {
                &[
                    ("Layout key f1 row 0 column 1", 1, 1, "Edit f1"),
                    ("Swap matrix positions", 1, 1, "Cancel swap"),
                    (
                        "Layout key esc row 0 column 0",
                        1,
                        1,
                        "Layout key f1 row 0 column 0",
                    ),
                    ("Undo layout", 1, 1, "Layout key f1 row 0 column 1"),
                    ("Matrix", 1, 1, "Layout key esc row 0 column 0"),
                ]
            } else if page == "typing" {
                &[
                    ("Linux", 1, 1, "Ctrl+Shift+U  00E5  Enter"),
                    ("macOS", 1, 1, "Hold Option  00E5"),
                    ("Windows", 1, 1, "Alt + 0229"),
                ]
            } else {
                &[
                    ("Tap once or twice", 2, 1, "Double tap"),
                    ("Press and hold", 1, 16, "Hold   ·"),
                ]
            };
            for &(name, times, frames, expected) in cases {
                let area = renderer
                    .inspect_components()
                    .matching_label(name)
                    .filter_map(|n| n.bounds())
                    .min_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                let p =
                    PxPosition::from_f32_xy(area.x + area.width / 2., area.y + area.height / 2.);
                for _ in 0..times {
                    renderer.pointer_move(MOUSE_POINTER_ID, p);
                    renderer.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                    renderer.render_frames(frames);
                    renderer.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                    renderer.render_frames(2);
                }
                assert!(
                    renderer
                        .inspect_components()
                        .nodes()
                        .iter()
                        .filter_map(|n| n.semantics()?.label.as_deref())
                        .any(|s| s.contains(expected)),
                    "No result from {name}"
                );
            }
        }
        let (width, height) = if page.starts_with("narrow") {
            (530, 840)
        } else {
            (width, height)
        };
        assert!(
            renderer
                .inspect_components()
                .matching_label(expected)
                .next()
                .is_some(),
            "missing {expected} on {page}"
        );
        let pixels = renderer.read_pixels().unwrap();
        assert!(pixels.chunks_exact(4).any(|p| p[0] > 160));
        write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target")
                .join(format!("{page}.png")),
            width,
            height,
            &pixels,
        )
        .unwrap();
        if y == 0. {
            for (from, to, expected) in [("a: A", "s: S", "s: A"), ("B", "a: S", "a: B")] {
                let center = |name: &str| {
                    let r = renderer
                        .inspect_components()
                        .matching_label(name)
                        .filter_map(|n| n.bounds())
                        .max_by(|a, b| a.y.total_cmp(&b.y))
                        .unwrap();
                    PxPosition::from_f32_xy(r.x + r.width / 2., r.y + r.height / 2.)
                };
                let src = center(from);
                let dst = center(to);
                renderer.pointer_move(MOUSE_POINTER_ID, src);
                renderer.pointer_press(MOUSE_POINTER_ID, src, PressKeyEventType::Left);
                renderer.step_frame();
                renderer.pointer_move(MOUSE_POINTER_ID, dst);
                renderer.step_frame();
                renderer.pointer_release(MOUSE_POINTER_ID, dst, PressKeyEventType::Left);
                renderer.render_frames(2);
                renderer.inspect_components().labeled(expected);
            }
        }
    }
}
