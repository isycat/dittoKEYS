//! Desktop title bar. Compost owns the native frame, edge resize and shutdown.
use super::*;

pub fn configure(config: &mut CompostConfig) {
    config.window_title = "dittoKEYS".into();
    #[cfg(not(target_family = "wasm"))]
    {
        config.window = config.window.clone().with_app_titlebar();
        config.window.icon = desktop::keyboard_icon();
    }
}

#[cfg(target_family = "wasm")]
pub fn bar(_: Ui) {}
#[cfg(not(target_family = "wasm"))]
pub use desktop::bar;

#[cfg(not(target_family = "wasm"))]
mod desktop {
    use super::*;
    use compost_components::{
        md3::menus::{MenuController, MenuPlacement, menu_anchor, menu_item},
        shape_def::{RoundedCorner, Shape},
    };
    use compost_ui::{PluginContext, winit::window::Icon};
    const FRAME: u32 = 0x202127;
    const CONTROL: u32 = 0xd9d9e3;
    const HEIGHT: f64 = 48.;

    // A plain keyboard silhouette for the desktop task switcher.
    pub(super) fn keyboard_icon() -> Option<Icon> {
        const SIZE: u32 = 32;
        let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
        for y in 6..26 {
            for x in 1..31 {
                let corner = (x == 1 || x == 30) && (y == 6 || y == 25);
                if corner {
                    continue;
                }
                let border = !(3..29).contains(&x) || !(8..24).contains(&y);
                let keys = (5..27).contains(&x)
                    && (9..19).contains(&y)
                    && (x - 5) % 4 < 2
                    && (y - 9) % 4 < 2;
                let space = (9..23).contains(&x) && (21..23).contains(&y);
                let i = ((y * SIZE + x) * 4) as usize;
                pixels[i..i + 4].copy_from_slice(if border || keys || space {
                    &[188, 177, 241, 255]
                } else {
                    &[32, 33, 39, 255]
                });
            }
        }
        Icon::from_rgba(pixels, SIZE, SIZE).ok()
    }

