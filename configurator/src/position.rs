//! cargo test --locked -p configurator position::keyboard_position -- --ignored
use super::KEYS;
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer},
};

fn click(r: &mut HeadlessRenderer, label: &str, width: u32, height: u32) {
    let b = r
        .inspect_components()
        .matching_label(label)
        .filter_map(|n| n.bounds())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("{width}px missing {label}"));
    let x = b.x + b.width / 2.;
    let y = b.y + b.height / 2.;
    assert!(
        (0.0..width as f32).contains(&x) && (0.0..height as f32).contains(&y),
        "{width}px {label} is outside viewport at {x},{y}"
    );
    let p = PxPosition::from_f32_xy(x, y);
    r.pointer_move(MOUSE_POINTER_ID, p);
    r.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.step_frame();
    r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.render_frames(3);
}

// Key IDs are physical positions. Key legends and actions change across layers.
fn bounds(r: &HeadlessRenderer, view: &str, width: u32) -> Vec<[f32; 4]> {
    let snapshot = r.inspect_components();
    KEYS.iter()
        .map(|k| {
            let mut found = snapshot.nodes().iter().filter_map(|node| {
                let (id, _) = node.semantics()?.label.as_deref()?.split_once(": ")?;
                if id != k.id {
                    return None;
                }
                node.bounds()
            });
            let b = found
                .next()
                .unwrap_or_else(|| panic!("{width}px {view} missing key {}", k.id));
            assert!(
                found.next().is_none() && b.width > 0. && b.height > 0.,
                "{width}px {view} ambiguous or empty key {}",
                k.id
            );
            [b.x, b.y, b.width, b.height]
        })
        .collect()
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn keyboard_position() {
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width: 1280,
            height: 900,
            ..Default::default()
        })
        .unwrap();
    let mut differences = Vec::new();
    for (width, height) in [(1280, 900), (660, 840)] {
        r.resize(width, height);
        r.render_frames(4);
        assert!(
            r.inspect_components()
                .matching_label("a: A")
                .next()
                .is_some()
        );
        if width >= 900 {
            assert_alignment(&r);
        }
        let base = bounds(&r, "Base", width);
        assert_eq!(base.len(), 87);
        for (control, marker) in [
            ("AltGr", "a: å"),
            ("Fn", "u: USB port"),
            ("Layer 2", "Chain   Layer 2"),
            ("Layer 3", "Chain   Layer 3"),
            ("Base", "Base layer · key"),
            ("Behaviours", "Navigation remaps"),
            ("Pause tap dance", "Tap once or twice"),
            ("Tap/Hold keys", "Press and hold"),
            ("Navigation remaps", "How modifiers are handled"),
            ("Typing", "Save text"),
            ("Lighting", "Breathing"),
            ("Game mode", "F1 replacement    Alt+F23"),
            ("Keymap", "a: A"),
        ] {
            click(&mut r, control, width, height);
            assert!(
                r.inspect_components()
                    .nodes()
                    .iter()
                    .filter_map(|n| n.semantics()?.label.as_deref())
                    .any(|s| s.contains(marker)),
                "{width}px {control} did not show {marker}"
            );
            let actual = bounds(&r, control, width);
            if control == "AltGr" {
                // Sample the old selection, away from the mouse and press feedback.
                let pixels = |r: &HeadlessRenderer| {
                    let b = r
                        .inspect_components()
                        .matching_label("Base")
                        .filter_map(|n| n.bounds())
                        .min_by(|a, b| a.y.total_cmp(&b.y))
                        .unwrap();
                    let rgba = r.read_pixels().unwrap();
                    let i =
                        ((b.y as usize + 8) * width as usize + (b.x + b.width / 2.) as usize) * 4;
                    rgba[i..i + 3].to_vec()
                };
                let start = pixels(&r);
                r.render_frames(36);
                assert_eq!(bounds(&r, control, width), actual);
                if super::editor::motion_enabled() {
                    let end = pixels(&r);
                    assert_ne!(start, end, "Layer selection snapped");
                    assert!(end[0] < 80, "Base highlight did not settle: {end:?}");
                }
            }
            let mut changed = base
                .iter()
                .zip(&actual)
                .enumerate()
                .filter(|(_, (a, b))| a != b);
            if let Some((i, (a, b))) = changed.next() {
                differences.push(format!(
                    "{width}px {control}: {} keys moved, first {} {a:?} → {b:?}",
                    1 + changed.count(),
                    KEYS[i].id
                ));
            }
        }
    }
    assert!(
        differences.is_empty(),
        "Keyboard bounds changed from Base (x,y,w,h)\n{}",
        differences.join("\n")
    );
}

fn assert_alignment(r: &HeadlessRenderer) {
    let snapshot = r.inspect_components();
    let center = |label: &str| {
        let b = snapshot
            .matching_label(label)
            .filter_map(|n| n.bounds())
            .max_by(|a, b| a.width.total_cmp(&b.width))
            .unwrap();
        (b.x + b.width / 2., b.y + b.height / 2.)
    };
    let update = center("Update firmware");
    let rail = center("Keymap");
    let device = center("Device settings");
    assert!(
        (update.0 - rail.0).abs() <= 1. && (update.1 - device.1).abs() <= 1.,
        "Update center {update:?} should align with rail {rail:?} and device {device:?}"
    );
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn rail_at_150_percent() {
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width: 1920,
            height: 1350,
            scale_factor: 1.5,
            ..Default::default()
        })
        .unwrap();
    r.render_frames(4);
    assert_alignment(&r);
}
