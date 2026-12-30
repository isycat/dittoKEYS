use super::*;
use crate::editor::Lights;
use board::{FROM_BOARD, PERSONAL};
use compost_components::modifier::Brush;
use compost_ui::{PxPosition, PxRect};
use ditto::{DittoModifier as _, Elevation};
use std::sync::Arc;
pub(super) fn origin(e: &Editor, id: u16) -> Option<u32> {
    if let Some(key) = e.info().custom_key(id) {
        return Some(if key.board { FROM_BOARD } else { PERSONAL });
    }
    match id {
        0x7e07 | 0x7e0a..=0x7e0e | 0x7e10..=0x7e1f | 0x7700..=0x7707 => Some(PERSONAL),
        0x7820 => Some(FROM_BOARD),
        _ => None,
    }
}
pub(super) fn legends(e: &Editor, code: u16) -> (String, String) {
    let c = &*e.config;
    let plain = name(c, code);
    match code {
        0 => ("∅".into(), String::new()),
        0x7e07 => (
            name(c, c.settings.dance[0]),
            format!("2× {}", name(c, c.settings.dance[1])),
        ),
        0x7e0a..=0x7e0d => {
            let i = (code - 0x7e0a) as usize;
            let (tap, hold) = c.settings.tap_hold[i];
            (
                name(c, hold),
                format!("TH{} · {}", i + 1, name(c, tap & 255)),
            )
        }
        0x7e10..=0x7e1f => {
            let t = &c.texts[(code - 0x7e10) as usize];
            (
                plain,
                if t.shift().is_empty() {
                    "types".to_string()
                } else {
                    format!("⇧ {}", t.shift())
                },
            )
        }
        0x5221..=0x5224 => (plain, "hold".into()),
        0x5261..=0x5264 => (plain.trim_start_matches("Toggle ").into(), "toggle".into()),
        0x5200..=0x5204 => (
            plain.trim_start_matches("Switch to ").into(),
            "switch".into(),
        ),
        0x7e06 => ("Boot".into(), "0.5 s".into()),
        0x100..=0x1fff => (
            name(c, code & 255),
            plain
                .rsplit_once('+')
                .map_or(String::new(), |(m, _)| m.to_string()),
        ),
        0xa8..=0xae => (plain, "media".into()),
        0x7820..=0x782a => (plain, "lighting".into()),
        0xe4 | 0xe5 | 0xe7 => (name(c, code - 4), String::new()),
        _ => {
            if let Some(custom) = e.info().custom_key(code) {
                // Two words take the two lines of a key.
                if let Some((first, rest)) = custom.title.split_once(' ')
                    && custom.board
                {
                    return (first.into(), rest.to_lowercase());
                }
                (
                    custom.title.clone(),
                    if custom.board { "board" } else { "yours" }.into(),
                )
            } else {
                (plain, String::new())
            }
        }
    }
}
fn gradient(stops: &[(f32, u32)]) -> Brush {
    Brush::linear_gradient(
        [0., 0.],
        [0., f32::INFINITY],
        stops.iter().map(|(pos, c)| (*pos, color(*c))),
    )
}
/// A light on a key. What it leaves dark shows the unlit key under it.
fn glow(rgb: u32) -> u32 {
    let floor = board::UNLIT[1];
    let part = |colour: u32, shift: u32| (colour >> shift) & 255;
    let lowest = part(floor, 0);
    let peak = [16, 8, 0].map(|i| part(rgb, i)).into_iter().max().unwrap();
    let dark = lowest.saturating_sub(peak);
    [16, 8, 0]
        .map(|i| (part(rgb, i) + part(floor, i) * dark / lowest) << i)
        .into_iter()
        .sum()
}
/// The same colour in the shade of the key's foot.
fn shade(rgb: u32) -> u32 {
    (rgb & 0xfefefe) >> 1
}
#[test]
fn an_unlit_key_is_grey_and_a_lit_one_keeps_its_colour() {
    assert_eq!(glow(BLACK), board::UNLIT[1]);
    for rgb in [0xff0000, 0x0000ff, 0x8a5cff, WHITE] {
        assert_eq!(glow(rgb), rgb);
    }
}
/// Stack two ordinary Compost surfaces. The bottom colour belongs to the
/// base. It must not replace the bottom corners of the key's face.
fn key_surfaces(pos: Placement, foot: f64, edge: u32, waiting: bool, light: Option<u32>) {
    let Placement { w, h, scale, .. } = pos;
    let shape = rounded(board::RADIUS * scale);
    let (face, base) = match light {
        None => (board::KEY, edge),
        Some(rgb) if waiting => (
            board::BLANK,
            if rgb == BLACK {
                board::KEY_FOOT
            } else {
                shade(glow(rgb))
            },
        ),
        Some(BLACK) => (board::UNLIT, board::UNLIT_FOOT),
        Some(rgb) => ([glow(rgb); 2], shade(glow(rgb))),
    };
    spacer().modifier(size(w, h).background_with_shape(color(base), shape));
    let surface = size(w, h - foot);
    spacer().modifier(if face[0] == face[1] {
        surface.background_with_shape(color(face[0]), shape)
    } else {
        surface
            .clip_shape(shape)
            .background(gradient(&[(0., face[0]), (1., face[1])]))
    });
}
pub(super) fn shorten(label: &str, w: f64, sz: f64) -> String {
    let mut available = w / sz;
    let mut chars = String::new();
    for c in label.chars() {
        let glyph = match c {
            'i' | 'l' | '.' | ' ' | '/' | '!' | ':' | ',' | '\'' | '|' => 0.3,
            'm' | 'W' | 'M' | 'w' | '…' => 0.92,
            c if c.is_uppercase() => 0.69,
            _ => 0.555,
        };
        available -= glyph;
        if available < 0. {
            while available < 0.24 && !chars.is_empty() {
                chars.pop();
                available += 0.55;
            }
            chars.push('…');
            break;
        }
        chars.push(c);
    }
    chars
}
/// One stroke of the brush: a single step to undo, and whether it erases.
type Gesture = Option<(Arc<()>, bool)>;
struct Stroke(Ui, usize, State<Gesture>, Option<Arc<[PxRect; 32]>>);
/// Clip the segment between pointer samples against the key. A fast drag can
/// cross several keys without the platform sending a move inside each one.
fn stroke_entry(rect: PxRect, from: PxPosition, to: PxPosition) -> Option<f32> {
    let (mut enter, mut exit) = (0_f32, 1_f32);
    for (start, end, origin, size) in [
        (from.x, to.x, rect.x, rect.width),
        (from.y, to.y, rect.y, rect.height),
    ] {
        let low = origin.to_f32();
        let high = low + size.to_f32();
        if start == end {
            if !(low..high).contains(&start) {
                return None;
            }
        } else {
            let a = (low - start) / (end - start);
            let b = (high - start) / (end - start);
            enter = enter.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    (enter < exit).then_some(enter)
}
impl PointerInputModifierNode for Stroke {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        let Self(ui, key, gesture, ref edges) = *self;
        let edge = edges.is_some();
        for event in input.pointer_changes {
            let pointer = event.pointer_id;
            let active = ui.with(|s| s.drag()).filter(|&(id, _)| id == pointer);
            let hits = match event.content {
                Event::Pressed(button @ (PressKeyEventType::Left | PressKeyEventType::Right)) => {
                    let Some(pos) = event.position() else {
                        continue;
                    };
                    gesture.set(Some((Arc::new(()), button == PressKeyEventType::Right)));
                    ui.with(|s| s.set_drag(Some((pointer, pos))));
                    vec![(0., key)]
                }
                Event::Moved(pos) => {
                    let Some((_, from)) = active else { continue };
                    let mut hits = ui.with(|s| {
                        s.set_drag(Some((pointer, pos)));
                        let crossed = |rects: &[PxRect], from, pos| {
                            rects
                                .iter()
                                .enumerate()
                                .filter(|&(k, _)| edge || k != s.key)
                                .filter_map(|(k, &rect)| {
                                    stroke_entry(rect, from, pos).map(|t| (t, k))
                                })
                                .collect::<Vec<_>>()
                        };
                        if edge {
                            let rects = edges.as_ref().unwrap();
                            let local = |p| {
                                let p = input.local_to_window.inverse_point(p);
                                PxPosition::from_f32_xy(
                                    p.x + rects[key].x.to_f32(),
                                    p.y + rects[key].y.to_f32(),
                                )
                            };
                            crossed(&**rects, local(from), local(pos))
                        } else {
                            crossed(&*s.bounds.lock().unwrap(), from, pos)
                        }
                    });
                    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                    hits
                }
                Event::Released(_) | Event::Cancelled(_) if active.is_some() => {
                    gesture.set(None);
                    ui.with(|s| s.set_drag(None));
                    continue;
                }
                _ => continue,
            };
            event.consume();
            if let Some(&(_, last)) = hits.last()
                && let Some((id, erase)) = gesture.get()
            {
                ui.with_mut(|s| {
                    if edge {
                        let paint = if erase {
                            isycat::EdgePaint::Empty
                        } else {
                            s.edge_brush()
                        };
                        s.adjust(id, |c| {
                            if paint != isycat::EdgePaint::Empty {
                                Editor::reveal_edge(c);
                                c.light.show_paint = true;
                            }
                            for (_, i) in hits {
                                c.edge_paint[i] = paint;
                            }
                        });
                        return;
                    }
                    let brush = if erase { None } else { s.brush_colour() };
                    let slot = if erase {
                        0
                    } else {
                        s.slot.map_or(0, |i| i as u8 + 1)
                    };
                    s.key = last;
                    s.hit = s.hit.wrapping_add(1);
                    s.adjust(id, |c| {
                        if brush.is_some() {
                            c.light.show_paint = true;
                        }
                        for (_, k) in hits {
                            c.paint[k] = brush;
                            c.paint_slots[k] = slot;
                        }
                    });
                });
            }
        }
    }
}
#[cfg(not(target_family = "wasm"))]
#[test]
fn drag_paints_only_edge_leds_and_undo_restores_the_dark_zone() {
    use compost_ui::{MOUSE_POINTER_ID, testing::UiTest};
    use isycat::EdgePaint;
    let view = UiTest::new().viewport(540, 700).scale_factor(1.);
    let mut editor = Editor::default();
    editor.navigate(Page::Lighting);
    editor.show_lights(Lights::Paint);
    editor.slot = Some(2);
    editor.animate = false;
    editor.edit(|c| {
        c.light.zone = 3;
        c.light.under = 4;
        c.light.show_paint = false;
    });
    let initial = editor.config.clone();
    let ui = view.state(editor);
    let mut view = view.content(move || {
        ditto_theme(move || stage(ui, board::NARROWEST)).reduce_motion(true);
    });
    view.frames(3);
    let snapshot = view.accessibility_snapshot().unwrap();
    let points: [_; 32] = std::array::from_fn(|i| {
        let name = format!("Edge LED {}", i + 1);
        let b = snapshot
            .nodes
            .iter()
            .find_map(|(_, n)| (n.label() == Some(&name)).then(|| n.bounds()).flatten())
            .unwrap_or_else(|| panic!("missing {name}"));
        assert!(b.width() >= 14. && b.height() >= 14., "{b:?}");
        PxPosition::from_f32_xy(b.x0.midpoint(b.x1) as f32, b.y0.midpoint(b.y1) as f32)
    });
    for (from, to, button, paint) in [
        (17, 21, PressKeyEventType::Left, EdgePaint::Palette(3)),
        (21, 17, PressKeyEventType::Right, EdgePaint::Empty),
    ] {
        view.pointer_press(MOUSE_POINTER_ID, points[from], button);
        view.frames(1);
        view.pointer_move(MOUSE_POINTER_ID, points[to]);
        view.frames(1);
        view.pointer_release(MOUSE_POINTER_ID, points[to], button);
        view.frames(2);
        view.run(|| {
            ui.with(|s| {
                assert_eq!(s.config.light.zone, 2);
                assert_eq!(s.config.light.under, 0);
                assert!(s.config.light.show_paint);
                assert_eq!(s.config.paint, initial.paint);
                let mut expected = [EdgePaint::Empty; 32];
                expected[17..=21].fill(paint);
                assert_eq!(s.config.edge_paint, expected);
            })
        });
    }
    view.run(|| {
        ui.with_mut(|s| {
            s.history(true);
            assert!(s.config.has_edge_paint());
            s.history(true);
            assert_eq!(s.config, initial);
        })
    });
    for (i, p) in points.into_iter().enumerate() {
        view.click_at(p);
        view.frames(2);
        view.run(|| {
            ui.with(|s| {
                assert_eq!(
                    s.config.edge_paint[i],
                    EdgePaint::Palette(3),
                    "missed LED {}",
                    i + 1
                );
                assert_eq!(s.config.paint, initial.paint);
            })
        });
    }
    view.run(|| {
        ui.with_mut(|s| {
            s.update_colour([46, 201, 202], Arc::new(()));
            for &led in LEDS.iter().filter(|l| l.key.is_none()) {
                assert_eq!(
                    preview(s, led).sample(130),
                    rgb(isycat::lighting::rgb([46, 201, 202]))
                );
            }
        })
    });
}
#[cfg(not(target_family = "wasm"))]
#[test]
fn fast_drag_paints_and_erases_the_keys_between_samples() {
    use compost_ui::{MOUSE_POINTER_ID, testing::UiTest};
    let view = UiTest::new().viewport(540, 700).scale_factor(1.);
    let mut editor = Editor::default();
    editor.navigate(Page::Lighting);
    editor.show_lights(Lights::Paint);
    editor.slot = Some(0);
    editor.animate = false;
    let ui = view.state(editor);
    let mut view = view.content(move || {
        ditto_theme(move || stage(ui, board::NARROWEST)).reduce_motion(true);
    });
    view.frames(3);
    let keys = ["a", "s", "d", "f"].map(|name| KEYS.iter().find(|k| k.id == name).unwrap().index);
    let centre = |k: usize| {
        let b = view.run(|| ui.with(|s| s.bounds.lock().unwrap()[k]));
        PxPosition::from_f32_xy(
            b.x.to_f32() + b.width.to_f32() / 2.,
            b.y.to_f32() + b.height.to_f32() / 2.,
        )
    };
    let (a, f) = (centre(keys[0]), centre(keys[3]));
    for (from, to, button, slot) in [
        (a, f, PressKeyEventType::Left, 1),
        (f, a, PressKeyEventType::Right, 0),
    ] {
        view.pointer_press(MOUSE_POINTER_ID, from, button);
        view.frames(1);
        view.pointer_move(MOUSE_POINTER_ID, to);
        view.frames(1);
        view.pointer_release(MOUSE_POINTER_ID, to, button);
        view.frames(2);
        let slots = view.run(|| ui.with(|s| keys.map(|k| s.config.paint_slots[k])));
        assert_eq!(slots, [slot; 4]);
    }
    view.run(|| {
        ui.with_mut(|s| {
            s.history(true);
            assert_eq!(keys.map(|k| s.config.paint_slots[k]), [1; 4]);
            s.history(true);
            assert!(!s.changed());
        })
    });
}
#[derive(Clone, Copy)]
struct Placement {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
}
fn activate_key(e: &mut Editor, k: usize) {
    let layer = match e.page {
        Page::Typing => Some(1),
        Page::Behaviour => Some(0),
        // The game preview shows the toggle's Fn binding over its base legend.
        Page::Game
            if e.info().defaults.game_key != Some(k) && e.config.map.keys[2][k].code == 0x7e0e =>
        {
            Some(2)
        }
        Page::Game => Some(0),
        _ => None,
    };
    if let Some(layer) = layer {
        e.navigate(Page::Keymap);
        e.layer = layer;
    }
    if !e.painting() {
        e.select(k);
        e.hit = e.hit.wrapping_add(1);
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn preview_click_opens_the_displayed_binding_without_editing_it() {
    use compost_ui::testing::UiTest;
    let view = UiTest::new().viewport(1040, 720).scale_factor(1.);
    let ui = view.state(Editor::default());
    let mut view = view.content(move || {
        ditto_theme(move || stage(ui, 1024.)).reduce_motion(true);
    });
    for (page, id, layer) in [
        (Page::Behaviour, "paus", 0),
        (Page::Game, "g", 2),
        (Page::Game, "f1", 0),
        (Page::Typing, "a", 1),
        (Page::Keymap, "a", 3),
    ] {
        let before = view.run(|| {
            ui.with_mut(|e| {
                e.navigate(page);
                e.layer = 3;
                e.config.clone()
            })
        });
        let k = KEYS.iter().find(|k| k.id == id).unwrap().index;
        view.frames(3);
        let prefix = format!("{id}: ");
        let b = view
            .accessibility_snapshot()
            .unwrap()
            .nodes
            .iter()
            .find_map(|(_, n)| {
                n.label()
                    .is_some_and(|s| s.starts_with(&prefix))
                    .then(|| n.bounds())
                    .flatten()
            })
            .unwrap_or_else(|| panic!("missing {id}"));
        view.click_at(PxPosition::from_f32_xy(
            b.x0.midpoint(b.x1) as f32,
            b.y0.midpoint(b.y1) as f32,
        ));
        view.frames(2);
        view.run(|| {
            ui.with(|e| {
                assert!(e.page == Page::Keymap);
                assert_eq!((e.layer, e.key), (layer, k));
                assert_eq!(e.config, before);
            })
        });
    }
}

fn keycap(
    ui: Ui,
    e: &Editor,
    key: &keyboard_core::Key,
    pos: Placement,
    frame: State<u32>,
    gesture: State<Gesture>,
) {
    let Placement { x, y, w, h, scale } = pos;
    let k = key.index;
    let l = match e.page {
        Page::Keymap => e.layer,
        Page::Typing => 1,
        _ => 0,
    };
    let c = &*e.config;
    let r = c.settings.resolve(&c.map, l, k).unwrap();
    let id = r.binding.code;
    let inherited = r.source != l;
    let mut label = name(c, id);
    if r.mods != 0 {
        label.insert(0, '+');
    }
    let (mut text, mut sub) = legends(e, id);
    // A see-through key may add modifiers of its own.
    let own = c.map.keys[l][k].code;
    let adds = inherited && own > 0xff;
    if adds {
        text = "▽".into();
        sub = mod_names(r.mods);
    }
    let mut edge = if adds {
        board::KEY_FOOT
    } else {
        origin(e, id).unwrap_or(board::KEY_FOOT)
    };
    let holder = l > 0 && c.map.keys[0][k].code == 0x5220 + l as u16;
    let dim = match e.page {
        Page::Behaviour => match e.behaviour {
            1 => id != 0x7e07,
            2 => !(0x7e0a..=0x7e0d).contains(&id),
            _ => !matches!(key.id, "pgup" | "pgdn" | "home" | "end" | "left" | "rght"),
        },
        Page::Typing => {
            if holder {
                text = "AltGr".into();
                sub = "held".into();
                edge = PERSONAL
            }
            !holder && !(0x7e10..=0x7e1f).contains(&id)
        }
        Page::Game => {
            if e.info().defaults.game_key == Some(k) {
                sub = if e.game_active() {
                    "game".into()
                } else if c.game.swap {
                    format!("→ {}", name(c, c.game.target & 0xff))
                } else {
                    "".into()
                };
                edge = PERSONAL;
                false
            } else if c.map.keys[2][k].code == 0x7e0e {
                sub = format!("Fn+{}", key_position(e, k));
                edge = PERSONAL;
                false
            } else {
                id != 0x5222
            }
        }
        _ => false,
    };
    let selected = e.page == Page::Keymap && e.drop_target.unwrap_or(e.key) == k;
    let changed = e.page == Page::Keymap && c.map.keys[l][k].code != DEFAULT.keys[l][k].code;
    let indicator = e.page == Page::Game
        && e.info().defaults.game_key == Some(k)
        && e.game_active()
        && c.game.led
        && c.light.game.is_some()
        && (c.light.zone != 3 || c.light.indicators_over_off);
    let pixel = if e.page == Page::Lighting || indicator {
        LEDS.iter()
            .find(|led| led.key == Some(k))
            .map(|&led| preview(e, led))
    } else {
        None
    };
    let waiting = e.painting() && !(c.paint[k].is_some() && c.light.show_paint);
    let foot = scale
        * if waiting {
            board::PAINT_FOOT
        } else {
            board::FOOT
        };
    let moving = pixel.filter(|p| p.animated());
    let still = pixel.filter(|_| moving.is_none()).map(|p| p.sample(130));
    let (ink, shadow) = match still {
        _ if waiting => (board::LEGEND, false),
        Some(BLACK) => (MUTED, false),
        Some(rgb) if bright(rgb) => (board::GROUND, false),
        _ if pixel.is_some() => (WHITE, true),
        _ => (INK, false),
    };
    let radius = scale * board::RADIUS;
    let chosen = e.page == Page::Lighting
        && e.lights == Lights::Indicators
        && e.key == k
        && e.info().defaults.locks.iter().any(|l| l.key == Some(k));
    if selected || holder || chosen {
        let [space, border] = board::RING;
        let outset = space + border;
        spacer().modifier(
            Modifier::new()
                .offset(Dp(x - outset), Dp(y - outset))
                .size(Dp(w + 2. * outset), Dp(h + 2. * outset))
                .background_with_shape(
                    if e.drop_target == Some(k) {
                        Ditto::colors().tertiary
                    } else if holder && !selected {
                        color(WHITE)
                    } else {
                        Ditto::colors().primary
                    },
                    rounded(radius + outset),
                )
                .padding_all(Dp(border))
                .background_with_shape(color(board::GROUND), rounded(radius + space)),
        );
    }
    let mut m = Modifier::new().offset(Dp(x), Dp(y)).size(Dp(w), Dp(h));
    if matches!(e.page, Page::Keymap | Page::Lighting) {
        let bounds = e.bounds.clone();
        m = m.on_globally_positioned(move |r| bounds.lock().unwrap()[k] = r);
        if e.page == Page::Keymap && e.target == Target::Key {
            m = m.push_pointer_preview_input(Drag(ui, Source::Key(k)))
        }
        if e.painting() {
            m = m.push_pointer_preview_input(Stroke(ui, k, gesture, None))
        }
    }
    let [least, most] = board::LEGEND_SIZE;
    let sz = (scale * most).clamp(least, most);
    let small = (scale * board::SUB_SIZE).clamp(least, board::SUB_SIZE);
    let [left, top] = board::INSET.map(|v| (v * scale).round());
    let narrow = w < board::TWO_LEGENDS;
    let room = w - if narrow { left } else { 2. * left };
    let text = if narrow { compact(&text) } else { text };
    // A long name first gives up a little size, then its end.
    let sz = if shorten(&text, room, sz) == text {
        sz
    } else {
        (sz * 0.9).max(least)
    };
    let text = shorten(&text, room, sz);
    let sub = shorten(&sub, room, small);
    let dot = (scale * board::CHANGED).round().max(3.);
    let m = if dim || inherited && !holder && !adds {
        m.alpha(board::FADED)
    } else {
        m
    };
    let m = m.clickable(compost_foundation::modifier::ClickableArgs {
        label: Some(format!("{}: {label}", key.id)),
        on_click: (move || ui.with_mut(|s| activate_key(s, k))).into(),
        ..Default::default()
    });
    // Measure the legend inside a fixed-size hit target. Wrapping the text
    // modifier to the key height costs more on scaled page switches.
    boxed()
        .modifier(m)
        .alignment(Alignment::TopStart)
        .children(move || {
            if let Some(pixel) = moving {
                // Subscribe only the surfaces to frame time, never labels or input.
                boxed().modifier(size(w, h)).children(move || {
                    key_surfaces(pos, foot, edge, waiting, Some(pixel.sample(frame.get())));
                });
            } else {
                key_surfaces(pos, foot, edge, waiting, still);
            }
            let legend = drawn(sz, 500);
            legend_at(
                Modifier::new().offset(Dp(left), Dp(top)),
                &text,
                legend,
                ink,
                shadow,
            );
            if !sub.is_empty() && h >= board::TWO_LEGENDS {
                let small = drawn(small, 500);
                legend_at(
                    Modifier::new().offset(Dp(left), Dp(h - foot - small.height() - GAP_XS)),
                    &sub,
                    small,
                    if pixel.is_some() { ink } else { board::SUB },
                    shadow,
                );
            }
            if changed {
                spacer().modifier(
                    Modifier::new()
                        .offset(Dp(w - dot - GAP_XS), Dp(GAP_XS))
                        .size(Dp(dot), Dp(dot))
                        .background_with_shape(color(WARN), rounded(dot / 2.)),
                );
            }
        });
}

/// Colours so light that a dark legend reads better on them.
fn bright(rgb: u32) -> bool {
    let [_, r, g, b] = rgb.to_be_bytes().map(u32::from);
    r * 54 + g * 183 + b * 19 > 200 * 256
}
fn layer_count_tip(count: usize) -> String {
    let noun = if count == 1 { "key" } else { "keys" };
    format!("{count} {noun} set on this layer")
}

#[test]
fn layer_badges_explain_what_the_number_counts() {
    assert_eq!(layer_count_tip(0), "0 keys set on this layer");
    assert_eq!(layer_count_tip(1), "1 key set on this layer");
    assert_eq!(layer_count_tip(27), "27 keys set on this layer");
}

fn tabs(ui: Ui) {
    let e = ui.get();
    let mut counts = Vec::new();
    let layers = e
        .config
        .map
        .layers
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let tab = Choice::new(i, layer(item.name));
            if i == 0 {
                return tab;
            }
            let count = KEYS
                .iter()
                .filter(|k| e.config.map.keys[i][k.index].code != 1)
                .count();
            counts.push((i, count));
            tab.tip(layer_count_tip(count))
        })
        .collect();
    view_tabs(layers, e.layer, move |i: usize| {
        ui.with_mut(|s| s.layer = i)
    })
    .counts(counts);
}
fn layer_settings(ui: Ui) {
    let e = ui.get();
    let l = e.layer;
    wrap(move || {
        let e = ui.get();
        let map = &e.config.map;
        let holder = KEYS
            .iter()
            .filter(|k| map.keys[0][k.index].code == 0x5220 + l as u16)
            .map(|k| key_position(&e, k.index))
            .collect::<Vec<_>>()
            .join(", ");
        text(layer(map.layers[l].name)).style(Ditto::types().label);
        if !holder.is_empty() {
            text(format!("·  while {holder} is held")).color(quiet());
        }
        text("Keys it doesn’t set fall through to").color(quiet());
        let parents = map
            .layers
            .iter()
            .enumerate()
            .filter(|(i, _)| map.clone().set_parent(l, *i))
            .map(|(i, info)| Pickable::new(i, layer(info.name)))
            .collect();
        select_field(
            parents,
            map.layers[l].parent,
            move |i: usize| {
                ui.with_mut(|s| {
                    s.edit(|c| {
                        c.map.set_parent(l, i);
                    })
                })
            },
            "Fall through to",
        )
        .modifier(Modifier::new().width(Dp(PARENT)));
        text("and also hold").color(quiet());
        let mask = map.layers[l].fallback_mods;
        let value = if mask == 0 {
            "nothing".into()
        } else {
            mod_names(mask)
        };
        held_modifiers(ui, value, mask);
        let mut at = l;
        let mut chain = Vec::new();
        for _ in &map.layers {
            chain.push(layer(map.layers[at].name));
            if at == 0 {
                break;
            }
            at = map.layers[at].parent;
        }
        text(format!("Chain   {}", chain.join(" → "))).color(quiet());
    });
}
/// Several modifiers can be held at once, so each is ticked in a menu.
fn held_modifiers(ui: Ui, value: String, mask: u8) {
    let open = remember(|| false);
    let set = move |change: fn(u8, u8) -> u8, bit: u8| {
        ui.with_mut(|s| {
            let l = s.layer;
            s.edit(|c| {
                let mask = &mut c.map.layers[l].fallback_mods;
                *mask = change(*mask, bit)
            })
        })
    };
    boxed().children(move || {
        chip(value.clone(), mask != 0, move |_| open.set(!open.get()))
            .opens_menu(true)
            .menu_open(open.get());
        if open.get() {
            menu(
                move || open.set(false),
                move || {
                    std::iter::once(
                        MenuItem::new("Nothing", move || set(|_, _| 0, 0))
                            .checked(mask == 0)
                            .into(),
                    )
                    .chain(MODS.into_iter().enumerate().map(|(i, name)| {
                        let bit = 1 << i;
                        MenuItem::new(name, move || set(|mask, bit| mask ^ bit, bit))
                            .checked(mask & bit != 0)
                            .into()
                    }))
                    .collect::<Vec<MenuEntry>>()
                },
            );
        }
    });
}
fn legend(ui: Ui) {
    let e = ui.get();
    match e.page {
        Page::Keymap => {
            flow_row()
                .item_spacing(Dp(GAP_XL))
                .line_spacing(Dp(GAP_XS))
                .children(move || {
                    for (shade, label) in [
                        (PERSONAL, "From your firmware"),
                        (FROM_BOARD, "From the board"),
                        (WARN, "Changed from your firmware’s default"),
                    ] {
                        line_of(GAP_S, move || {
                            swatch(shade, CARD_GAP, board::RING[0]);
                            text(label).style(Ditto::types().small).color(quiet());
                        });
                    }
                    if ui.with(|s| s.layer > 0) {
                        text("Faded legends fall through to the parent layer")
                            .style(Ditto::types().small)
                            .color(quiet());
                    }
                });
        }
        Page::Typing => {
            let action = &e.config.texts[e.text_slot];
            let mut with_shift = None;
            if !action.plain().is_empty()
                && !action.shift().is_empty()
                && action.plain() != action.shift()
            {
                let both = format!("{} plain · {} with", action.plain(), action.shift());
                with_shift = Some(Said::from(both).keys(["Shift"]));
            }
            flow_row()
                .modifier(wide())
                .item_spacing(Dp(GAP_XL))
                .line_spacing(Dp(EDGE))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    if let Some(with_shift) = with_shift.clone() {
                        note(with_shift);
                    }
                    note("Faded keys fall through to the parent layer.");
                });
        }
        Page::Lighting if e.lights == Lights::Indicators => {
            note(if e.config.light.indicators_over_off {
                "Indicators stay lit when the zone is off."
            } else {
                "Turning the zone off hides the indicators."
            })
        }
        _ => {}
    }
}
// Anchor each tick to the start, so fractional periods don't drift. A late
// frame skips missed ticks instead of submitting a burst of stale frames.
fn next_preview(elapsed: std::time::Duration, rate: u128) -> std::time::Duration {
    const SECOND: u128 = 1_000_000_000;
    let tick = elapsed.as_nanos() * rate / SECOND + 1;
    std::time::Duration::from_nanos((tick * SECOND).div_ceil(rate) as u64)
}