    fn control(
        icon: Asset,
        label: &'static str,
        width: f64,
        sz: f64,
        enabled: bool,
        action: impl Fn() + Send + Sync + 'static,
    ) {
        surface()
            .modifier(size(width, HEIGHT - 4.))
            .shape(rounded(8.))
            .style(fill(FRAME))
            .accessibility_label(label)
            .enabled(enabled)
            .content_alignment(Alignment::Center)
            .on_click(action)
            .child(move || symbol(icon, if enabled { CONTROL } else { 0x686972 }, sz));
    }
    fn main_menu(ui: Ui) {
        let controller = remember(MenuController::new);
        menu_anchor()
            .controller(controller)
            .container_color(color(HIGH))
            .shape(rounded(16.))
            .max_height(compost_ui::Px::from(Dp(498.)))
            .placement(MenuPlacement::BelowStart)
            .anchor_content(move || {
                control(round::MENU_SVG, "Main menu", 42., 21., true, move || {
                    controller.with_mut(MenuController::toggle)
                });
            })
            .menu_content(move |menu| {
                let active = ui.with(|s| s.page);
                for (page, label) in [
                    (Page::Keymap, "Keymap"),
                    (Page::Behaviour, "Behaviours"),
                    (Page::Typing, "Typing"),
                    (Page::Lighting, "Lighting"),
                    (Page::Game, "Game mode"),
                    (Page::Macros, "Macros"),
                    (Page::Device, "Device"),
                    (Page::Layout, "Hardware layout"),
                    (Page::Ide, "Firmware IDE"),
                    (Page::Update, "Update firmware"),
                ] {
                    menu_item()
                        .menu(menu)
                        .label(label)
                        .selected(active == page)
                        .height(Dp(38.))
                        .on_click(move || ui.with_mut(|s| s.navigate(page)));
                }
            });
    }
    fn restore(ui: Ui, undo: bool, count: usize) {
        ui.with_mut(|s| {
            if !s.busy && s.page != Page::Layout && count <= s.history_len(undo) {
                for _ in 0..count {
                    s.history(undo)
                }
            }
        })
    }
    fn history(ui: Ui, undo: bool) {
        let controller = remember(MenuController::new);
        let count = ui.with(|s| {
            if s.busy || s.page == Page::Layout {
                0
            } else {
                s.history_len(undo)
            }
        });
        let label = if undo { "Undo" } else { "Redo" };
        control(
            if undo {
                round::UNDO_SVG
            } else {
                round::REDO_SVG
            },
            label,
            34.,
            21.,
            count > 0,
            move || restore(ui, undo, 1),
        );
        menu_anchor()
            .controller(controller)
            .container_color(color(HIGH))
            .shape(rounded(16.))
            .placement(MenuPlacement::BelowEnd)
            .anchor_content(move || {
                control(
                    round::KEYBOARD_ARROW_DOWN_SVG,
                    if undo { "Undo history" } else { "Redo history" },
                    25.,
                    16.,
                    count > 0,
                    move || controller.with_mut(MenuController::toggle),
                );
            })
            .menu_content(move |menu| {
                for n in 1..=count {
                    menu_item()
                        .menu(menu)
                        .label(format!(
                            "{label} {n} {}",
                            if n == 1 { "edit" } else { "edits" }
                        ))
                        .height(Dp(36.))
                        .on_click(move || restore(ui, undo, n));
                }
            });
    }
    fn window_action(action: fn(&compost_ui::DesktopPlatformContext)) {
        if let Some(context) = PluginContext::current() {
            action(context.desktop());
        }
    }
    fn window_buttons() {
        use compost_ui::DesktopPlatformContext as Desktop;
        let maximized = PluginContext::current().is_some_and(|p| p.window().is_maximized());
        control(round::REMOVE_SVG, "Minimize", 46., 20., true, || {
            window_action(Desktop::minimize)
        });
        control(
            if maximized {
                round::FILTER_NONE_SVG
            } else {
                round::CROP_SQUARE_SVG
            },
            if maximized { "Restore" } else { "Maximize" },
            46.,
            18.,
            true,
            || window_action(Desktop::toggle_maximize),
        );
        control(round::CLOSE_SVG, "Close", 46., 20., true, || {
            window_action(Desktop::request_close)
        });
    }

    fn caption(modifier: Modifier) -> Modifier {
        use compost_ui::{
            CursorEventContent, DownRequirement, PointerEventPass, PressKeyEventType,
            winit::dpi::PhysicalPosition,
        };
        use std::time::{Duration, Instant};
        if cfg!(target_os = "macos") {
            return modifier.window_drag_region();
        }
        modifier.pointer_input_once(|mut input| async move {
            let mut last: Option<(Instant, f64, f64)> = None;
            while let Some(mut down) = input
                .await_first_down(PointerEventPass::Main, None, DownRequirement::Unconsumed)
                .await
            {
                let (Some(ctx), Some(point)) = (PluginContext::current(), down.position) else {
                    continue;
                };
                let window = ctx.window();
                let (x, y) = (f64::from(point.x), f64::from(point.y));
                match down.change.content {
                    CursorEventContent::Pressed(PressKeyEventType::Right) => {
                        last = None;
                        window.show_window_menu(PhysicalPosition::new(x, y));
                    }
                    CursorEventContent::Pressed(PressKeyEventType::Left) => {
                        // Compare screen locations, so clicking again after moving the window is a new drag.
                        let (x, y) = window
                            .inner_position()
                            .map_or((x, y), |p| (x + f64::from(p.x), y + f64::from(p.y)));
                        if last.take().is_some_and(|(at, px, py)| {
                            at.elapsed() <= Duration::from_millis(450)
                                && (x - px).hypot(y - py) <= 5. * window.scale_factor()
                        }) {
                            ctx.desktop().toggle_maximize();
                        } else {
                            last = Some((Instant::now(), x, y));
                            down.drag_window();
                        }
                    }
                    _ => continue,
                }
                down.block_cursor();
                down.change.consume();
            }
        })
    }

