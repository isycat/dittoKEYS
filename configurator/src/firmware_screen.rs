//! cargo test --offline --locked -p configurator firmware_screen:: -- --ignored --test-threads=1
use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer, write_png_file},
};

fn visible_center(r: &HeadlessRenderer, label: &str, width: u32, height: u32) -> PxPosition {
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
    PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.)
}

fn check(scale: u32) {
    let (width, height) = (1280 * scale / 100, 900 * scale / 100);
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
    // Navigate only. File pickers and serial discovery must never run here.
    let p = visible_center(&r, "Firmware tools", width, height);
    r.pointer_move(MOUSE_POINTER_ID, p);
    r.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.step_frame();
    r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.render_frames(24);
    write_png_file(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../target/firmware-screen-{scale}.png")),
        width,
        height,
        &r.read_pixels().unwrap(),
    )
    .unwrap();
    for label in [
        "New firmware",
        "Choose new firmware .bin",
        "Backup",
        "Choose backup .bin",
        #[cfg(windows)]
        "Find bootloader",
    ] {
        visible_center(&r, label, width, height);
    }
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn firmware_at_100_percent() {
    check(100);
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn firmware_at_150_percent() {
    check(150);
}
