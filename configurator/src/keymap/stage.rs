use super::*;
use crate::editor::Lights;
use board::{FROM_BOARD, PERSONAL};
use compost_components::modifier::Brush;
use compost_ui::{DrawModifierContent, DrawModifierContext, DrawModifierNode};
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
/// Where the face ends and the foot begins, as a share of the height.
fn lift(h: f64, foot: f64) -> f32 {
    (1. - foot / h) as f32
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
#[derive(Clone, Copy)]
enum Spot {
    /// The whole key.
    Face(f32),
    /// Only the line at its foot, while the key waits for paint.
    Foot(f32),
    /// A light round the case.
    Case,
}
fn lit(rgb: u32, light: Spot) -> Brush {
    match light {
        Spot::Face(lift) if rgb == BLACK => gradient(&[
            (0., board::UNLIT[0]),
            (lift, board::UNLIT[1]),
            (lift, board::UNLIT_FOOT),
        ]),
        Spot::Face(lift) => {
            let rgb = glow(rgb);
            gradient(&[(0., rgb), (lift, rgb), (lift, shade(rgb))])
        }
        Spot::Foot(lift) => gradient(&[
            (0., board::BLANK[0]),
            (lift, board::BLANK[1]),
            (lift, shade(glow(rgb))),
        ]),
        Spot::Case => gradient(&[(0., rgb), (1., rgb)]),
    }
}
// Observing time here invalidates only this paint node. Keyboard geometry,
// hit testing, legends and interaction state do not depend on frame time.
struct LedPaint {
    frame: State<u32>,
    pixel: Preview,
    light: Spot,
}
impl DrawModifierNode for LedPaint {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let rgb = self.pixel.sample(self.frame.get());
        // A light round the case that is off isn't there to see.
        if rgb == BLACK && matches!(self.light, Spot::Case) {
            content.draw(ctx.render_input);
        } else {
            lit(rgb, self.light).draw(ctx, content);
        }
    }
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
pub(super) fn face(m: Modifier, h: f64, foot: f64, edge: u32) -> Modifier {
    let lift = lift(h, foot);
    let top = (HAIR / h) as f32;
    m.background(gradient(&[
        (0., board::KEY_EDGE),
        (top, board::KEY_EDGE),
        (top, board::KEY[0]),
        (lift, board::KEY[1]),
        (lift, edge),
    ]))
}
/// Rounds off a key: a frame in the colour of the ground around it. Unlike a
/// clip it has smooth edges, and it costs a single shape.
pub(super) fn round_off([w, h]: [f64; 2], radius: f64, ground: u32) {
    // Enough to reach the corner from an arc inside it.
    let frame = (radius * 0.42).ceil();
    spacer().modifier(
        Modifier::new()
            .required_size(Dp(w + 2. * frame), Dp(h + 2. * frame))
            .border_with_shape(Dp(frame), color(ground), rounded(radius + frame)),
    );
}
/// One stroke of the brush: a single step to undo, and whether it erases.
type Gesture = Option<(Arc<()>, bool)>;
struct Stroke(Ui, usize, State<Gesture>);
impl PointerInputModifierNode for Stroke {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        let Self(ui, key, gesture) = *self;
        for event in input.pointer_changes {
            let Some(pos) = event.position() else {
                continue;
            };
            let hit = match event.content {
                Event::Pressed(button @ (PressKeyEventType::Left | PressKeyEventType::Right)) => {
                    gesture.set(Some((Arc::new(()), button == PressKeyEventType::Right)));
                    ui.with(|s| s.set_drag(Some((event.pointer_id, pos))));
                    Some(key)
                }
                Event::Moved(_)
                    if ui.with(|s| s.drag().is_some_and(|(id, _)| id == event.pointer_id)) =>
                {
                    ui.with(|s| {
                        s.bounds
                            .lock()
                            .unwrap()
                            .iter()
                            .position(|rect| rect.contains(pos))
                            .filter(|&k| k != s.key)
                    })
                }
                Event::Released(_) | Event::Cancelled(_) => {
                    gesture.set(None);
                    ui.with(|s| s.set_drag(None));
                    None
                }
                _ => continue,
            };
            if let Some(k) = hit
                && let Some((id, erase)) = gesture.get()
            {
                ui.with_mut(|s| {
                    let brush = if erase { None } else { s.brush_colour() };
                    let slot = if erase {
                        0
                    } else {
                        s.slot.map_or(0, |i| i as u8 + 1)
                    };
                    s.key = k;
                    s.hit = s.hit.wrapping_add(1);
                    s.adjust(id, |c| {
                        c.paint[k] = brush;
                        c.paint_slots[k] = slot
                    });
                });
                event.consume()
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Placement {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    scale: f64,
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
    let foot = (scale * board::FOOT).round().max(3.);
    let waiting = e.painting() && !(c.paint[k].is_some() && c.light.show_paint);
    let light = if waiting {
        Spot::Foot(lift(h, (scale * board::PAINT_FOOT).round().max(3.)))
    } else {
        Spot::Face(lift(h, foot))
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
    let radius = (scale * board::RADIUS).round().max(4.);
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
            m = m.push_pointer_preview_input(Stroke(ui, k, gesture))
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
    // Keep the hit box within the physical key. Material's clickable surface
    // reserves at least 48 dp, which would overlap adjacent keys at 600 dp.
    let m = if let Some(pixel) = moving {
        m.push_draw(LedPaint {
            frame,
            pixel,
            light,
        })
    } else if let Some(rgb) = still {
        m.background(lit(rgb, light))
    } else {
        face(m, h, foot, edge)
    };
    let m = m.clickable(compost_foundation::modifier::ClickableArgs {
        label: Some(format!("{}: {label}", key.id)),
        on_click: (move || {
            ui.with_mut(|s| {
                if s.page == Page::Typing {
                    s.navigate(Page::Keymap);
                    s.layer = 1;
                }
                if !s.painting() {
                    s.select(k);
                    s.hit = s.hit.wrapping_add(1);
                }
            })
        })
        .into(),
        ..Default::default()
    });
    // Measure the legend inside a fixed-size hit target. Wrapping the text
    // modifier to the key height costs more on scaled page switches.
    boxed()
        .modifier(m)
        .alignment(Alignment::TopStart)
        .children(move || {
            round_off([w, h], radius, board::GROUND);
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
fn tabs(ui: Ui) {
    let e = ui.get();
    let layers = e
        .config
        .map
        .layers
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let count = KEYS
                .iter()
                .filter(|k| e.config.map.keys[i][k.index].code != 1)
                .count();
            let name = layer(item.name);
            Choice::new(
                i,
                match (i, count) {
                    (0, _) => name.to_owned(),
                    (_, 0) => format!("{name}  empty"),
                    _ => format!("{name}  {count}"),
                },
            )
        })
        .collect();
    view_switch(layers, e.layer, move |i: usize| {
        ui.with_mut(|s| s.layer = i)
    });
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
        chip(value.clone(), mask != 0, move |_| open.set(!open.get())).opens_menu(true);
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
            let mut caption = String::new();
            if !action.plain().is_empty()
                && !action.shift().is_empty()
                && action.plain() != action.shift()
            {
                caption = format!(
                    "{} plain · {} with Shift       ",
                    action.plain(),
                    action.shift()
                );
            }
            caption += "Faded keys fall through to the parent layer.";
            note(caption)
        }
        Page::Lighting => note(if e.config.light.indicators_over_off {
            "Preview at your brightness. Indicators show over the zone, even when it’s off."
        } else {
            "Preview at your brightness. Turning the zone off hides the indicators."
        }),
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
    // Only animated draw modifiers subscribe to time. No task runs while paused.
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
                    row().modifier(size(shown, TABS)).children(move || {
                        row()
                            .modifier(
                                Modifier::new()
                                    .fill_max_height()
                                    .horizontal_scroll(scroll)
                                    .size_in(Some(Dp(shown)), None, None, None),
                            )
                            .main_axis_alignment(if width < frame::WIDE - frame::RAIL {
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
    spacer().modifier(
        size(case, height)
            .outer_shadow(Elevation::Panel, rounded(board::CASE_RADIUS))
            .background_with_shape(color(board::GROUND), rounded(board::CASE_RADIUS)),
    );
    if e.page == Page::Lighting && e.lights != Lights::Indicators {
        let side = (board::LED * scale).round().max(GAP_XS);
        for led in LEDS.iter().filter(|l| l.key.is_none()) {
            let pixel = preview(&e, *led);
            let still = (!pixel.animated()).then(|| pixel.sample(130));
            if still == Some(BLACK) {
                continue;
            }
            // The centres stand half the keys' gap inside the case.
            let along = |at: u8, most: f64, room: f64| {
                board::SPACE + (room - 2. * board::SPACE) * f64::from(at) / most - side / 2.
            };
            let base = Modifier::new()
                .offset(Dp(along(led.x, 224., case)), Dp(along(led.y, 64., height)))
                .size(Dp(side), Dp(side));
            spacer().modifier(if let Some(rgb) = still {
                base.background_with_shape(color(rgb), rounded(side / 2.))
            } else {
                base.clip_shape(rounded(side / 2.)).push_draw(LedPaint {
                    frame,
                    pixel,
                    light: Spot::Case,
                })
            });
        }
    }
    let space = (board::SPACE * scale).round().max(GAP_XS);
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
