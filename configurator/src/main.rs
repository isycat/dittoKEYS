#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod builder;
mod bundle;
mod connection;
mod controls;
mod descriptor;
mod device;
mod editor;
mod files;
#[cfg(all(test, not(target_family = "wasm")))]
mod firmware_screen;
mod keymap;
#[cfg(all(target_family = "wasm", feature = "loader-test"))]
mod loader_guard;
mod macro_editor;
mod motion;
#[cfg(all(windows, debug_assertions, not(test)))]
mod monitor;
mod panels;
#[cfg(all(test, not(target_family = "wasm")))]
mod performance;
#[cfg(all(test, not(target_family = "wasm")))]
mod position;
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
    _apply: bool,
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
            e.files.keyboard_read();
            if let Some(groups) = groups {
                e.edit(|c| {
                    let active = c.game.active;
                    *c = (*draft).clone();
                    c.game.active = active;
                    c.settings.groups = groups;
                });
                e.load_text(e.text_slot);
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
        if e.busy || e.files.loader_running() {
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

mod host;
mod shell;
mod shortcuts;
use shell::{header, nav};
fn body(ui: Ui, width: f64) {
    let page = ui.with(|s| s.page);
    column()
        .modifier(Modifier::new().width(Dp(width)))
        .item_spacing(Dp(16.))
        .children(move || {
            if matches!(
                page,
                Page::Keymap | Page::Lighting | Page::Game | Page::Behaviour | Page::Typing
            ) {
                keymap::stage(ui, width);
            }
            compost_ui::key(page as usize, || match page {
                Page::Keymap => keymap::panel(ui, width),
                _ => panels::show(ui, page, width),
            });
            spacer().modifier(size(1., 16.));
        });
}
fn workspace(ui: Ui, width: f64) {
    let margin = (width * 0.015).max(16.);
    #[cfg(all(target_family = "wasm", feature = "loader-test"))]
    loader_guard::set(ui.with(|s| s.files.loader_running()));
    let wide = width >= 900.;
    // The rail begins at the window frame. Only the editor column
    // reserves vertical space for the device and transfer controls.
    let editor_width = width - if wide { 96. } else { 0. };
    let space = editor_width - margin - if wide { 0. } else { margin };
    row()
        .modifier(Modifier::new().width(Dp(width)).fill_max_height())
        .children(move || {
            if wide {
                nav(ui, true);
            }
            column()
                .modifier(Modifier::new().weight(1.).fill_max_height())
                .children(move || {
                    header(ui, editor_width, wide);
                    row()
                        .modifier(Modifier::new().weight(1.).fill_max_width())
                        .children(move || {
                            if !wide {
                                spacer().modifier(size(margin, 1.));
                            }
                            let scroll = compost_ui::key(ui.with(|s| s.page as usize), || {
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
                                    column().item_spacing(Dp(12.)).children(move || {
                                        if !wide {
                                            nav(ui, false)
                                        }
                                        body(ui, space)
                                    });
                                });
                            spacer().modifier(size(margin, 1.));
                        });
                });
        });
}

#[compost]
fn app() {
    #[cfg(all(windows, debug_assertions, not(test)))]
    monitor::check();
    // The browser renderer has only Roboto and no system fallback for
    // arrows, Shift, Enter or transparent key legends. Register the bundled
    // Inter face once per session, before the first text measurement.
    #[cfg(target_family = "wasm")]
    let _fallback = remember(|| {
        compost_components::md3::text::write_font_system()
            .db_mut()
            .load_font_data(include_bytes!("../fonts/Inter-Regular.ttf").to_vec());
    });
    let ui = remember(Editor::default);
    shortcuts::install(ui);
    material_theme()
        .theme(|| {
            let mut scheme = MaterialColorScheme::dark();
            scheme.primary = color(ACCENT);
            scheme.on_primary = color(DARK);
            scheme.primary_container = color(ACCENT_BG);
            scheme.on_primary_container = color(0xe4ddff);
            scheme.secondary_container = color(0x37364b);
            scheme.on_secondary_container = color(0xe4ddff);
            scheme.outline = color(0x76748d);
            scheme.outline_variant = color(0x363545);
            scheme.on_surface_variant = color(MUTED);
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
                    column()
                        .modifier(Modifier::new().fill_max_size())
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            host::bar(ui);
                            box_with_constraints(move |c: compost_ui::Constraint| {
                                let width = c
                                    .width
                                    .max
                                    .map(|x| Dp::from(x).0)
                                    .unwrap_or(1100.)
                                    .min(1560.);
                                workspace(ui, width);
                            })
                            .modifier(Modifier::new().weight(1.).fill_max_width())
                            .alignment(Alignment::TopCenter);
                        });
                });
        });
}
fn entry() -> EntryPoint {
    let mut config = CompostConfig::default();
    config.window.initial_inner_size = Some([Dp(1280.), Dp(900.)]);
    config.window.minimum_outer_size = Some([Dp(660.), Dp(550.)]);
    config.web = config.web.with_canvas_id("configurator");
    host::configure(&mut config);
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
    fn successful_read_and_apply_leave_device_feedback_in_the_header() {
        for apply in [false, true] {
            let mut editor = Editor::default();
            editor.status = "Reading keyboard…".into();
            finish_transfer(&mut editor, Ok(read(device())), apply, false);
            assert!(editor.connected && editor.status.is_empty());
        }
    }
    #[cfg(not(target_family = "wasm"))]
    mod feedback {
        use super::*;
        use compost_ui::{MOUSE_POINTER_ID, PressKeyEventType, PxPosition, headless::*};

        fn fixture(choose: bool) {
            let ui = remember(move || {
                let mut e = Editor::default();
                if choose {
                    e.request_read = true;
                    e.status = "Choose which settings to keep".into();
                } else {
                    finish_transfer(
                        &mut e,
                        Err("Keyboard disconnected. Reconnect to continue.".into()),
                        false,
                        false,
                    );
                }
                e
            });
            material_theme()
                .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
                .child(move || {
                    surface()
                        .style(fill(BG))
                        .modifier(Modifier::new().fill_max_size())
                        .child(move || workspace(ui, 1120.));
                });
        }
        #[compost]
        fn disconnected() {
            fixture(false);
        }
        #[compost]
        fn choosing() {
            fixture(true);
        }

        #[test]
        #[ignore = "Requires a graphics adapter"]
        fn device_feedback_preserves_keyboard_position() {
            for (entry, name, dismiss) in [
                (EntryPoint::new(disconnected), "error", "Dismiss"),
                (EntryPoint::new(choosing), "edits", "Cancel"),
            ] {
                let mut r = entry
                    .package(ComponentsPackage)
                    .into_headless(HeadlessConfig {
                        width: 1120,
                        height: 720,
                        scale_factor: 1.,
                        ..Default::default()
                    })
                    .unwrap();
                r.render_frames(6);
                write_png_file(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join(format!("../target/device-feedback-{name}.png")),
                    1120,
                    720,
                    &r.read_pixels().unwrap(),
                )
                .unwrap();
                let bounds = |r: &HeadlessRenderer, label: &str| {
                    let b = r
                        .inspect_components()
                        .matching_label(label)
                        .find_map(|n| n.bounds())
                        .unwrap_or_else(|| panic!("Missing {label}"));
                    [b.x, b.y, b.width, b.height]
                };
                let before = bounds(&r, "a: A");
                let [x, y, w, h] = bounds(&r, dismiss);
                let [_, dy, _, dh] = bounds(&r, "Device settings");
                assert!((y + h / 2. - dy - dh / 2.).abs() <= 2.);
                let p = PxPosition::from_f32_xy(x + w / 2., y + h / 2.);
                r.pointer_move(MOUSE_POINTER_ID, p);
                r.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                r.step_frame();
                r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                r.render_frames(4);
                assert!(
                    r.inspect_components()
                        .matching_label(dismiss)
                        .next()
                        .is_none()
                );
                assert_eq!(before, bounds(&r, "a: A"));
            }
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
    macro_rules! center {
        ($name:expr) => {{
            let name = $name;
            let mut point = None;
            for _ in 0..5 {
                let b = renderer
                    .inspect_components()
                    .matching_label(name)
                    .filter_map(|n| n.bounds())
                    .min_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap_or_else(|| panic!("missing control {name}"));
                let x = b.x + b.width / 2.;
                let y = b.y + b.height / 2.;
                if (0.0..width as f32).contains(&x) && (0.0..height as f32).contains(&y) {
                    point = Some(PxPosition::from_f32_xy(x, y));
                    break;
                }
                let pos = PxPosition::from_f32_xy(112., 520.);
                renderer.pointer_move(MOUSE_POINTER_ID, pos);
                renderer.pointer_scroll(
                    MOUSE_POINTER_ID,
                    pos,
                    0.,
                    if y < 0. { 235. } else { -235. },
                );
                renderer.render_frames(25);
            }
            point.unwrap_or_else(|| panic!("control outside viewport: {name}"))
        }};
    }
    for (page, clicks, expected) in [
        ("dittoKEYS", "", "a: A"),
        ("altgr", "AltGr", "a: å"),
        ("fn", "Fn", "u: USB port"),
        ("custom-usb", "u: USB port", "USB Port"),
        ("custom-game", "g: Game", "Toggle game mode"),
        ("behaviour", "Behaviours", "Navigation remaps"),
        ("typing", "Typing", "Save text"),
        ("lighting", "Lighting", "Breathing"),
        ("game", "Game mode", "F1 replacement    Alt+F23"),
        ("device", "Device", "Load YAML"),
        ("macros", "Macros", "Add delay"),
        ("ide", "Firmware IDE", "Custom Rust"),
        ("update", "Firmware tools", "New firmware"),
        ("layout", "Device|Hardware layout", "Open hardware layout"),
        ("narrow", "Keymap", "a: FX −"),
        ("narrow-behaviour", "Behaviours", "Navigation remaps"),
        ("narrow-typing", "Typing", "Save text"),
        ("narrow-lighting", "Lighting", "Breathing"),
    ] {
        for name in clicks.split('|').filter(|v| !v.is_empty()) {
            let p = center!(name);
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
        if page == "update" {
            let snapshot = renderer.inspect_components();
            assert!(snapshot.matching_label("Advanced options").next().is_some());
            assert!(snapshot.matching_label("Simulate update").next().is_none());
            #[cfg(bundled)]
            assert!(
                snapshot
                    .matching_label("Save firmware .bin")
                    .next()
                    .is_none()
            );
        }
        if matches!(page, "altgr" | "behaviour" | "typing" | "layout") {
            let cases: &[(&str, usize, u32, &str)] = if page == "altgr" {
                &[
                    ("Fall through to · Base", 1, 1, "Chain"),
                    ("Also hold · AltGr", 1, 1, "Nothing"),
                    ("Also hold · AltGr", 1, 1, "Chain"),
                ]
            } else if page == "layout" {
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
                    ("Pause tap dance", 1, 1, "Tap once or twice"),
                    ("Tap once or twice", 2, 1, "Double tap"),
                    ("Tap/Hold keys", 1, 1, "Press and hold"),
                    ("Press and hold", 1, 16, "Hold   ·"),
                ]
            };
            for &(name, times, frames, expected) in cases {
                let p = center!(name);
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
        if page == "dittoKEYS" {
            use compost_ui::{
                KeyboardEvent,
                winit::{
                    event::ElementState,
                    keyboard::{KeyCode, NamedKey, PhysicalKey},
                },
            };
            let mut press = KeyboardEvent::named(NamedKey::Pause, ElementState::Pressed);
            press.physical_key = PhysicalKey::Code(KeyCode::Pause);
            renderer.inject_key_event(press.clone());
            press.state = ElementState::Released;
            renderer.inject_key_event(press);
            renderer.render_frames(3);
            renderer.inspect_components().labeled("Assign to Pause");
            for (from, to, expected) in [("a: A", "s: S", "s: A"), ("Assign B", "a: S", "a: B")] {
                let src = center!(from);
                let dst = center!(to);
                renderer.pointer_move(MOUSE_POINTER_ID, src);
                renderer.pointer_press(MOUSE_POINTER_ID, src, PressKeyEventType::Left);
                renderer.step_frame();
                renderer.pointer_move(MOUSE_POINTER_ID, dst);
                renderer.step_frame();
                renderer.pointer_release(MOUSE_POINTER_ID, dst, PressKeyEventType::Left);
                renderer.render_frames(2);
                renderer.inspect_components().labeled(expected);
                if from == "Assign B" {
                    let pos = PxPosition::from_f32_xy(112., 520.);
                    renderer.pointer_scroll(MOUSE_POINTER_ID, pos, 0., 1600.);
                    renderer.render_frames(25);
                }
            }
        }
    }
}
