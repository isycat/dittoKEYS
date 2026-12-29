//! cargo test --locked -p configurator position::keyboard_position -- --ignored
use super::KEYS;
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer},
};

/// What bears this name. A layer's count is separate from the tab's name.
fn named(r: &HeadlessRenderer, label: &str) -> Vec<[f32; 4]> {
    r.inspect_components()
        .matching_label(label)
        .filter_map(|n| n.bounds())
        .map(|b| [b.x, b.y, b.width, b.height])
        .collect()
}

// A label can be on the inner text. Measure the press target that contains it.
fn assert_compact(r: &HeadlessRenderer, label: &str, scale: f64) {
    let tree = r.inspect_components();
    let target = tree
        .matching_label(label)
        .find_map(|node| {
            std::iter::successors(Some(node), |n| tree.parent(n))
                .find(|n| {
                    n.semantics()
                        .is_some_and(|s| s.actions.contains(&compost_ui::accesskit::Action::Click))
                })
                .and_then(|n| n.bounds())
        })
        .unwrap_or_else(|| panic!("missing control for {label}"));
    assert_eq!(target.height, (32. * scale) as f32, "{label} at {scale}");
}

fn click(r: &mut HeadlessRenderer, label: &str, width: u32, height: u32) {
    let [x, y, w, h] = named(r, label)
        .into_iter()
        .min_by(|a, b| a[1].total_cmp(&b[1]))
        .unwrap_or_else(|| panic!("{width}px missing {label}"));
    let (x, y) = (x + w / 2., y + h / 2.);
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

#[test]
#[ignore = "Requires a graphics adapter"]
fn lighting_exposes_underglow_on_a_dark_board() {
    for (width, height) in [(1280, 900), (660, 840)] {
        let mut r = super::entry()
            .into_headless(HeadlessConfig {
                width,
                height,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(6);
        click(&mut r, "Lighting", width, height);
        r.render_frames(6);
        let keys = bounds(&r, "Lighting", width);
        for label in ["Own colour", "Reset underglow"] {
            let [x, y, w, h] = named(&r, label)[0];
            assert!(x >= 0. && x + w <= width as f32 && y + h <= height as f32);
            assert!(keys.iter().all(|[_, ky, _, kh]| ky + kh <= y));
        }
        compost_ui::headless::write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/lighting-{width}.png")),
            width,
            height,
            &r.read_pixels().unwrap(),
        )
        .unwrap();
        click(&mut r, "Own colour", width, height);
        r.render_frames(5);
        assert_eq!(bounds(&r, "Own colour", width), keys);
        click(&mut r, "Paint keys & underglow", width, height);
        assert!(!named(&r, "Own colour").is_empty());
        assert_eq!(bounds(&r, "Paint keys & underglow", width), keys);
        click(&mut r, "Colour 3", width, height);
        let before = r.read_pixels().unwrap();
        click(&mut r, "Fill underglow", width, height);
        assert_eq!(bounds(&r, "Fill underglow", width), keys);
        let centre_y = |label: &str| {
            let [_, y, _, h] = named(&r, label)[0];
            y + h / 2.
        };
        let device = centre_y("Device settings");
        assert!((device - centre_y("Unsent edits")).abs() <= 1.);
        assert!((device - centre_y("Firmware tools")).abs() <= 1.);
        if width >= 900 {
            // Text insets differ between chips and buttons. Measure the
            // visible surface edges rather than the label's last glyph.
            let pixels = r.read_pixels().unwrap();
            let right = |label: &str| {
                let y = centre_y(label).round() as usize;
                let start = y * width as usize * 4;
                let row = &pixels[start..start + (width as usize - 4) * 4];
                let bg = &row[row.len() - 4..];
                row.chunks_exact(4)
                    .rposition(|p| p[0].abs_diff(bg[0]) > 6)
                    .unwrap()
            };
            assert!((device - centre_y("Scroll")).abs() <= 1.);
            assert_eq!(right("Scroll"), right("Pause preview"));
        }
        // Painting the entire rim must not cover any part of a key face.
        let after = r.read_pixels().unwrap();
        for [x, y, w, h] in &keys {
            let left = x.ceil() as usize + 1;
            let right = (x + w).floor() as usize - 1;
            for row in y.ceil() as usize + 1..(y + h).floor() as usize - 1 {
                let offset = row * width as usize;
                let range = (offset + left) * 4..(offset + right) * 4;
                assert_eq!(
                    &before[range.clone()],
                    &after[range],
                    "rim changed a key at {x},{y}"
                );
            }
        }
        for i in 1..=32 {
            assert_eq!(named(&r, &format!("Edge LED {i}")).len(), 1);
        }
        compost_ui::headless::write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/edge-paint-{width}.png")),
            width,
            height,
            &r.read_pixels().unwrap(),
        )
        .unwrap();
        click(&mut r, "Clear edge paint", width, height);
        click(&mut r, "Edge LED 1", width, height);
        assert_eq!(bounds(&r, "Edge LED 1", width), keys);
    }
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn picker_pages_keep_one_full_row() {
    for scale_factor in [1., 1.25, 1.5] {
        let (width, height) = ((660. * scale_factor) as u32, (960. * scale_factor) as u32);
        let mut r = super::entry()
            .into_headless(HeadlessConfig {
                width,
                height,
                scale_factor,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(8);
        let [_, top, _, h] = named(&r, "Assign A")[0];
        let [x, bottom, w, last_h] = named(&r, "Assign Esc")[0];
        let [lane, _, _, _] = named(&r, "Next key rows")[0];
        assert!(x + w <= lane);
        assert_eq!(h, (28. * scale_factor) as f32);
        for label in ["Keys", "Controls", "Text", "Firmware", "Right side"] {
            assert_compact(&r, label, scale_factor);
        }
        assert_eq!(h, last_h);
        let pitch = h + (6. * scale_factor).round() as f32;
        assert!(
            (bottom - top - 4. * pitch).abs() <= 1.,
            "{scale_factor}: {top} {bottom} {pitch}"
        );
        for (label, y) in [("Next key rows", top), ("Previous key rows", bottom)] {
            click(&mut r, label, width, height);
            r.render_frames(40);
            let current = named(&r, "Assign Esc")[0][1];
            assert!(
                (current - y).abs() <= 1.,
                "{scale_factor} {label}: {current}, expected {y}"
            );
        }
    }
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn picker_keeps_the_menu_open_when_its_label_grows() {
    use compost_ui::winit::keyboard::NamedKey;
    for (width, height) in [(660, 900), (1280, 900)] {
        let mut r = super::entry()
            .into_headless(HeadlessConfig {
                width,
                height,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(6);
        assert!(named(&r, "Board stock").is_empty());
        assert!(named(&r, "Your default").is_empty());
        click(&mut r, "Keys", width, height);
        r.render_frames(12);
        click(&mut r, "Letters & numbers", width, height);
        r.render_frames(12);
        assert!(named(&r, "Assign Home").is_empty());
        click(&mut r, "Navigation", width, height);
        r.render_frames(12);
        assert!(!named(&r, "Keys").is_empty());
        assert!(!named(&r, "Assign Home").is_empty());
        assert!(!named(&r, "Assign A").is_empty());
        r.press_key(NamedKey::Home);
        r.render_frames(3);
        r.press_key(NamedKey::Space);
        r.render_frames(6);
        assert!(
            named(&r, "Assign A").is_empty(),
            "Home and Space should clear letters at {width} dp"
        );
        assert!(!named(&r, "Assign Home").is_empty());
        r.press_key(NamedKey::Escape);
        r.render_frames(12);
        assert!(named(&r, "Letters & numbers").is_empty());
    }
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn assigned_key_can_be_reset_or_inherited() {
    let (width, height) = (1280, 900);
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width,
            height,
            ..Default::default()
        })
        .unwrap();
    r.render_frames(6);
    click(&mut r, "Assign A", width, height);
    assert!(!named(&r, "Your default · Esc").is_empty());
    assert_compact(&r, "Reset", 1.);
    click(&mut r, "Reset", width, height);
    assert!(named(&r, "Reset").is_empty());
    assert!(!named(&r, "esc: Esc").is_empty());
    click(&mut r, "lgui: Tap/hold 1", width, height);
    for label in ["Tap/Hold 1: tap", "Tap/Hold 1: hold", "Edit tap/hold"] {
        assert_compact(&r, label, 1.);
    }
    click(&mut r, "esc: Esc", width, height);
    click(&mut r, "Fn", width, height);
    click(&mut r, "Same as Base", width, height);
    assert!(!named(&r, "Fn layer · same as Base").is_empty());
    assert!(!named(&r, "esc: Esc").is_empty());
    click(&mut r, "Reset", width, height);
    assert!(!named(&r, "Enters the bootloader immediately.").is_empty());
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
        last.y + last.height <= min_height as f32,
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
            let device = named(&r, "Drop CTRL")[0];
            let locks = named(&r, "Num")[0];
            assert!(
                locks[1] >= device[1] + device[3],
                "Lock row overlaps device name"
            );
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
        for (name, count) in [("AltGr", 8), ("Layer 2", 0)] {
            let description = format!("{count} keys set on this layer");
            assert!(
                r.inspect_components().matching_label(name).any(|n| {
                    n.semantics().is_some_and(|s| {
                        s.state_description.as_deref() == Some(description.as_str())
                    })
                }),
                "Missing count description for {name}"
            );
        }
        assert_eq!(base.len(), 87);
        // A legend must still expose the entire physical key as a hit target.
        // Comparing pages alone would miss a uniformly shrunken keyboard.
        let min_key = pixels(if w >= 900. { 50. } else { 24. }) as f32;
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
            ("Base", "Base layer"),
            ("Behaviours", "Navigation remaps"),
            ("Pause tap dance", "Tap here like the Pause key"),
            ("Tap/Hold keys", "Press and hold the pad"),
            ("Navigation remaps", "How modifiers are handled"),
            ("Typing", "Your texts"),
            ("Lighting", "Breathing"),
            ("Paint keys & underglow", "Clear all paint"),
            ("Indicators", "Scroll Lock indicator"),
            ("Effect", "Breathing"),
            ("Game mode", "F1 key outside game mode"),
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
                // Nothing moves while the tab's line runs over.
                r.render_frames(36);
                assert_eq!(bounds(&r, control, width), actual);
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
            // Some picker keys share their name with the status indicators.
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .unwrap();
        (b.x + b.width / 2., b.y + b.height / 2.)
    };
    let update = center("Firmware tools");
    let rail = center("Keymap");
    for label in [
        "Device settings",
        "Connect keyboard",
        "Num",
        "Caps",
        "Scroll",
    ] {
        let (_, y) = center(label);
        assert!(
            (y - update.1).abs() <= 1.,
            "{label} centre {y} vs firmware button {update:?}"
        );
    }
    assert!(
        (update.0 - rail.0).abs() <= 1.,
        "Update center {update:?} should align with rail {rail:?}"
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
        // Check key geometry immediately, then give the page transition
        // the same 36 frames as the fresh window before comparing pixels.
        r.render_frames(30);
        assert_eq!(bounds(&r, "AltGr", width), actual);
        let pixels = r.read_pixels().unwrap();
        let diff = fresh
            .chunks_exact(4)
            .zip(pixels.chunks_exact(4))
            // The fade at the page's edge may round a see-through ground one
            // step of 255 apart, which nobody can see.
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1))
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