#[test]
fn lighting_deadlines_skip_unneeded_refreshes_without_drift() {
    use std::time::Duration;
    for rate in [10, 24, 30, 59, 60] {
        let mut elapsed = Duration::ZERO;
        for _ in 0..rate {
            elapsed = next_preview(elapsed, rate);
        }
        assert_eq!(elapsed, Duration::from_secs(1));
    }
    let tick = Duration::from_nanos(16_666_667);
    assert_eq!(next_preview(Duration::from_millis(4), 60), tick);
    assert_eq!(next_preview(tick, 60), Duration::from_nanos(33_333_334));
    assert_eq!(
        next_preview(Duration::from_millis(247), 60),
        Duration::from_millis(250)
    );
}

pub fn stage(ui: Ui, width: f64) {
    let e = ui.get();
    // Only animated backgrounds subscribe to time. No task runs while paused.
    let frame = remember(|| 130u32);
    let light = e.config.light;
    let running = e.page == Page::Lighting
        && e.animate
        && LEDS.iter().any(|&led| preview(&e, led).animated());
    let reactive = matches!(light.effect, 8 | 9);
    let stop_after_hit = reactive && !matches!(light.under, 2 | 3);
    let trigger = if reactive { e.hit } else { 0 };
    let rate = u128::from(e.config.fps.clamp(1, 60));
    compost_ui::launch(
        (running, trigger, light.effect, light.under, rate),
        async move {
            if !running {
                return;
            }
            use compost_ui::time::{frame_time, sleep_until};
            let start = frame_time();
            let mut elapsed = std::time::Duration::ZERO;
            loop {
                sleep_until(start + next_preview(elapsed, rate)).await;
                elapsed = frame_time().saturating_duration_since(start);
                frame.set(elapsed.as_millis() as u32);
                if stop_after_hit && elapsed.as_millis() >= 1050 {
                    break;
                }
            }
        },
    );

    // Everything about the drawing follows from the room there is and never
    // from the page, so the keyboard stays where it is.
    let edge = KEYS.iter().map(|k| k.x + k.width).fold(0., f32::max) as f64;
    let case = width.clamp(board::NARROWEST, board::WIDEST);
    let pitch = (case - 2. * board::PAD) / edge;
    let scale = pitch / board::PITCH;
    let rows = KEYS.iter().map(|k| k.y).fold(0., f32::max) as f64;
    let second = KEYS
        .iter()
        .map(|k| k.y)
        .filter(|&y| y > 0.)
        .fold(f32::MAX, f32::min) as f64;
    // The board leaves half a key under the function row; the drawing less.
    let break_ = second - 1. - board::BREAK / board::PITCH;
    let height = 2. * board::PAD + (rows + 1. - break_) * pitch;
    let shown = width.min(case);
    let page = e.page;
    boxed()
        .modifier(wide())
        .alignment(Alignment::TopCenter)
        .children(move || {
            column()
                .modifier(Modifier::new().width(Dp(shown)))
                .children(move || {
                    // One row that never wraps gives every page the same keyboard.
                    let scroll =
                        compost_ui::key(page as usize, || remember(ScrollableController::new));
                    // Align the first label with the case while keeping the tab's
                    // full 10 dp of pointer padding on its leading edge.
                    let tabs = matches!(page, Page::Keymap | Page::Lighting | Page::Behaviour);
                    let inset = if tabs {
                        Dp(-ditto::VIEW_TAB_INSET.0)
                    } else {
                        Dp::ZERO
                    };
                    // Expand into the start gutter only. Offsetting a row of
                    // unchanged width also pulls the trailing controls inward.
                    let bar_width = Dp(shown - inset.0);
                    // Required size centres the overflow, so move the
                    // remaining half of the inset to the leading edge.
                    let bar = Modifier::new()
                        .offset(Dp(inset.0 / 2.), Dp::ZERO)
                        .required_size(bar_width, Dp(TABS));
                    row().modifier(bar).children(move || {
                        row()
                            .modifier(
                                Modifier::new()
                                    .fill_max_height()
                                    .horizontal_scroll(scroll)
                                    .size_in(Some(bar_width), None, None, None),
                            )
                            .main_axis_alignment(if !tabs && width < frame::WIDE - frame::RAIL {
                                MainAxisAlignment::Center
                            } else {
                                MainAxisAlignment::Start
                            })
                            .item_spacing(Dp(GAP))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || toolbar(ui, shown));
                    });
                    gap(HAIR, GAP);
                    let scroll = remember(ScrollableController::new);
                    boxed()
                        .modifier(
                            size(shown, height)
                                .horizontal_scroll(scroll)
                                .width(Dp(case)),
                        )
                        .alignment(Alignment::TopStart)
                        .children(move || drawing(ui, [case, height], pitch, scale, break_, frame));
                    let e = ui.get();
                    if matches!(e.page, Page::Behaviour | Page::Game) {
                        gap(HAIR, GAP_XS);
                        return;
                    }
                    gap(HAIR, CARD_GAP);
                    if e.painting() {
                        panels::paint_tools(ui);
                        gap(HAIR, GAP);
                    }
                    if e.page == Page::Lighting && e.lights != Lights::Indicators {
                        panels::underglow(ui);
                        return;
                    }
                    if e.page == Page::Keymap && e.layer != 0 {
                        layer_settings(ui);
                        gap(HAIR, GAP);
                    }
                    legend(ui);
                    gap(HAIR, GAP_XS);
                });
        });
}
fn toolbar(ui: Ui, width: f64) {
    match ui.with(|s| s.page) {
        Page::Keymap => tabs(ui),
        Page::Game => {
            badge(if ui.with(|s| s.game_active()) {
                "Game mode on"
            } else {
                "Game mode off"
            })
            .tone(if ui.with(|s| s.game_active()) {
                Tone::Chosen
            } else {
                Tone::Quiet
            });
        }
        Page::Typing => {
            text("AltGr")
                .style(Ditto::types().title)
                .color(Ditto::colors().primary);
        }
        page => panels::toolbar(ui, page, width),
    }
}
fn edge_rect(x: u8, y: u8, case: f64, height: f64) -> [f64; 4] {
    let axis = |position: u8, last: u8, extent: f64, count: f64| {
        let corner = position == 0 || position == last;
        let inset = board::PAD / 2.;
        let middle = inset + (extent - 2. * inset) * f64::from(position) / f64::from(last);
        let size = if corner {
            board::PAD
        } else {
            (extent / count).min(48.)
        };
        (middle - size / 2., size)
    };
    let (left, w) = axis(x, 224, case, 14.);
    let (top, h) = axis(y, 64, height, 5.);
    [left, top, w, h]
}

