//! Desktop title bar. Compost owns the native frame, edge resize and shutdown.
use super::*;
#[cfg(not(target_family = "wasm"))]
use ditto::TitleWindow;
use ditto::{History, title_bar};
#[cfg(not(target_family = "wasm"))]
use std::rc::Rc;

#[cfg(not(target_family = "wasm"))]
#[path = "keyboard_icon.rs"]
mod keyboard_icon;

pub fn configure(config: &mut CompostConfig) {
    config.window_title = "dittoKEYS".into();
    #[cfg(not(target_family = "wasm"))]
    {
        config.window = config.window.clone().with_app_titlebar();
        config.window.icon = desktop::keyboard_icon();
    }
}

/// The title bar: the program, its pages, and what can be undone.
pub fn bar(ui: Ui) {
    let layout = ui.with(|s| s.busy || s.page == Page::Layout);
    let steps = |undo| {
        let count = if layout {
            0
        } else {
            ui.with(|s| s.history_len(undo))
        };
        (1..=count)
            .map(|n| format!("{n} {}", if n == 1 { "edit" } else { "edits" }))
            .collect::<Vec<_>>()
    };
    let bar = title_bar("dittoKEYS")
        .mark(|| {
            icon(DittoIcons::KEYBOARD)
                .size(Dp(ICON_L))
                .tint(Ditto::colors().primary);
        })
        .menu(move || pages(ui))
        .history(
            History::new(
                steps(true),
                steps(false),
                move |count| restore(ui, true, count),
                move |count| restore(ui, false, count),
            )
            .keys(
                ["Ctrl", "Z"].map(str::to_owned).into(),
                ["Ctrl", "Shift", "Z"].map(str::to_owned).into(),
            ),
        );
    #[cfg(not(target_family = "wasm"))]
    let bar = bar
        .window(remember(|| Rc::new(desktop::Window(ui)) as Rc<dyn TitleWindow>).get())
        .modifier(desktop::system_menu(ui));
    drop(bar);
}
fn pages(ui: Ui) -> Vec<MenuEntry> {
    let (active, running) = ui.with(|s| (s.page, s.files.loader_running()));
    [
        (Page::Keymap, "Keymap"),
        (Page::Behaviour, "Behaviours"),
        (Page::Typing, "Typing"),
        (Page::Lighting, "Lighting"),
        (Page::Game, "Game mode"),
        (Page::Macros, "Macros"),
        (Page::Device, "Device"),
        (Page::Layout, "Hardware layout"),
        #[cfg(not(target_family = "wasm"))]
        (Page::Ide, "Firmware IDE"),
        (Page::Update, "Firmware tools"),
    ]
    .into_iter()
    .map(|(page, name)| {
        MenuItem::new(name, move || ui.with_mut(|s| s.navigate(page)))
            .checked(page == active)
            .enabled(!running)
            .into()
    })
    .collect()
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

#[cfg(not(target_family = "wasm"))]
mod desktop {
    use super::*;
    use compost_ui::{DesktopPlatformContext as Desktop, PluginContext, winit::window::Icon};

    // A plain keyboard silhouette for the desktop task switcher.
    pub(super) fn keyboard_icon() -> Option<Icon> {
        const SIZE: u32 = 32;
        let pixels = super::keyboard_icon::rgba(SIZE);
        Icon::from_rgba(pixels, SIZE, SIZE).ok()
    }
    fn act(action: fn(&Desktop)) {
        if let Some(context) = PluginContext::current() {
            action(context.desktop());
        }
    }
    /// Our window, whose frame Compost owns.
    pub struct Window(pub Ui);
    impl TitleWindow for Window {
        fn maximised(&self) -> bool {
            PluginContext::current().is_some_and(|p| p.window().is_maximized())
        }
        fn minimise(&self) {
            act(Desktop::minimize)
        }
        fn toggle_maximised(&self) {
            act(Desktop::toggle_maximize)
        }
        fn close(&self) {
            // A flash that is running must end first.
            if !self.0.with(|s| s.files.loader_running()) {
                act(Desktop::request_close)
            }
        }
        fn start_move(&self) {
            if let Some(context) = PluginContext::current() {
                let _ = context.window().drag_window();
            }
        }
        fn system_buttons(&self) -> Dp {
            Dp(if cfg!(target_os = "macos") { 72. } else { 0. })
        }
    }
    /// The system's own window menu, under a right press.
    pub fn system_menu(ui: Ui) -> Modifier {
        use compost_ui::{
            CursorEventContent, DownRequirement, PointerEventPass, PressKeyEventType,
            winit::dpi::PhysicalPosition,
        };
        Modifier::new().pointer_input_once(move |mut input| async move {
            while let Some(mut down) = input
                .await_first_down(
                    PointerEventPass::Main,
                    Some(PressKeyEventType::Right),
                    DownRequirement::Unconsumed,
                )
                .await
            {
                let (Some(context), Some(point)) = (PluginContext::current(), down.position) else {
                    continue;
                };
                if matches!(
                    down.change.content,
                    CursorEventContent::Pressed(PressKeyEventType::Right)
                ) && !ui.with(|s| s.files.loader_running())
                {
                    context
                        .window()
                        .show_window_menu(PhysicalPosition::new(point.x, point.y));
                    down.change.consume();
                }
            }
        })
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
        ditto_theme(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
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
                            text(format!("History {undo} {redo}"));
                            if layout {
                                text("Layout open");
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
