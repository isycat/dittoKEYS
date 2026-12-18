//! Local GPU benchmark. Run with an optimized build on an otherwise idle machine.
//! Set CARGO_PROFILE_RELEASE_OPT_LEVEL=3 to match optimized desktop packaging.
//! Use DITTOKEYS_BENCH_SCALE=1 or 1.5 to measure one scale in a fresh process.
//! cargo test --release --locked -p configurator performance::interactions -- --ignored --nocapture --test-threads=1
//! Times include host-side rendering and submission, including any queue backpressure.
//! There is no window, display synchronization or timed pixel readback.

use compost_ui::{
    MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer},
};
use std::time::{Duration, Instant};

const WIDTH: f64 = 1280.;
const HEIGHT: f64 = 900.;
fn pixels(dp: f64) -> f32 {
    compost_ui::Dp(dp).to_pixels_f32()
}
const BUDGET: Duration = Duration::from_nanos(16_666_667);
const FRAMES: usize = 120;
const ROUNDS: usize = 6;

fn present(r: &HeadlessRenderer, label: &str) -> bool {
    r.inspect_components()
        .matching_label(label)
        .next()
        .is_some()
}

fn press(r: &mut HeadlessRenderer, label: &str) -> PxPosition {
    let b = r
        .inspect_components()
        .matching_label(label)
        .filter_map(|node| node.bounds())
        .min_by(|a, b| a.y.total_cmp(&b.y))
        .unwrap_or_else(|| panic!("Missing control {label}"));
    let x = b.x + b.width / 2.;
    let y = b.y + b.height / 2.;
    assert!(
        (0.0..pixels(WIDTH)).contains(&x) && (0.0..pixels(HEIGHT)).contains(&y),
        "Offscreen control {label} at {x},{y}"
    );
    let p = PxPosition::from_f32_xy(x, y);
    r.pointer_move(MOUSE_POINTER_ID, p);
    r.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.step_frame();
    p
}

fn click(r: &mut HeadlessRenderer, label: &str) {
    let p = press(r, label);
    r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
    r.render_frames(3);
}

// Measure release through submission of the first frame containing the destination.
// Exclude inspection, cursor positioning and the intentional pressed frame.
fn switch(r: &mut HeadlessRenderer, label: &str, destination: &str) -> Duration {
    switch_frames(r, label, destination).0
}

fn switch_frames(r: &mut HeadlessRenderer, label: &str, destination: &str) -> (Duration, Duration) {
    assert!(
        !present(r, destination),
        "{destination} was already visible before switching to {label}"
    );
    let p = press(r, label);
    let mut elapsed = Duration::ZERO;
    for frame in 0..4 {
        let start = Instant::now();
        if frame == 0 {
            r.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
        }
        r.step_frame();
        elapsed += start.elapsed();
        if present(r, destination) {
            let settle = Instant::now();
            r.render_frames(2);
            return (elapsed, elapsed + settle.elapsed());
        }
    }
    panic!("Click on {label} did not reach {destination}");
}

fn report(label: &str, samples: &mut [Duration]) {
    samples.sort_unstable();
    let n = samples.len();
    let ms = |percent: usize| samples[(n * percent).div_ceil(100) - 1].as_secs_f64() * 1000.;
    let over = samples.iter().filter(|&&d| d > BUDGET).count();
    println!(
        "{label:<27} n={n:3} p50={:7.2} ms p95={:7.2} ms max={:7.2} ms over 16.67 ms={over}",
        ms(50),
        ms(95),
        ms(100)
    );
}

// Read only outside the timed interval. Check an interior patch of the A key,
// so unrelated animation (such as hover ripples) cannot fake a working preview.
fn key_pixels(r: &HeadlessRenderer) -> Vec<u8> {
    let bounds = r
        .inspect_components()
        .matching_label("a: A")
        .find_map(|n| n.bounds())
        .expect("A key");
    let x = (bounds.x + bounds.width / 2.) as usize;
    let y = (bounds.y + bounds.height / 2.) as usize;
    let rgba = r.read_pixels().unwrap();
    let mut patch = Vec::new();
    for row in y - 5..y + 5 {
        let offset = (row * pixels(WIDTH) as usize + x - 5) * 4;
        patch.extend_from_slice(&rgba[offset..offset + 40]);
    }
    patch
}

fn lighting(r: &mut HeadlessRenderer, label: &str, moving: bool) {
    r.render_frames(20);
    let before = key_pixels(r);
    let mut samples = [Duration::ZERO; FRAMES];
    let mut dispatches = 0;
    for elapsed in &mut samples {
        let start = Instant::now();
        r.step_frame();
        *elapsed = start.elapsed();
        dispatches += r.work().executions().len();
    }
    let after = key_pixels(r);
    assert_eq!(before != after, moving, "Unexpected key motion in {label}");
    report(label, &mut samples);
    println!(
        "  mean UI dispatches per frame = {:.1}",
        dispatches as f64 / FRAMES as f64
    );
}

