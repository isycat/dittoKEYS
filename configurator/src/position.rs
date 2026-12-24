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
    check_position(1.);
}

fn check_position(scale_factor: f64) {
    let pixels = |dp: f64| (dp * scale_factor) as u32;
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width: pixels(1280.),
            height: pixels(900.),
            scale_factor,
            ..Default::default()
        })
        .unwrap();
    let min_height = pixels(550.);
    r.resize(pixels(1280.), min_height);
    r.render_frames(6);
    let snapshot = r.inspect_components();
    let last = snapshot
        .matching_label("Firmware IDE")
        .filter_map(|n| n.bounds())
        .max_by(|a, b| a.height.total_cmp(&b.height))
        .expect("Firmware IDE must be available at minimum desktop height");
    assert!(
        last.height >= pixels(54.) as f32 && last.y + last.height <= min_height as f32,
        "Firmware IDE clipped at {scale_factor}×, y={} height={} viewport={min_height}",
        last.y,
        last.height
    );
    assert_alignment(&r);
    let mut differences = Vec::new();
    for (w, h) in [(1280., 900.), (660., 840.)] {
        let (width, height) = (pixels(w), pixels(h));
        r.resize(width, height);
        r.render_frames(4);
        assert!(
            r.inspect_components()
                .matching_label("a: A")
                .next()
                .is_some()
        );
        if w >= 900. {
            assert_alignment(&r);
        } else {
            for label in [
                "Keymap",
                "Behaviours",
                "Typing",
                "Lighting",
                "Game mode",
                "Device",
                "Firmware IDE",
            ] {
                let snapshot = r.inspect_components();
                let b = snapshot
                    .matching_label(label)
                    .filter_map(|n| n.bounds())
                    .min_by(|a, b| a.y.total_cmp(&b.y))
                    .unwrap();
                assert!(
                    b.x >= 0. && b.x + b.width <= width as f32,
                    "Clipped {label} at {width}px"
                );
            }
        }
        compost_ui::headless::write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/keyboard-{w}-{}.png", pixels(100.))),
            width,
            height,
            &r.read_pixels().unwrap(),
        )
        .unwrap();
        let base = bounds(&r, "Base", width);
        assert_eq!(base.len(), 87);
        // A legend must still expose the entire physical key as a hit target.
        // Comparing pages alone would miss a uniformly shrunken keyboard.
        let min_key = pixels(if w >= 900. { 50. } else { 26. }) as f32;
        for (i, &[x, y, kw, kh]) in base.iter().enumerate() {
            assert!(
                kw >= min_key
                    && kh >= min_key
                    && x >= 0.
                    && y >= 0.
                    && x + kw <= width as f32
                    && y + kh <= height as f32,
                "{width}px clipped or undersized key {} at {:?}",
                KEYS[i].id,
                base[i]
            );
            for (j, &[a, b, aw, bh]) in base[..i].iter().enumerate() {
                assert!(
                    a + aw <= x || x + kw <= a || b + bh <= y || y + kh <= b,
                    "{width}px overlapping keys {} and {}",
                    KEYS[i].id,
                    KEYS[j].id
                );
            }
        }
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
            ("Paint keys", "Clear all paint"),
            ("Indicators", "Scroll Lock indicator"),
            ("Effect", "Breathing"),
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
                    // The line under the tab's name.
                    let y = (b.y + b.height - 2. * scale_factor as f32) as usize;
                    let i = (y * width as usize + (b.x + b.width / 2.) as usize) * 4;
                    rgba[i..i + 3].to_vec()
                };
                let start = pixels(&r);
                r.render_frames(36);
                assert_eq!(bounds(&r, control, width), actual);
                let end = pixels(&r);
                if super::editor::motion_enabled() {
                    assert_ne!(start, end, "Layer selection snapped");
                } else {
                    assert_eq!(start, end, "Reduced motion should apply immediately");
                }
                assert!(end[0] < 80, "Base highlight did not settle: {end:?}");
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
    let update = center("Firmware tools");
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
    check_position(1.5);
}

// Replay the density update used by Compost's ScaleFactorChanged handler
// within one virtual window. This does not touch the OS monitor settings.
#[test]
#[ignore = "Requires a graphics adapter"]
fn monitor_transition() {
    fn open(scale_factor: f64, width: u32, height: u32) -> HeadlessRenderer {
        let mut r = super::entry()
            .into_headless(HeadlessConfig {
                width,
                height,
                scale_factor,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(6);
        click(&mut r, "AltGr", width, height);
        r.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(1., 1.));
        r.render_frames(36);
        r
    }
    // Keep logical size for the first three moves, physical size for the
    // final two. At 1280 physical pixels 150% also crosses the rail breakpoint.
    let cases = [
        (1.5, 1920, 1350),
        (1.25, 1600, 1125),
        (1., 1280, 900),
        (1.5, 1280, 900),
        (1., 1280, 900),
    ];
    let mut r = open(1., 1280, 900);
    let mut previous = (1280, 900);
    for (scale, width, height) in cases {
        let reference = open(scale, width, height);
        let expected = bounds(&reference, "AltGr", width);
        let fresh = reference.read_pixels().unwrap();
        drop(reference);
        r.run(|| compost_ui::dp::set_scale_factor(scale));
        if previous != (width, height) {
            r.resize(width, height);
            previous = (width, height);
        }
        r.render_frames(6);
        assert!(
            r.inspect_components()
                .matching_label("a: å")
                .next()
                .is_some()
        );
        let actual = bounds(&r, "AltGr", width);
        let count = actual.iter().zip(&expected).filter(|(a, b)| a != b).count();
        let name = format!("monitor-{width}-{}", (scale * 100.) as u32);
        let pixels = r.read_pixels().unwrap();
        let diff = fresh
            .chunks_exact(4)
            .zip(pixels.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        println!("{name}: {count} key bounds differ, {diff} pixels differ");
        compost_ui::headless::write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../target/{name}.png")),
            width,
            height,
            &pixels,
        )
        .unwrap();
        assert_eq!(count, 0, "{name}: hit areas changed after the move");
        assert_eq!(diff, 0, "{name}: moved window differs from a fresh render");
        click(&mut r, "Base", width, height);
        assert!(
            r.inspect_components()
                .matching_label("a: A")
                .next()
                .is_some()
        );
        click(&mut r, "AltGr", width, height);
        r.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(1., 1.));
        r.render_frames(36);
    }
}
