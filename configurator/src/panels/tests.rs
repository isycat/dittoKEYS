use super::*;
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, write_png_file},
};

#[test]
fn text_save_tracks_both_fields_and_leaves_assignment_available() {
    let mut e = Editor::default();
    e.navigate(Page::Typing);
    e.load_text(0);
    assert!(!text_changed(&e));
    e.shift.push('!');
    assert!(text_changed(&e));
    e.save_text(false);
    assert!(!text_changed(&e));
    e.draft.push('!');
    assert!(text_changed(&e));
    e.save_text(false);
    assert!(!text_changed(&e));
    e.save_text(true);
    assert!(e.page == Page::Keymap);
    assert_eq!(e.config.map.keys[e.layer][e.key].code, 0x7e10);
}

#[compost]
fn preview() {
    let ui = remember(|| {
        let mut e = Editor::default();
        e.edit(|c| c.light.hsv = [0, 255, 255]);
        e.navigate(Page::Behaviour);
        e
    });
    ditto_theme(move || {
        boxed()
            .modifier(Modifier::new().fill_max_size())
            .children(move || {
                column()
                    .modifier(Modifier::new().padding_all(Dp(12.)))
                    .item_spacing(Dp(12.))
                    .children(move || {
                        let page = ui.with(|s| s.page);
                        row().children(move || {
                            for (label, target) in [
                                ("Lighting", Page::Lighting),
                                ("Game mode", Page::Game),
                                ("Typing", Page::Typing),
                            ] {
                                chip(label, page == target, move |_| {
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
        (
            "dance",
            "Pause tap dance",
            "Tap here like the Pause key",
            1,
            1,
        ),
        ("double", "Tap here like the Pause key", "Double tap", 2, 1),
        ("hold", "Tap/Hold keys", "Press and hold the pad", 1, 1),
        ("held", "Press and hold the pad", "Hold   ·", 1, 16),
        ("effects", "Lighting", "Breathing", 1, 1),
        ("picker", "Effect colour", "Hex", 1, 1),
        ("closed", "Effect colour", "Breathing", 1, 1),
        ("reactive", "Reactive", "Click the keyboard", 1, 1),
        ("paint", "Paint keys & underglow", "Hex", 1, 1),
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
        ("f1", "F1 colour", "Hex", 1, 1),
        ("typing", "Typing", "Plain Space on AltGr + Space", 1, 1),
        (
            "plain-space",
            "Plain Space on AltGr + Space",
            "Types a normal space, without Right Alt",
            1,
            12,
        ),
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