    pub fn bar(ui: Ui) {
        let top = RoundedCorner::relative(0., Dp(10.), 2.);
        let bottom = RoundedCorner::relative(0., Dp(0.), 2.);
        surface()
            .modifier(Modifier::new().fill_max_width().height(Dp(HEIGHT)))
            .shape(Shape::RoundedRectangle {
                top_left: top,
                top_right: top,
                bottom_left: bottom,
                bottom_right: bottom,
            })
            .style(SurfaceStyle::FilledOutlined {
                fill_color: color(FRAME),
                border_color: color(0x121318),
                border_width: Dp(1.),
            })
            .child(move || {
                row()
                    .modifier(
                        Modifier::new()
                            .fill_max_size()
                            .padding_symmetric(Dp(4.), Dp(2.)),
                    )
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        row()
                            .modifier(
                                caption(Modifier::new().fill_max_height()).padding_symmetric(
                                    Dp(if cfg!(target_os = "macos") { 80. } else { 10. }),
                                    Dp(0.),
                                ),
                            )
                            .item_spacing(Dp(8.))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(|| {
                                symbol(round::KEYBOARD_SVG, ACCENT, 23.);
                                weighted("dittoKEYS", 15., MUTED, 400);
                            });
                        main_menu(ui);
                        spacer().modifier(caption(Modifier::new().weight(1.).fill_max_height()));
                        history(ui, true);
                        history(ui, false);
                        if !cfg!(target_os = "macos") {
                            spacer().modifier(caption(size(12., HEIGHT - 4.)));
                            window_buttons();
                        }
                    });
            });
    }
}
#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use compost_ui::{
        MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
        headless::{HeadlessConfig, write_png_file},
    };
    #[compost]
    fn host_editor() {
        let ui = remember(|| {
            let mut s = Editor::default();
            s.edit(|c| c.nkro = !c.nkro);
            s.edit(|c| c.extra_port = !c.extra_port);
            s
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || {
                surface()
                    .modifier(Modifier::new().fill_max_size())
                    .style(fill(BG))
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_size())
                            .children(move || {
                                bar(ui);
                                let (undo, redo, layout) = ui.with(|s| {
                                    (
                                        s.history_len(true),
                                        s.history_len(false),
                                        s.page == Page::Layout,
                                    )
                                });
                                title(format!("History {undo} {redo}"), 14., INK);
                                if layout {
                                    title("Layout open", 14., INK);
                                }
                            });
                    });
            });
    }
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn title_bar_actions() {
        let (width, height) = (1141, 650);
        let mut renderer = EntryPoint::new(host_editor)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width,
                height,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(3);
        for (page, action, expected) in [
            ("titlebar", "", "History 2 0"),
            ("undo-menu", "Undo history", "Undo 2 edits"),
            ("undo-two", "Undo 2 edits", "History 0 2"),
            ("redo-one", "Redo", "History 1 1"),
            ("main-menu", "Main menu", "Hardware layout"),
            ("layout-open", "Hardware layout", "Layout open"),
        ] {
            if !action.is_empty() {
                let bounds = renderer
                    .inspect_components()
                    .matching_label(action)
                    .filter_map(|n| n.bounds())
                    .next()
                    .unwrap_or_else(|| panic!("missing {action}"));
                let p = PxPosition::from_f32_xy(
                    bounds.x + bounds.width / 2.,
                    bounds.y + bounds.height / 2.,
                );
                renderer.pointer_move(MOUSE_POINTER_ID, p);
                renderer.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                renderer.step_frame();
                renderer.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
                renderer.render_frames(8);
            }
            write_png_file(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../target/{page}.png")),
                width,
                height,
                &renderer.read_pixels().unwrap(),
            )
            .unwrap();
            // Menu rows and their text both expose the accessible label.
            assert!(
                renderer
                    .inspect_components()
                    .matching_label(expected)
                    .next()
                    .is_some(),
                "missing {expected} after {action}"
            );
        }
    }
}
