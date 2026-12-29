//! Render the Device page with its own Debounce control, without device discovery.
use super::*;
use compost_ui::{
    MOUSE_POINTER_ID as MOUSE,
    PressKeyEventType::Left,
    PxPosition,
    headless::{HeadlessConfig, HeadlessRenderer, write_png_file},
    testing::UiTest,
    winit::keyboard::{ModifiersState, NamedKey},
};
use ditto::Scheme;

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;

#[compost]
fn device_page(scheme: Scheme) {
    use compost_components::modifier::ModifierExt as _;
    let _fonts = remember(load_fonts);
    let ui = remember(|| {
        let mut editor = Editor::default();
        editor.navigate(Page::Device);
        editor
    });
    ditto_theme(move || {
        column()
            .modifier(
                Modifier::new()
                    .fill_max_size()
                    .background_with_shape(Ditto::colors().surface, rounded(0.)),
            )
            .children(move || {
                host::bar(ui);
                workspace(ui, WIDTH.into());
            });
    })
    .scheme(scheme)
    .reduce_motion(true);
}

type Rgb = [u8; 3];

fn over(base: Rgb, tint: Rgb, percent: u32) -> Rgb {
    std::array::from_fn(|i| {
        ((u32::from(base[i]) * (100 - percent) + u32::from(tint[i]) * percent + 50) / 100) as u8
    })
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn debounce_range() {
    let mut differences = Vec::new();
    for scheme in [Scheme::Dark, Scheme::Light, Scheme::Contrast] {
        let mut r = EntryPoint::new(move || device_page(scheme))
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: WIDTH,
                height: HEIGHT,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(6);
        for value in [0, 50, 100] {
            let bounds = |r: &HeadlessRenderer| {
                r.inspect_components()
                    .matching_label("Debounce")
                    .filter_map(|n| n.bounds())
                    .max_by(|a, b| a.x.total_cmp(&b.x))
                    .unwrap()
            };
            let b = bounds(&r);
            let p = PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.);
            r.pointer_move(MOUSE, p);
            r.pointer_press(MOUSE, p, Left);
            r.step_frame();
            r.pointer_release(MOUSE, p, Left);
            r.render_frames(3);
            r.inject_text(&value.to_string());
            r.render_frames(3);
            r.press_key(NamedKey::Enter);
            r.pointer_move(MOUSE, PxPosition::ZERO);
            r.render_frames(4);
            let pixels = r.read_pixels().unwrap();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/debounce-{scheme:?}-{value}.png"));
            write_png_file(path, WIDTH, HEIGHT, &pixels).unwrap();
            // Changing the value adds a reset button. Measure the field again.
            let b = bounds(&r);
            for percent in [45, 55] {
                let x = b.x.round() as usize + 2 + (b.width.round() as usize - 4) * percent / 100;
                let pixel = |y: usize| -> Rgb {
                    let start = 4 * (y * WIDTH as usize + x);
                    pixels[start..start + 3].try_into().unwrap()
                };
                let top = b.y.round() as usize;
                let end = top + b.height.round() as usize;
                let ground = pixel(top + 1);
                let (fill, line) = if percent > value {
                    (ground, ground)
                } else if scheme == Scheme::Dark {
                    let fill = over(ground, [0x4D, 0x45, 0x6B], 52);
                    (fill, over(fill, [0xBC, 0xB1, 0xF1], 63))
                } else if scheme == Scheme::Light {
                    (over(ground, [0xE4, 0xDE, 0xF6], 52), [0x5D, 0x50, 0xA8])
                } else {
                    (over(ground, [0x45, 0x43, 0x5F], 52), [0xD9, 0xD0, 0xFF])
                };
                // Sample down the body and across both edges of the 2 px line.
                for (y, expected) in [
                    (top + 2, fill),
                    (top + 8, fill),
                    (end - 5, fill),
                    (end - 4, line),
                    (end - 3, line),
                    (end - 2, ground),
                ] {
                    let actual = pixel(y);
                    if actual.iter().zip(expected).any(|(a, b)| a.abs_diff(b) > 2) {
                        differences.push(format!("{scheme:?} {value} ms at {x},{y}: {actual:02X?}, expected {expected:02X?}"));
                    }
                }
            }
        }
    }
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

fn drag_debounce(modifiers: ModifiersState, continuous: bool) -> u32 {
    let view = UiTest::new().viewport(WIDTH, HEIGHT).scale_factor(1.);
    let mut editor = Editor::default();
    editor.navigate(Page::Device);
    editor.edit(|c| c.settings.debounce = 20);
    let ui = view.state(editor);
    let mut v = view.content(move || window_checks::fixture(ui));
    v.frames(6);
    let b = v
        .accessibility_snapshot()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some("Debounce"))
        .filter_map(|(_, n)| n.bounds())
        .max_by_key(|r| r.width() as u32)
        .unwrap();
    let at = |fraction: f64| {
        PxPosition::from_f32_xy(
            (b.x0 + 2. + fraction * (b.width() - 4.)) as f32,
            b.y0.midpoint(b.y1) as f32,
        )
    };
    let (start, end) = (at(0.35), at(0.85));
    v.set_key_modifiers(modifiers);
    v.pointer_press(MOUSE, start, Left);
    v.frames(2);
    v.pointer_move(MOUSE, PxPosition::from_f32_xy(start.x + 3., start.y));
    v.frames(2);
    assert_eq!(v.run(|| ui.with(|s| s.config.settings.debounce)), 20);
    if continuous {
        for dx in [4., 12., 24., 48.] {
            v.pointer_move(MOUSE, PxPosition::from_f32_xy(start.x + dx, start.y));
            v.frames(2);
        }
    }
    v.pointer_move(MOUSE, end);
    v.frames(2);
    v.pointer_release(MOUSE, end, Left);
    v.frames(4);
    v.run(|| ui.with(|s| s.config.settings.debounce))
}

#[test]
fn drag_to_pointer_or_finely_from_current_value() {
    // Same 50% movement, from a press away from the original 20 ms.
    assert_eq!(drag_debounce(ModifiersState::empty(), false), 85);
    assert_eq!(drag_debounce(ModifiersState::empty(), true), 85);
    assert_eq!(drag_debounce(ModifiersState::SHIFT, true), 25);
}

#[test]
#[ignore = "KEYS-ALIGN-32: 0.5.4 drops the first Shift movement beyond 3 px"]
fn fine_drag_with_a_single_movement_past_threshold() {
    assert_eq!(drag_debounce(ModifiersState::SHIFT, false), 25);
}
