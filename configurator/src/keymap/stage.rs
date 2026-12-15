use super::*;
use crate::editor::LayerMenu;
use compost_components::{
    modifier::{Brush, ModifierExt as _},
    shape_def::{RoundedCorner, Shape},
};
use std::sync::Arc;
const PERSONAL: u32 = 0x9d8ff0;
const BOARD: u32 = 0x5fb3cc;
pub(super) fn origin(e: &Editor, id: u16) -> Option<u32> {
    if let Some(key) = e.info().custom_key(id) {
        return Some(if key.board { BOARD } else { PERSONAL });
    }
    match id {
        0x7e07 | 0x7e0a..=0x7e0e | 0x7e10..=0x7e1f | 0x7700..=0x7707 => Some(PERSONAL),
        0x7820 => Some(BOARD),
        _ => None,
    }
}
pub(super) fn legends(e: &Editor, code: u16) -> (String, String) {
    let c = &*e.config;
    let plain = name(c, code);
    match code {
        0 => ("∅".into(), String::new()),
        0x7e07 => (
            e.info()
                .custom_key(code)
                .map_or(plain, |entry| entry.title.clone()),
            "tap dance".into(),
        ),
        0x7e0a..=0x7e0d => {
            let i = (code - 0x7e0a) as usize;
            let (tap, hold) = c.settings.tap_hold[i];
            (
                name(c, hold),
                format!("TH{} · tap {}", i + 1, name(c, tap & 255)),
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
        0x7e06 => ("Boot".into(), "hold 0.5 s".into()),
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
pub(super) fn face(m: Modifier, h: f64, radius: f64, edge: u32, lit: Option<u32>) -> Modifier {
    let lift = 1. - (3.55 / h).clamp(0.055, 0.085) as f32;
    let top = (1. / h) as f32;
    let grad = if let Some(rgb) = lit {
        gradient(&[(0., rgb), (lift, rgb), (lift, (rgb & 0xfefefe) >> 1)])
    } else {
        gradient(&[
            (0., 0x4d4b60),
            (top, 0x4d4b60),
            (top, 0x363545),
            (lift, 0x292835),
            (lift, edge),
        ])
    };
    m.clip_shape(rounded(radius)).background(grad)
}
struct Stroke(Ui, usize, State<Option<Arc<()>>>);
impl PointerInputModifierNode for Stroke {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        let Self(ui, key, gesture) = *self;
        for event in input.pointer_changes {
            let Some(pos) = event.position() else {
                continue;
            };
            let erase = matches!(event.content, Event::Pressed(PressKeyEventType::Right));
            let hit = match event.content {
                Event::Pressed(PressKeyEventType::Left | PressKeyEventType::Right) => {
                    gesture.set(Some(Arc::new(())));
                    ui.with_mut(|s| s.drag = (!erase).then_some((event.pointer_id, pos)));
                    Some(key)
                }
                Event::Moved(_)
                    if ui.with(|s| s.drag.is_some_and(|(id, _)| id == event.pointer_id)) =>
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
                    ui.with_mut(|s| s.drag = None);
                    None
                }
                _ => continue,
            };
            if let Some(k) = hit
                && let Some(id) = gesture.get()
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
    now: u32,
    gesture: State<Option<Arc<()>>>,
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
    if inherited {
        sub = if r.mods != 0 {
            format!("+{}", mod_names(r.mods))
        } else {
            String::new()
        }
    }
    let mut edge = if inherited {
        0x1b1a24
    } else {
        origin(e, id).unwrap_or(0x1b1a24)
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
                    format!("→ {}", name(c, c.game.target))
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
    let lit = if e.page == Page::Lighting || indicator {
        LEDS.iter()
            .find(|led| led.key == Some(k))
            .map(|&led| preview(e, led, now))
    } else {
        None
    };
    let ink = if dim {
        0x656474
    } else if inherited && !holder {
        0x706f7d
    } else if lit.is_some_and(|p| ((p >> 16) * 3 + ((p >> 8) & 255) * 6 + (p & 255)) > 1430) {
        BG
    } else {
        INK
    };
    let selected_outline = selected || holder || (e.page == Page::Lighting && e.key == k);
    let radius = (scale * if selected_outline { 1.1 } else { 0.6 }).max(3.);
    if selected_outline {
        let border = (scale * 0.22).round().max(1.);
        let outset = border + (scale * 0.12).round();
        spacer().modifier(
            Modifier::new()
                .offset(Dp(x - outset), Dp(y - outset))
                .size(Dp(w + 2. * outset), Dp(h + 2. * outset))
                .background_with_shape(
                    color(if e.drop_target == Some(k) {
                        TEAL
                    } else if holder && !selected {
                        0xffffff
                    } else {
                        ACCENT
                    }),
                    rounded(radius + outset),
                )
                .padding_all(Dp(border))
                .background_with_shape(color(0x14131b), rounded(radius + outset - border)),
        );
    }
    let mut m = Modifier::new().offset(Dp(x), Dp(y)).size(Dp(w), Dp(h));
    if matches!(e.page, Page::Keymap | Page::Lighting) {
        let bounds = e.bounds.clone();
        m = m.on_globally_positioned(move |r| bounds.lock().unwrap()[k] = r);
        if e.page == Page::Keymap && e.target == Target::Key {
            m = m.push_pointer_preview_input(Drag(ui, Source::Key(k)))
        }
        if e.page == Page::Lighting && e.painting {
            m = m.push_pointer_preview_input(Stroke(ui, k, gesture))
        }
    }
    let sz = (scale * 1.12).clamp(9., 16.);
    let small = (scale * 0.72).clamp(7.5, 11.);
    let pad = (scale * 0.5).round();
    let text = shorten(
        if w < 39. { compact(&text) } else { text }.as_str(),
        w - pad * 1.8,
        sz,
    );
    let sub = shorten(&sub, w - pad * 1.4, small);
    let dot = (scale * 0.6).round().max(3.);
    // Keep the hit box within the physical key. Material's clickable surface
    // reserves at least 48 dp, which would overlap adjacent keys at 600 dp.
    let m = if dim {
        m.clip_shape(rounded(radius)).background(gradient(&[
            (0., 0x22212d),
            (0.92, 0x1e1d28),
            (0.92, 0x181721),
        ]))
    } else {
        face(m, h, radius, edge, lit)
    };
    surface()
        .modifier(
            m.clickable(compost_foundation::modifier::ClickableArgs {
                label: Some(format!("{}: {label}", key.id)),
                on_click: (move || {
                    ui.with_mut(|s| {
                        if s.page == Page::Typing {
                            s.navigate(Page::Keymap);
                            s.layer = 1;
                        }
                        if !s.painting {
                            s.select(k);
                            s.hit = s.hit.wrapping_add(1);
                        }
                    })
                })
                .into(),
                ..Default::default()
            }),
        )
        .shape(rounded(radius))
        .style(SurfaceStyle::default())
        .content_alignment(Alignment::TopStart)
        .child(move || {
            let text = text.clone();
            let sub = sub.clone();
            boxed()
                .modifier(size(w, h))
                .alignment(Alignment::TopStart)
                .children(move || {
                    row()
                        .modifier(Modifier::new().offset(Dp(pad), Dp((0.1 * scale).round())))
                        .children({
                            let text = text.clone();
                            move || weighted(text.clone(), sz, ink, 500)
                        });
                    if !sub.is_empty() && h >= 28. {
                        row()
                            .modifier(
                                Modifier::new()
                                    .offset(Dp(pad), Dp((h - small * 1.5 - 0.58 * scale).round())),
                            )
                            .children({
                                let sub = sub.clone();
                                move || {
                                    weighted(
                                        sub.clone(),
                                        small,
                                        if dim { 0x656474 } else { 0xbcbacb },
                                        500,
                                    )
                                }
                            });
                    }
                    if changed {
                        spacer().modifier(
                            Modifier::new()
                                .offset(Dp(w - dot - 0.4 * scale), Dp(0.4 * scale))
                                .size(Dp(dot), Dp(dot))
                                .background_with_shape(color(WARN), rounded(dot / 2.)),
                        );
                    }
                });
        });
}

pub(super) fn info(s: impl Into<String>, sz: f64, ink: u32) {
    text(s.into())
        .size(Dp(sz))
        .line_height(Dp((sz * 1.45).round()))
        .color(color(ink));
}
fn selector(ui: Ui, menu: LayerMenu, label: &str, value: String) {
    let open = ui.with(|s| s.layer_menu == Some(menu));
    surface()
        .shape(rounded(12.))
        .style(fill(if open { ACCENT_BG } else { CHIP }))
        .accessibility_label(format!("{label} · {value}"))
        .on_click(move || ui.with_mut(|s| s.layer_menu = (!open).then_some(menu)))
        .child(move || {
            let value = value.clone();
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(12.), Dp(8.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .item_spacing(Dp(6.))
                .children(move || {
                    weighted(value.clone(), 14., INK, 500);
                    symbol(
                        if open {
                            round::ARROW_DROP_UP_SVG
                        } else {
                            round::ARROW_DROP_DOWN_SVG
                        },
                        MUTED,
                        18.,
                    );
                });
        });
}
fn tabs(ui: Ui, width: f64) {
    let e = ui.get();
    let l = e.layer;
    let group = move || {
        flow_row()
            .item_spacing(Dp(2.))
            .line_spacing(Dp(4.))
            .children(move || {
                let e = ui.get();
                for (i, item) in e.config.map.layers.iter().enumerate() {
                    let label = layer(item.name);
                    let count = KEYS
                        .iter()
                        .filter(|k| e.config.map.keys[i][k.index].code != 1)
                        .count();
                    let active = l == i;
                    let c = |end: bool| {
                        RoundedCorner::relative(0., Dp(if active || end { 20. } else { 8. }), 2.)
                    };
                    surface()
                        .shape(Shape::RoundedRectangle {
                            top_left: c(i == 0),
                            bottom_left: c(i == 0),
                            top_right: c(i == 4),
                            bottom_right: c(i == 4),
                        })
                        .modifier(Modifier::new().height(Dp(40.)))
                        .style(fill(if active { ACCENT } else { CHIP }))
                        .content_alignment(Alignment::Center)
                        .accessibility_label(label)
                        .on_click(move || {
                            ui.with_mut(|s| {
                                s.layer = i;
                                s.layer_menu = None
                            })
                        })
                        .child(move || {
                            row()
                                .modifier(
                                    Modifier::new().padding_symmetric(
                                        Dp(if i == 0 { 20. } else { 16. }),
                                        Dp(0.),
                                    ),
                                )
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .item_spacing(Dp(6.))
                                .children(move || {
                                    weighted(label, 14., if active { DARK } else { INK }, 600);
                                    if i > 0 {
                                        weighted(
                                            if count == 0 {
                                                "empty".into()
                                            } else {
                                                count.to_string()
                                            },
                                            12.,
                                            if active { 0x53498a } else { MUTED },
                                            500,
                                        )
                                    }
                                })
                        });
                }
            })
    };
    let hint = "Click a key to change it, or drag from the picker onto the board. Drag key to key to swap. Press a key on your keyboard to select it.";
    if width > 835. {
        row()
            .modifier(Modifier::new().fill_max_width())
            .item_spacing(Dp(14.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                group();
                column()
                    .modifier(Modifier::new().weight(1.))
                    .children(move || info(hint, 13., MUTED));
            });
    } else {
        group();
    }
    spacer().modifier(size(1., 8.));
    if l == 0 {
        flow_row()
            .item_spacing(Dp(4.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                weighted("Base", 14., INK, 600);
                info(
                    "is the bottom layer. Every other layer falls through to it in the end.",
                    14.,
                    MUTED,
                );
            });
    } else {
        wrap(move || {
            let e = ui.get();
            let map = &e.config.map;
            let holder = KEYS
                .iter()
                .filter(|k| map.keys[0][k.index].code == 0x5220 + l as u16)
                .map(|k| key_position(&e, k.index))
                .collect::<Vec<_>>()
                .join(", ");
            weighted(layer(map.layers[l].name), 14., INK, 600);
            if !holder.is_empty() {
                title(format!("·  while {holder} is held"), 14., MUTED)
            }
            title("Keys it doesn’t set fall through to", 14., MUTED);
            let p = map.layers[l].parent;
            selector(
                ui,
                LayerMenu::Parent,
                "Fall through to",
                layer(map.layers[p].name).into(),
            );
            title("and also hold", 14., MUTED);
            let mask = map.layers[l].fallback_mods;
            selector(
                ui,
                LayerMenu::Modifiers,
                "Also hold",
                if mask == 0 {
                    "nothing".into()
                } else {
                    mod_names(mask)
                },
            );
            let mut at = l;
            let mut chain = Vec::new();
            for _ in &map.layers {
                chain.push(layer(map.layers[at].name));
                if at == 0 {
                    break;
                }
                at = map.layers[at].parent;
            }
            title(format!("Chain   {}", chain.join(" → ")), 13., MUTED)
        });
    }
    if e.layer_menu == Some(LayerMenu::Parent) && l > 0 {
        wrap(move || {
            let e = ui.get();
            for (i, info) in e.config.map.layers.iter().enumerate() {
                let mut test = e.config.map.clone();
                if test.set_parent(l, i) {
                    chip(
                        layer(info.name),
                        e.config.map.layers[l].parent == i,
                        move || {
                            ui.with_mut(|s| {
                                s.edit(|c| {
                                    c.map.set_parent(l, i);
                                });
                                s.layer_menu = None;
                            })
                        },
                    );
                }
            }
        });
    } else if e.layer_menu == Some(LayerMenu::Modifiers) && l > 0 {
        let mask = e.config.map.layers[l].fallback_mods;
        wrap(move || {
            chip("Nothing", mask == 0, move || {
                ui.with_mut(|s| {
                    s.edit(|c| c.map.layers[l].fallback_mods = 0);
                    s.layer_menu = None;
                })
            });
            for (i, name) in MODS.into_iter().enumerate() {
                chip(name, mask & (1 << i) != 0, move || {
                    ui.with_mut(|s| s.edit(|c| c.map.layers[l].fallback_mods ^= 1 << i))
                });
            }
        });
    }

    spacer().modifier(size(1., 28.));
}
fn legend(ui: Ui) {
    let e = ui.get();
    match e.page {
        Page::Keymap => {
            flow_row()
                .item_spacing(Dp(18.))
                .line_spacing(Dp(6.))
                .children(move || {
                    for (shade, label) in [
                        (PERSONAL, "From your firmware"),
                        (BOARD, "From the board"),
                        (WARN, "Changed from your firmware’s default"),
                    ] {
                        row()
                            .item_spacing(Dp(6.))
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                spacer().modifier(size(12., 12.).background_with_shape(
                                    color(shade),
                                    rounded(if shade == WARN { 6. } else { 4. }),
                                ));
                                weighted(label, 13., MUTED, 400)
                            });
                    }
                    if ui.with(|s| s.layer > 0) {
                        info("Faded legends fall through to the parent layer", 13., MUTED)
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
            info(caption, 13., MUTED)
        }
        Page::Lighting => info(
            if e.config.light.indicators_over_off {
                "Preview at your brightness. Indicators show over the zone, even when it’s off."
            } else {
                "Preview at your brightness. Turning the zone off hides the indicators."
            },
            13.,
            MUTED,
        ),
        _ => {}
    }
}
pub fn stage(ui: Ui, width: f64) {
    let pad = ((width + 115.) * 0.02).clamp(12., 28.).round();
    let inner = width - 2. * pad;
    surface()
        .modifier(Modifier::new().width(Dp(width)))
        .style(fill(PANEL))
        .shape(rounded(32.))
        .child(move || {
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp(pad), Dp(16.)),
                )
                .children(move || {
                    stage_content(ui, inner);
                });
        });
}
fn stage_content(ui: Ui, inner: f64) {
    let e = ui.get();
    // Only the rendered rows subscribe to time. No frame task runs while paused.
    let frame = remember(|| 130u32);
    let light = e.config.light;
    let running = e.page == Page::Lighting
        && e.animate
        && light.zone != 3
        && (light.effect != 0 || matches!(light.under, 2 | 3));
    let reactive = matches!(light.effect, 8 | 9);
    let stop_after_hit = reactive && !matches!(light.under, 2 | 3);
    let trigger = if reactive { e.hit } else { 0 };
    let rate = u128::from(e.config.fps.min(25));
    compost_ui::launch(
        (running, trigger, light.effect, light.under, rate),
        async move {
            if !running {
                return;
            }
            let start = compost_ui::with_frame_time(|t| t).await;
            let mut last = 0;
            loop {
                let elapsed =
                    compost_ui::with_frame_time(|t| t.saturating_duration_since(start).as_millis())
                        .await;
                let tick = elapsed * rate / 1000;
                if tick != last {
                    frame.set(elapsed as u32);
                    last = tick;
                }
                if stop_after_hit && elapsed >= 1050 {
                    break;
                }
            }
        },
    );

    if e.page == Page::Keymap {
        tabs(ui, inner)
    } else {
        match e.page {
            Page::Game => info(
                format!(
                    "Game mode is {}.",
                    if e.game_active() { "on" } else { "off" }
                ),
                14.,
                MUTED,
            ),
            Page::Typing => info(
                "Where your texts are on the AltGr layer. Click a key to set it in Keymap. Texts work on any layer, like any other action.",
                13.,
                MUTED,
            ),
            Page::Behaviour | Page::Lighting => panels::toolbar(ui, e.page, inner),
            _ => {}
        }
        spacer().modifier(size(1., 16.));
    }
    let edge = KEYS.iter().map(|k| k.x + k.width).fold(0., f32::max);
    let board = (inner - 8.).clamp(600., 1180.);
    let view = inner.max(board + 8.);
    let origin = ((view - board) / 2.).round();
    let scale = board / 100.;
    let unit = board / (edge as f64 + 0.9);
    let h = unit.clamp(28., 64.);
    let height = 7.4 * h;
    let gesture = remember(|| None::<Arc<()>>);
    let scroll = remember(ScrollableController::new);
    boxed()
        .modifier(
            size(inner, height)
                .horizontal_scroll(scroll)
                .width(Dp(view)),
        )
        .alignment(Alignment::TopStart)
        .children(move || {
            let e = ui.get();
            let now = if e.page == Page::Lighting {
                frame.get()
            } else {
                130
            };
            if e.page == Page::Lighting {
                for led in LEDS.iter().filter(|l| l.key.is_none()) {
                    let x = origin + board * (0.01 + 0.98 * led.x as f64 / 224.);
                    let y = height * (0.02 + 0.96 * led.y as f64 / 64.);
                    let rgb = preview(&e, *led, now);
                    spacer().modifier(
                        Modifier::new()
                            .offset(Dp(x - scale * 0.6), Dp(y - scale * 0.6))
                            .size(Dp(scale * 1.2), Dp(scale * 1.2))
                            .background_with_shape(color(rgb), rounded(scale)),
                    );
                }
            }
            spacer().modifier(
                Modifier::new()
                    .offset(Dp(origin + board * 0.011), Dp(height * 0.016))
                    .size(Dp(board * 0.978), Dp(height * 0.968))
                    .clip_shape(rounded(1.4 * scale))
                    .background(gradient(&[
                        (0., 0x47455a),
                        (0.0025, 0x47455a),
                        (0.0025, 0x2c2b38),
                        (0.06, 0x17161f),
                        (1., 0x14131b),
                    ])),
            );
            let gap = (0.18 * scale).round().max(1.);
            for key in KEYS {
                let x = origin + (key.x as f64 + 0.45) * unit;
                let y = (key.y as f64 + 0.45) * h;
                let pos = Placement {
                    x: x.round() + gap,
                    y: y.round() + gap,
                    w: (x + key.width as f64 * unit).round() - x.round() - 2. * gap,
                    h: (y + h).round() - y.round() - 2. * gap,
                    scale,
                };
                compost_ui::key(key.index, || keycap(ui, &e, &key, pos, now, gesture));
            }
        });
    spacer().modifier(size(1., 14.));
    legend(ui);
    spacer().modifier(size(1., 4.));
}
