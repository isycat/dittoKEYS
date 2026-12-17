//! cargo test --offline --locked -p configurator firmware_screen:: -- --ignored --test-threads=1
#![cfg(windows)]
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer, write_png_file},
};

struct Bounds {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn visible(r: &HeadlessRenderer, label: &str, width: u32, height: u32) -> Bounds {
    // Buttons also expose a child text label. Check the full hit target.
    let b = r
        .inspect_components()
        .matching_label(label)
        .filter_map(|n| n.bounds())
        .max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))
        .unwrap_or_else(|| panic!("Missing {label} at {width}×{height}"));
    assert!(
        b.x >= 0.
            && b.y >= 0.
            && b.width > 0.
            && b.height > 0.
            && b.x + b.width <= width as f32
            && b.y + b.height <= height as f32,
        "Clipped {label} at {width}×{height}, bounds ({}, {}, {}, {})",
        b.x,
        b.y,
        b.width,
        b.height
    );
    Bounds {
        x: b.x,
        y: b.y,
        width: b.width,
        height: b.height,
    }
}

fn click(r: &mut HeadlessRenderer, label: &str, width: u32, height: u32) {
    // Keep file pickers and serial discovery out of this test.
    assert!(matches!(
        label,
        "Firmware tools" | "Advanced options" | "Hide advanced options"
    ));
    let b = visible(r, label, width, height);
    let p = PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.);
    r.pointer_move(MOUSE_POINTER_ID, p);
    r.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.step_frame();
    r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.render_frames(24);
}

fn check(w: u32, h: u32, scale: u32) {
    let (width, height) = (w * scale / 100, h * scale / 100);
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width,
            height,
            scale_factor: f64::from(scale) / 100.,
            ..Default::default()
        })
        .unwrap();
    r.render_frames(6);
    assert!(
        r.inspect_components()
            .matching_label("New firmware")
            .next()
            .is_none()
    );
    click(&mut r, "Firmware tools", width, height);
    let suffix = if w == 660 { "660-" } else { "" };
    write_png_file(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/firmware-screen-{suffix}{scale}.png")),
        width,
        height,
        &r.read_pixels().unwrap(),
    )
    .unwrap();
    check_state(&r, width, height, false);
    click(&mut r, "Advanced options", width, height);
    write_png_file(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../target/firmware-screen-advanced-{suffix}{scale}.png"
        )),
        width,
        height,
        &r.read_pixels().unwrap(),
    )
    .unwrap();
    check_state(&r, width, height, true);
    click(&mut r, "Hide advanced options", width, height);
    check_state(&r, width, height, false);
}

fn check_state(r: &HeadlessRenderer, width: u32, height: u32, advanced: bool) {
    let heading = visible(r, "Update firmware", width, height);
    let new = visible(r, "New firmware", width, height);
    let fallback = visible(r, "Fallback", width, height);
    let waiting = visible(r, "Waiting for update mode", width, height);
    let tree = r.inspect_components();
    for label in [
        "Find bootloader",
        "Search again",
        "Review flash",
        "Use included firmware",
        "Use automatic backup",
        "Use automatic fallback",
    ] {
        assert!(
            tree.matching_label(label).next().is_none(),
            "Unexpected {label}"
        );
    }
    for label in ["Recovery", "Export firmware", "Offline simulation"] {
        assert_eq!(
            tree.matching_label(label).next().is_some(),
            advanced,
            "Unexpected {label} state at {width}×{height}, advanced={advanced}"
        );
    }
    assert!(
        heading.y + heading.height <= new.y
            && new.y + new.height <= fallback.y
            && fallback.y + fallback.height <= waiting.y,
        "Update heading, new firmware, fallback and device status must remain in order"
    );
    let actions = [
        "Choose new firmware .bin",
        "Choose fallback .bin",
        if cfg!(feature = "loader-test") {
            "Flash firmware"
        } else {
            "Check keyboard"
        },
    ]
    .map(|label| visible(r, label, width, height));
    let right = actions.each_ref().map(|b| b.x + b.width);
    let min = right.into_iter().fold(f32::INFINITY, f32::min);
    let max = right.into_iter().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max - min <= 2.,
        "Misaligned action edges {right:?} at {width}×{height}"
    );
    assert_eq!(actions[0].height, actions[1].height);
    assert_eq!(actions[0].height, actions[2].height);
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn firmware_at_100_percent() {
    check(1280, 900, 100);
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn firmware_at_150_percent() {
    check(1280, 900, 150);
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn minimum_firmware_at_150_percent() {
    check(660, 550, 150);
}