fn idle(r: &mut HeadlessRenderer, label: &str) {
    r.render_frames(18);
    let nodes = r.inspect_components().nodes().len();
    let mut frames = [Duration::ZERO; 24];
    for frame in &mut frames {
        let start = Instant::now();
        r.step_frame();
        *frame = start.elapsed();
    }
    report(&format!("Idle {label}"), &mut frames);
    println!("  {nodes} mounted nodes on {label}");
}

fn scroll(r: &mut HeadlessRenderer, label: &str, marker: &str) {
    let marker_y = |r: &HeadlessRenderer| {
        r.inspect_components()
            .matching_label(marker)
            .find_map(|node| node.bounds())
            .expect("Scroll marker")
            .y
    };
    let p = PxPosition::from_f32_xy(pixels(112.), pixels(520.));
    r.pointer_move(MOUSE_POINTER_ID, p);
    let mut samples = Vec::new();
    let top = marker_y(r);
    for dy in [-18., 18.] {
        for _ in 0..16 {
            let start = Instant::now();
            r.pointer_scroll(MOUSE_POINTER_ID, p, 0., dy);
            r.step_frame();
            samples.push(start.elapsed());
        }
        r.render_frames(24);
        if dy < 0. {
            assert!(marker_y(r) < top - 1., "No scroll movement on {label}");
        }
    }
    report(&format!("Scroll {label}"), &mut samples);
}

#[test]
#[ignore = "Local performance benchmark, requires a graphics adapter"]
fn interactions() {
    match std::env::var("DITTOKEYS_BENCH_SCALE").as_deref() {
        Ok("1") => measure(1.),
        Ok("1.5") => measure(1.5),
        Err(std::env::VarError::NotPresent) => {
            measure(1.);
            measure(1.5);
        }
        _ => panic!("DITTOKEYS_BENCH_SCALE must be 1 or 1.5"),
    }
}

