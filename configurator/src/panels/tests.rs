use super::*;
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, write_png_file},
};

#[compost]
fn preview() {
    let ui = remember(|| {
        let mut e = Editor::default();
        e.edit(|c| c.light.hsv = [0, 255, 255]);
        e.navigate(Page::Behaviour);
        e
    });
    material_theme()
        .theme(|| MaterialTheme::from_color_scheme(scheme()))
        .child(move || {
            surface()
                .modifier(Modifier::new().fill_max_size())
                .style(fill(BG))
                .child(move || {
                    column()
                        .modifier(Modifier::new().padding_all(Dp(12.)))
                        .item_spacing(Dp(12.))
                        .children(move || {
                            let page = ui.with(|s| s.page);
                            row().children(move || {
                                for (label, target) in
                                    [("Lighting", Page::Lighting), ("Game mode", Page::Game)]
                                {
                                    chip(label, page == target, move || {
                                        ui.with_mut(|s| s.navigate(target))
                                    });
                                }
                            });
                            compost_ui::key(page as usize, || {
                                row().children(move || toolbar(ui, page, 1080.));
                                if ui.with(|s| s.painting()) {
                                    paint_tools(ui);
                                }
                                show(ui, page, 1080.);
                            });
                        });
                });
        });
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn interactions() {
    let (width, height) = (1104, 1000);
    let mut renderer = EntryPoint::new(preview)
        .package(ComponentsPackage)
        .into_headless(HeadlessConfig {
            width,
            height,
            ..Default::default()
        })
        .unwrap();
    renderer.render_frames(3);
    for (page, action, expected, clicks, frames) in [
        ("remaps", "", "PC receives", 0, 0),
        ("dance", "Pause tap dance", "Tap once or twice", 1, 1),
        ("double", "Tap once or twice", "Double tap", 2, 1),
        ("hold", "Tap/Hold keys", "Press and hold", 1, 1),
        ("held", "Press and hold", "Hold   ·", 1, 16),
        ("effects", "Lighting", "Breathing", 1, 1),
        ("picker", "Effect colour", "Effect colour red", 1, 1),
        (
            "brightness",
            "Effect colour LED brightness",
            "Breathing",
            1,
            1,
        ),
        ("closed", "Effect colour", "A 128", 1, 1),
        ("reactive", "Reactive", "Click the keyboard", 1, 1),
        ("paint", "Paint keys", "Paint colour red", 1, 1),
        ("brush", "Colour 3", "Clear all paint", 1, 1),
        ("erase", "Erase", "Clear all paint", 1, 1),
        ("end", "Done", "Breathing", 1, 1),
        (
            "indicators",
            "Indicators",
            "Preview with Scroll Lock on",
            1,
            1,
        ),
        ("game", "Game mode", "F1 colour", 1, 1),
        ("f1", "F1 colour", "F1 colour LED brightness", 1, 1),
        ("f1-red", "F1 colour red", "#8099FF", 1, 1),
        ("f1-dim", "F1 colour LED brightness", "A 128", 1, 1),
    ] {
        for _ in 0..clicks {
            let rect = renderer
                .inspect_components()
                .matching_label(action)
                .filter_map(|n| n.bounds())
                .min_by(|a, b| a.y.total_cmp(&b.y))
                .unwrap_or_else(|| panic!("missing {action}"));
            let p = PxPosition::from_f32_xy(rect.x + rect.width / 2., rect.y + rect.height / 2.);
            renderer.pointer_move(MOUSE_POINTER_ID, p);
            renderer.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
            renderer.render_frames(frames);
            renderer.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
            renderer.render_frames(2);
        }
        let pixels = renderer.read_pixels().unwrap();
        write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/panels-{page}.png")),
            width,
            height,
            &pixels,
        )
        .unwrap();
        if page == "game" {
            for label in [
                "Brightness",
                "Saturation",
                "Hue",
                "F1 colour LED brightness",
            ] {
                assert!(
                    renderer
                        .inspect_components()
                        .matching_label(label)
                        .next()
                        .is_none(),
                    "unexpected standalone {label}"
                );
            }
        }
        if page == "brightness" {
            assert!(
                renderer
                    .inspect_components()
                    .nodes()
                    .iter()
                    .filter_map(|n| n.semantics()?.label.as_deref())
                    .any(|s| s == "128"),
                "expected a half-scale brightness after clicking the centre"
            );
        }
        assert!(
            renderer
                .inspect_components()
                .nodes()
                .iter()
                .filter_map(|n| n.semantics()?.label.as_deref())
                .any(|s| s.contains(expected)),
            "missing {expected} on {page}"
        );
    }
}