fn drawing(
    ui: Ui,
    [case, height]: [f64; 2],
    pitch: f64,
    scale: f64,
    break_: f64,
    frame: State<u32>,
) {
    let gesture = remember(|| None::<(Arc<()>, bool)>);
    let e = ui.get();
    let edges = e.painting().then(|| {
        let mut rects = [PxRect::ZERO; 32];
        for led in LEDS.iter().filter(|l| l.key.is_none()) {
            let [x, y, width, height] =
                edge_rect(led.x, led.y, case, height).map(|d| compost_ui::Px::from(Dp(d)));
            rects[isycat::board::edge_index(led.perimeter)] = PxRect {
                x,
                y,
                width,
                height,
            };
        }
        Arc::new(rects)
    });
    spacer().modifier(
        size(case, height)
            .outer_shadow(Elevation::Panel, rounded(board::CASE_RADIUS))
            .border_with_shape(
                Dp(HAIR),
                color(board::CASE_EDGE),
                rounded(board::CASE_RADIUS),
            )
            .clip_shape(rounded(board::CASE_RADIUS))
            .background(gradient(&[
                (0., board::CASE_TOP),
                (0.06, board::CASE_MID),
                (1., board::GROUND),
            ])),
    );
    if e.page == Page::Lighting && e.lights != Lights::Indicators {
        // Keep the light independent of the pointer target. Both lighting
        // views use the same scaled emitter. Only Effect previews its halo.
        let painting = e.painting();
        let diameter = board::LED * scale;
        for led in LEDS.iter().filter(|l| l.key.is_none()) {
            let pixel = preview(&e, *led);
            let [x, y, w, h] = edge_rect(led.x, led.y, case, height);
            let centre = [x + w / 2., y + h / 2.];
            boxed()
                .modifier(
                    Modifier::new()
                        .offset(Dp(centre[0] - diameter / 2.), Dp(centre[1] - diameter / 2.))
                        .size(Dp(diameter), Dp(diameter)),
                )
                .children(move || {
                    let rgb = pixel.sample(if pixel.animated() { frame.get() } else { 130 });
                    let disc = rounded(diameter / 2.);
                    let base = size(diameter, diameter);
                    spacer().modifier(if rgb == BLACK {
                        base.background_with_shape(color(board::KEY_EDGE), disc)
                    } else if painting {
                        base.background_with_shape(color(rgb), disc)
                    } else {
                        compost_components::modifier::glow(
                            base,
                            faint(rgb, 0.72),
                            Dp(diameter * 0.75),
                            disc,
                        )
                        .background_with_shape(color(rgb), disc)
                    });
                });
            if e.painting() {
                // Wide hit areas along the rim, without taking any space from keys.
                let i = isycat::board::edge_index(led.perimeter);
                boxed()
                    .modifier(
                        Modifier::new()
                            .offset(Dp(x), Dp(y))
                            .size(Dp(w), Dp(h))
                            .push_pointer_preview_input(Stroke(ui, i, gesture, edges.clone()))
                            .clickable(compost_foundation::modifier::ClickableArgs {
                                label: Some(format!("Edge LED {}", i + 1)),
                                on_click: (move || {
                                    ui.with_mut(|s| {
                                        let paint = s.edge_brush();
                                        if s.config.edge_paint[i] != paint {
                                            s.edit(|c| {
                                                if paint != isycat::EdgePaint::Empty {
                                                    Editor::reveal_edge(c);
                                                    c.light.show_paint = true;
                                                }
                                                c.edge_paint[i] = paint;
                                            });
                                        }
                                    })
                                })
                                .into(),
                                ..Default::default()
                            }),
                    )
                    .children(|| {});
            }
        }
    }
    let space = (board::SPACE * scale).round();
    for key in KEYS {
        let x = board::PAD + key.x as f64 * pitch;
        let row = key.y as f64;
        let row = if row > 0. { row - break_ } else { row };
        let y = board::PAD + row * pitch;
        let pos = Placement {
            x: x.round(),
            y: y.round(),
            w: (x + key.width as f64 * pitch).round() - x.round() - space,
            h: (y + pitch).round() - y.round() - space,
            scale,
        };
        compost_ui::key(key.index, || keycap(ui, &e, &key, pos, frame, gesture));
    }
}
