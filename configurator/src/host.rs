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
        canvas::{CanvasPaint, DrawScope, canvas},
        md3::menus::{MenuController, MenuPlacement, menu_anchor, menu_item},
        shape_def::{RoundedCorner, Shape},
    };
    use compost_ui::{PluginContext, winit::window::Icon};
    const FRAME: u32 = 0x1f2026;
    const CONTROL: u32 = 0xa3a7b3;
    const HEIGHT: f64 = 40.;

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

    // The title bar uses dittoCAD's TabbedTitleBar measurements. Its compact
    // controls use a 24-unit grid with round caps and 1.8-unit strokes.
    #[derive(Clone, Copy, PartialEq)]
    enum Glyph {
        Menu,
        Undo,
        Redo,
        Down,
        Minimize,
        Maximize,
        Restore,
        Close,
    }

    impl Glyph {
        fn dimensions(self) -> (f64, f64, f64) {
            match self {
                Self::Menu => (32., 32., 16.),
                Self::Undo | Self::Redo => (24., 24., 16.),
                Self::Down => (14., 24., 10.),
                _ => (34., HEIGHT, 20.),
            }
        }
        fn paint(self, scope: DrawScope, tint: Color) {
            let side = scope.width;
            let unit = side / 24.;
            // Use filled quads for precise widths at fractional pixel scales.
            let line = |x: f32, y: f32, x2: f32, y2: f32, w: f32| {
                let len = (x2 - x).hypot(y2 - y);
                let dx = (y2 - y) * w / (2. * len);
                let dy = (x - x2) * w / (2. * len);
                scope.draw_polygon(
                    &[
                        [x + dx, y + dy],
                        [x2 + dx, y2 + dy],
                        [x2 - dx, y2 - dy],
                        [x - dx, y - dy],
                    ],
                    tint,
                );
            };
            let stroke = |x: f32, y: f32, x2: f32, y2: f32| {
                line(x * unit, y * unit, x2 * unit, y2 * unit, 1.8 * unit);
                for point in [[x * unit, y * unit], [x2 * unit, y2 * unit]] {
                    scope.draw_circle(point, 0.9 * unit, tint)
                }
            };
            let square = |x: f32, y: f32, size: f32| {
                stroke(x, y, x + size, y);
                stroke(x + size, y, x + size, y + size);
                stroke(x + size, y + size, x, y + size);
                stroke(x, y + size, x, y);
            };
            match self {
                Self::Menu => {
                    for y in [7., 12., 17.] {
                        stroke(4., y, 20., y)
                    }
                }
                Self::Down => {
                    stroke(6., 9.5, 12., 15.5);
                    stroke(12., 15.5, 18., 9.5);
                }
                Self::Undo | Self::Redo => {
                    let undo = self == Self::Undo;
                    let flip = |x: f32| if undo { x } else { 24. - x };
                    stroke(flip(9.), 14.5, flip(4.), 9.5);
                    stroke(flip(4.), 9.5, flip(9.), 4.5);
                    stroke(flip(4.), 9.5, flip(15.), 9.5);
                    scope.draw_arc(
                        [if undo { 10. } else { 4. } * unit, 9.5 * unit],
                        [10. * unit; 2],
                        -90.,
                        if undo { 180. } else { -180. },
                        false,
                        CanvasPaint::stroke(tint, 1.8 * unit),
                    );
                    stroke(flip(15.), 19.5, flip(12.), 19.5);
                }
                Self::Minimize => stroke(6., 12.5, 18., 12.5),
                Self::Maximize => square(6.5, 6.5, 11.),
                Self::Restore => {
                    square(6.5, 9.5, 8.);
                    stroke(9.5, 9.5, 9.5, 6.5);
                    stroke(9.5, 6.5, 17.5, 6.5);
                    stroke(17.5, 6.5, 17.5, 14.5);
                    stroke(17.5, 14.5, 14.5, 14.5);
                }
                Self::Close => {
                    stroke(6.5, 6.5, 17.5, 17.5);
                    stroke(17.5, 6.5, 6.5, 17.5);
                }
            }
        }
    }

    fn control(
        glyph: Glyph,
        label: &'static str,
        enabled: bool,
        selected: bool,
        action: impl Fn() + Send + Sync + 'static,
    ) {
        use compost_foundation::modifier::{ClickableArgs, InteractionState};
        let interaction = remember(InteractionState::new);
        let (width, height, icon) = glyph.dimensions();
        let hot =
            enabled && interaction.with(|s| s.is_hovered() || s.is_pressed() || s.is_focused());
        let (bg, ink) = if !enabled {
            (FRAME, 0x5a5e6a)
        } else if selected {
            (0x42405a, ACCENT)
        } else if hot && glyph == Glyph::Close {
            (0xc42b1c, 0xffffff)
        } else if hot {
            (0x2a2c35, 0xe4e6ec)
        } else {
            (FRAME, CONTROL)
        };
        // A default Material button enforces a 48 dp hit target, wider than
        // the adjacent history chevrons. Keep these native-size hit areas.
        surface()
            .modifier(size(width, height).clickable(ClickableArgs {
                label: Some(label.into()),
                enabled,
                interaction_state: Some(interaction),
                on_click: action.into(),
                ..Default::default()
            }))
            .style(fill(bg))
            .shape(rounded(if height == HEIGHT { 0. } else { 4. }))
            .content_alignment(Alignment::Center)
            .child(move || {
                canvas(move |scope: DrawScope| glyph.paint(scope, color(ink)))
                    .modifier(size(icon, icon));
            });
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
                control(
                    Glyph::Menu,
                    "Main menu",
                    true,
                    controller.with(MenuController::is_open),
                    move || controller.with_mut(MenuController::toggle),
                );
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
            if undo { Glyph::Undo } else { Glyph::Redo },
            label,
            count > 0,
            false,
            move || restore(ui, undo, 1),
        );
        menu_anchor()
            .controller(controller)
            .container_color(color(HIGH))
            .shape(rounded(16.))
            .placement(MenuPlacement::BelowEnd)
            .anchor_content(move || {
                control(
                    Glyph::Down,
                    if undo { "Undo history" } else { "Redo history" },
                    count > 0,
                    controller.with(MenuController::is_open),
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
        control(Glyph::Minimize, "Minimize", true, false, || {
            window_action(Desktop::minimize)
        });
        control(
            if maximized {
                Glyph::Restore
            } else {
                Glyph::Maximize
            },
            if maximized { "Restore" } else { "Maximize" },
            true,
            false,
            || window_action(Desktop::toggle_maximize),
        );
        control(Glyph::Close, "Close", true, false, || {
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
            .modifier(Modifier::new().fill_max_width().height(Dp(HEIGHT + 1.)))
            .shape(Shape::RoundedRectangle {
                top_left: top,
                top_right: top,
                bottom_left: bottom,
                bottom_right: bottom,
            })
            .style(SurfaceStyle::FilledOutlined {
                fill_color: color(FRAME),
                border_color: color(0x2a2c35),
                border_width: Dp(1.),
            })
            .child(move || {
                row()
                    .modifier(
                        Modifier::new()
                            .fill_max_size()
                            .padding_symmetric(Dp(1.), Dp(0.)),
                    )
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        row()
                            .modifier(caption(Modifier::new().fill_max_height()))
                            .item_spacing(Dp(8.))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(|| {
                                spacer().modifier(size(
                                    if cfg!(target_os = "macos") { 72. } else { 4. },
                                    1.,
                                ));
                                symbol(round::KEYBOARD_SVG, ACCENT, 16.);
                                weighted("dittoKEYS", 11., CONTROL, 400);
                            });
                        spacer().modifier(caption(size(8., HEIGHT)));
                        main_menu(ui);
                        spacer().modifier(caption(Modifier::new().weight(1.).fill_max_height()));
                        history(ui, true);
                        history(ui, false);
                        if !cfg!(target_os = "macos") {
                            spacer().modifier(caption(size(8., HEIGHT)));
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
        let (width, height) = (1141, 900);
        let mut renderer = EntryPoint::new(host_editor)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width,
                height,
                scale_factor: 1.5,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(3);
        #[cfg(target_os = "windows")]
        {
            let tree = renderer.inspect_components();
            let rect = |name| tree.matching_label(name).find_map(|n| n.bounds()).unwrap();
            let close = rect("Close");
            assert_eq!(close.width, 51.);
            assert_eq!(close.height, 60.);
            assert_eq!(close.x - rect("Minimize").x, 102.);
        }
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