fn measure(scale_factor: f64) {
    let width = (WIDTH * scale_factor) as u32;
    let height = (HEIGHT * scale_factor) as u32;
    println!(
        "Compost headless · {width}×{height} at {scale_factor}x · 60 Hz virtual clock · {} · {}-{}",
        if cfg!(debug_assertions) {
            "debug assertions on"
        } else {
            "debug assertions off"
        },
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let mut r = super::entry()
        .into_headless(HeadlessConfig {
            width,
            height,
            scale_factor,
            frame_time: BUDGET,
            ..Default::default()
        })
        .unwrap();
    r.render_frames(5);
    // Warm up pipelines and normalize the OS reduced-motion preference.
    click(&mut r, "Lighting");
    if present(&r, "Pause preview") {
        click(&mut r, "Pause preview");
    }
    assert!(present(&r, "Play preview"));
    click(&mut r, "Horizontal");
    // The personal effect starts at zero brightness. Make the rainbow visible
    // through the normal editor before measuring changes to the A key.
    let p = PxPosition::from_f32_xy(pixels(112.), pixels(520.));
    for label in ["Effect colour", "Effect colour LED brightness"] {
        for _ in 0..6 {
            let b = r
                .inspect_components()
                .matching_label(label)
                .find_map(|n| n.bounds())
                .expect("Lighting control");
            if b.y + b.height <= pixels(HEIGHT) {
                break;
            }
            r.pointer_move(MOUSE_POINTER_ID, p);
            r.pointer_scroll(MOUSE_POINTER_ID, p, 0., -235.);
            r.render_frames(25);
        }
        click(&mut r, label);
    }
    click(&mut r, "Keymap");
    const ROUTE: [(&str, &str); 11] = [
        ("Behaviours", "Navigation remaps"),
        ("Typing", "Save text"),
        ("Lighting", "Breathing"),
        ("Game mode", "F1 replacement    Alt+F23"),
        ("Device", "Load YAML"),
        ("Macros", "Add delay"),
        ("Firmware IDE", "Custom Rust"),
        ("Firmware tools", "New firmware"),
        ("Device", "Load YAML"),
        ("Hardware layout", "Open hardware layout"),
        ("Keymap", "a: A"),
    ];
    let mut pages = [[Duration::ZERO; ROUNDS]; ROUTE.len()];
    let mut settled = pages;
    for round in 0..=ROUNDS {
        for (i, (label, destination)) in ROUTE.into_iter().enumerate() {
            let (time, complete) = switch_frames(&mut r, label, destination);
            if round > 0 {
                pages[i][round - 1] = time;
                settled[i][round - 1] = complete;
            }
        }
    }
    let mut total = pages.iter().flatten().copied().collect::<Vec<_>>();
    report("All page switches", &mut total);
    for (i, ((label, _), samples)) in ROUTE.into_iter().zip(&mut pages).enumerate() {
        let from = ROUTE[(i + ROUTE.len() - 1) % ROUTE.len()].0;
        report(&format!("{from} → {label}"), samples);
        if label == "Typing" {
            let times = &mut settled[i];
            times.sort_unstable();
            println!(
                "  Through two subsequent frames p50={:.2} ms p95={:.2} ms",
                times[(ROUNDS - 1) / 2].as_secs_f64() * 1000.,
                times[(ROUNDS * 95).div_ceil(100) - 1].as_secs_f64() * 1000.
            );
        }
    }
    // Layer switches exercise the keyboard itself without changing panels.
    // Require a resolved key legend from the destination, not just its tab.
    let mut layers = [Duration::ZERO; ROUNDS * 2];
    for pair in layers.chunks_exact_mut(2) {
        pair[0] = switch(&mut r, "AltGr", "a: å");
        pair[1] = switch(&mut r, "Base", "a: A");
    }
    report("Base ↔ AltGr", &mut layers);
    for (i, (label, destination)) in ROUTE.into_iter().enumerate() {
        switch(&mut r, label, destination);
        if ROUTE[..i].iter().any(|&(prior, _)| prior == label) {
            continue;
        }
        idle(&mut r, label);
        if matches!(label, "Device" | "Keymap" | "Lighting") {
            scroll(&mut r, label, destination);
        }
    }
    click(&mut r, "Lighting");
    assert!(present(&r, "Play preview"));
    lighting(&mut r, "Horizontal rainbow paused", false);
    click(&mut r, "Play preview");
    assert!(present(&r, "Pause preview"));
    lighting(&mut r, "Horizontal rainbow live", true);
}

// Compare the keyboard and page controls with the same navigation, viewport
// and input sequence. The isolated timings include shared runtime overhead.
mod breakdown {
    use super::*;
    use crate::*;
    use compost_components::md3::modifier::ModifierExt as _;
    use compost_foundation::modifier::ModifierExt as _;

    fn fixture(stage: bool, controls: bool) {
        let ui = remember(|| {
            let mut s = Editor::default();
            s.animate = false;
            s
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || {
                row()
                    .modifier(Modifier::new().fill_max_size())
                    .children(move || {
                        nav(ui, true);
                        let scroll = remember(ScrollableController::new);
                        column()
                            .modifier(Modifier::new().width(Dp(1165.)).vertical_scroll(scroll))
                            .children(move || {
                                let page = ui.with(|s| s.page);
                                text(format!("Page {}", page as usize));
                                if stage {
                                    keymap::stage(ui, 1165.);
                                }
                                if controls {
                                    compost_ui::key(page as usize, || match page {
                                        Page::Keymap => keymap::panel(ui, 1165.),
                                        _ => panels::show(ui, page, 1165.),
                                    });
                                }
                            });
                    });
            });
    }
    #[compost]
    fn both() {
        fixture(true, true);
    }
    #[compost]
    fn controls_only() {
        fixture(false, true);
    }
    #[compost]
    fn keyboard_only() {
        fixture(true, false);
    }
    #[compost]
    fn neither() {
        fixture(false, false);
    }

    #[test]
    #[ignore = "Local performance benchmark, requires a graphics adapter"]
    fn switch_costs() {
        for (case, entry) in [
            ("Full", EntryPoint::new(both)),
            ("Controls", EntryPoint::new(controls_only)),
            ("Keyboard", EntryPoint::new(keyboard_only)),
            ("Nav", EntryPoint::new(neither)),
        ] {
            let mut r = entry
                .package(ComponentsPackage)
                .into_headless(HeadlessConfig {
                    width: 1280,
                    height: 900,
                    frame_time: BUDGET,
                    ..Default::default()
                })
                .unwrap();
            r.render_frames(6);
            const ROUTE: [(&str, Page); 5] = [
                ("Behaviours", Page::Behaviour),
                ("Typing", Page::Typing),
                ("Lighting", Page::Lighting),
                ("Game mode", Page::Game),
                ("Keymap", Page::Keymap),
            ];
            let mut samples = [[Duration::ZERO; ROUNDS]; ROUTE.len()];
            for round in 0..=ROUNDS {
                for ((label, page), row) in ROUTE.into_iter().zip(&mut samples) {
                    let elapsed = switch(&mut r, label, &format!("Page {}", page as usize));
                    if round > 0 {
                        row[round - 1] = elapsed;
                    } else {
                        println!(
                            "{case} {label} {} nodes",
                            r.inspect_components().nodes().len()
                        );
                    }
                }
            }
            for ((label, _), row) in ROUTE.into_iter().zip(&mut samples) {
                report(&format!("{case} {label}"), row);
            }
        }
    }
}
