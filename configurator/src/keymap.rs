use super::*;
use compost_ui::{
    CursorEventContent as Event, PointerInput, PointerInputModifierNode, PressKeyEventType,
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
};

#[derive(Clone, Copy)]
enum Source {
    Key(usize),
    Picker(u16),
}
struct Drag(Ui, Source);
impl PointerInputModifierNode for Drag {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        for event in input.pointer_changes {
            let id = event.pointer_id;
            let Some(pos) = event.position() else {
                continue;
            };
            let ui = self.0;
            if matches!(event.content, Event::Pressed(PressKeyEventType::Left)) {
                ui.with_mut(|s| {
                    s.drag = Some((id, pos));
                    s.drop_target = None;
                });
                continue;
            }
            let Some((pointer, start)) = ui.with(|s| s.drag) else {
                continue;
            };
            if id != pointer {
                continue;
            }
            let moved = (pos.x - start.x).abs().max((pos.y - start.y).abs()) > 6.;
            let dest = ui.with(|s| {
                s.bounds
                    .lock()
                    .unwrap()
                    .iter()
                    .position(|rect| rect.contains(pos))
            });
            match event.content {
                Event::Moved(_) if moved => {
                    if ui.with(|s| s.drop_target != dest) {
                        ui.with_mut(|s| s.drop_target = dest)
                    }
                    event.consume();
                }
                Event::Released(PressKeyEventType::Left) | Event::Cancelled(_) => {
                    let drop = moved && matches!(event.content, Event::Released(_));
                    ui.with_mut(|s| {
                        s.drag = None;
                        s.drop_target = None;
                        if drop && let Some(k) = dest {
                            s.key = k;
                            let layer = s.layer;
                            match self.1 {
                                Source::Key(src) => s.edit(|c| c.map.keys[layer].swap(src, k)),
                                Source::Picker(code) => s.assign(code),
                            }
                        }
                    });
                    if drop {
                        event.consume()
                    }
                }
                _ => {}
            }
        }
    }
}

pub fn layer(name: &'static str) -> &'static str {
    match name {
        "base" => "Base",
        "altgr" => "AltGr",
        "fn" => "Fn",
        "layer2" => "Layer 2",
        "layer3" => "Layer 3",
        other => other,
    }
}
const MODS: [&str; 8] = [
    "Ctrl",
    "Shift",
    "Alt",
    "Win",
    "Right Ctrl",
    "Right Shift",
    "AltGr",
    "Right Win",
];
fn mod_names(mask: u8) -> String {
    MODS.into_iter()
        .enumerate()
        .filter_map(|(i, name)| (mask & (1 << i) != 0).then_some(name))
        .collect::<Vec<_>>()
        .join(" + ")
}
use isycat::lighting::{Hit, Led};

pub fn rgb([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}
fn preview(e: &Editor, led: Led, now: u32) -> u32 {
    let c = &*e.config;
    let mut light = c.light;
    light.show_paint |= c.paint_mode;
    let d = &e.info().defaults;
    let game = if !e.connected && c.game.follow {
        e.locks & 1 != 0
    } else {
        c.game.active
    };
    let indicator = match led.key {
        Some(k) if d.locks[0].key == Some(k) && e.locks & 2 != 0 => light.caps,
        Some(k) if d.locks[1].key == Some(k) && e.locks & 4 != 0 => light.scroll,
        Some(k) if d.game_key == Some(k) && game && c.game.led => light.game,
        _ => None,
    };
    let hit = LEDS.iter().find(|p| p.key == Some(e.key)).map(|p| Hit {
        at: 0,
        x: p.x,
        y: p.y,
    });
    rgb(light.pixel(led, now, hit, led.key.and_then(|k| c.paint[k]), indicator))
}

pub fn name(c: &Config, id: u16) -> String {
    match id {
        4..=29 => char::from(b'A' + id as u8 - 4).to_string(),
        30..=39 => ((id - 29) % 10).to_string(),
        58..=69 => format!("F{}", id - 57),
        104..=115 => format!("F{}", id - 91),
        89..=98 => format!("Num {}", (id - 88) % 10),
        0x100..=0x1fff => {
            let mut mods = String::new();
            for (i, m) in ["Ctrl", "Shift", "Alt", "Win"].into_iter().enumerate() {
                if id & (256 << i) != 0 {
                    if id & 0x1000 != 0 {
                        mods.push('R')
                    }
                    mods.push_str(m);
                    mods.push('+')
                }
            }
            return mods + &name(c, id & 255);
        }
        0x7e10..=0x7e1f => {
            let i = (id - 0x7e10) as usize;
            let t = &c.texts[i];
            if t == &isycat::Text::EMPTY {
                format!("Text {}", i + 1)
            } else {
                text_label(t, false)
            }
        }
        0x7e0a..=0x7e0d => format!("Tap/hold {}", id - 0x7e09),
        0x7700..=0x7707 => format!("Macro {}", id - 0x76ff),
        0x5200..=0x5204 => format!(
            "Switch to {}",
            layer(c.map.layers[(id - 0x5200) as usize].name)
        ),
        0x5221..=0x5224 => layer(c.map.layers[(id - 0x5220) as usize].name).into(),
        0x5261..=0x5264 => format!(
            "Toggle {}",
            layer(c.map.layers[(id - 0x5260) as usize].name)
        ),
        _ => match id {
            0 => "None",
            1 => "Inherit",
            40..=57 => [
                "Enter", "Esc", "Bksp", "Tab", "Space", "-", "=", "[", "]", "\\", "#", ";", "'",
                "\x60", ",", ".", "/", "Caps",
            ][id as usize - 40],
            70..=88 => [
                "PrtSc", "ScrLk", "Pause", "Ins", "Home", "PgUp", "Del", "End", "PgDn", "→", "←",
                "↓", "↑", "Num", "Num /", "Num *", "Num -", "Num +", "Num ↵",
            ][id as usize - 70],
            99 => "Num .",
            100 => "ISO \\",
            101 => "Menu",
            102 => "Power",
            103 => "Num =",
            0xe0..=0xe7 => [
                "Ctrl", "Shift", "Alt", "Win", "RCtrl", "RShift", "AltGr", "RWin",
            ][id as usize - 224],
            0xa8..=0xae => {
                ["Mute", "Vol +", "Vol −", "Next", "Prev", "Stop", "Play"][id as usize - 168]
            }
            0x7820..=0x782a => [
                "Zone", "FX +", "FX −", "Hue +", "Hue −", "Sat +", "Sat −", "Bri +", "Bri −",
                "Spd +", "Spd −",
            ][id as usize - 0x7820],
            0x7e00 => "USB port",
            0x7e01 => "Power limit",
            0x7e02 => "Debug",
            0x7e06 => "Boot hold",
            0x7c00 => "Boot",
            0x7013 => "NKRO",
            0x7e07 => "Dance",
            0x7e0e => "Game",
            _ => return format!("0x{id:04X}"),
        }
        .into(),
    }
}
fn compact(label: &str) -> String {
    match label {
        "Boot hold" => "B½",
        "Boot" => "BT",
        "Mute" => "M",
        "Play" => "▶",
        "Stop" => "■",
        "Debug" => "Dbg",
        "USB port" => "USB",
        "Power limit" => "Pwr",
        "Bri +" => "B+",
        "Bri −" => "B−",
        "FX +" => "F+",
        "FX −" => "F−",
        "Sat +" => "S+",
        "Sat −" => "S−",
        "Spd +" => "V+",
        "Spd −" => "V−",
        "Hue +" => "H+",
        "Hue −" => "H−",
        "Zone" => "Zn",
        "None" => "×",
        "NKRO" => "NK",
        "Game" => "Gm",
        "PrtSc" => "Prt",
        "ScrLk" => "Scr",
        "Dance" => "TD",
        "PgUp" => "Pg↑",
        "PgDn" => "Pg↓",
        "Home" => "Hm",
        "Shift" => "⇧",
        "RShift" => "R⇧",
        "Ctrl" => "Ctl",
        "RCtrl" => "RCt",
        "AltGr" => "AG",
        "RWin" => "RW",
        "Vol +" => "♪+",
        "Vol −" => "♪−",
        "Ctrl+Num 5" => "^N5",
        _ => return label.replace("Tap/hold ", "T/H "),
    }
    .into()
}
fn keycap(ui: Ui, e: &Editor, k: usize, w: f64, h: f64, now: u32) {
    let l = e.layer;
    let r = e.config.settings.resolve(&e.config.map, l, k).unwrap();
    let selected = e.drop_target.unwrap_or(e.key) == k;
    let inherited = r.source != l;
    let mut label = name(&e.config, r.binding.code);
    if r.mods != 0 {
        label.insert(0, '+');
    }
    let ink = if selected {
        DARK
    } else if inherited {
        MUTED
    } else {
        INK
    };
    let bg = if e.drop_target == Some(k) {
        TEAL
    } else if selected {
        ACCENT
    } else if inherited {
        HIGH
    } else if l > 0 {
        ACCENT_BG
    } else {
        CHIP
    };
    let bar = LEDS
        .iter()
        .find(|l| l.key == Some(k))
        .map(|led| preview(e, *led, now))
        .unwrap_or(0);
    let legend = if w < 39. {
        compact(&label)
    } else {
        label.replace("Tap/hold ", "T/H ")
    };
    let sz = ((w - 2.) / (0.63 * legend.chars().count().max(1) as f64))
        .clamp(8., 14.)
        .min(h * 0.52);
    let n = ((w - 1.) / (sz * 0.61)).max(1.) as usize;
    let text: String = legend.chars().take(n).collect();
    let mut m = size(w, h);
    if e.page == Page::Keymap && e.target == Target::Key {
        let bounds = e.bounds.clone();
        m = m
            .on_globally_positioned(move |r| bounds.lock().unwrap()[k] = r)
            .push_pointer_preview_input(Drag(ui, Source::Key(k)));
    }
    surface()
        .modifier(m)
        .shape(rounded((w * 0.23).min(9.)))
        .style(fill(bg))
        .content_alignment(Alignment::Center)
        .accessibility_label(format!(
            "{}: {label}",
            KEYS.iter().find(|p| p.index == k).unwrap().id
        ))
        .on_click(move || {
            ui.with_mut(|s| {
                s.select(k);
                s.hit = s.hit.wrapping_add(1);
            })
        })
        .child(move || {
            let text = text.clone();
            column()
                .item_spacing(Dp((h * 0.09).min(5.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    title(text.clone(), sz, ink);
                    surface()
                        .modifier(size(w * 0.54, 2.5))
                        .shape(rounded(1.25))
                        .style(fill(bar));
                });
        });
}
pub fn stage(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let e = ui.get();
        let l = e.layer;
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
                    let elapsed = compost_ui::with_frame_time(|t| {
                        t.saturating_duration_since(start).as_millis()
                    })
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
        wrap(move || {
            let e = ui.get();
            for (i, info) in e.config.map.layers.iter().enumerate() {
                chip(layer(info.name), l == i, move || {
                    ui.with_mut(|s| {
                        s.layer = i;
                        s.parent_menu = false
                    })
                });
            }
            if l > 0 {
                let p = e.config.map.layers[l].parent;
                chip(
                    format!("Parent   {}  ▾", layer(e.config.map.layers[p].name)),
                    e.parent_menu,
                    move || ui.with_mut(|s| s.parent_menu = !s.parent_menu),
                );
            }
            if e.painting {
                badge("Painting", ACCENT_BG, ACCENT)
            }
            if e.page == Page::Lighting {
                chip(
                    if e.animate {
                        "Pause preview"
                    } else {
                        "Play preview"
                    },
                    false,
                    move || ui.with_mut(|s| s.animate = !s.animate),
                );
            } else if l > 0 {
                badge("Inherited", HIGH, MUTED);
                badge("Assigned", ACCENT_BG, ACCENT);
            }
        });
        if e.parent_menu && l > 0 {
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
                                    s.parent_menu = false;
                                })
                            },
                        );
                    }
                }
            });
            let mask = e.config.map.layers[l].fallback_mods;
            wrap(move || {
                title("Add when inheriting", 13., MUTED);
                for (i, name) in MODS.into_iter().enumerate() {
                    chip(name, mask & (1 << i) != 0, move || {
                        ui.with_mut(|s| s.edit(|c| c.map.layers[l].fallback_mods ^= 1 << i))
                    });
                }
            });
        }
        if width < 790. || e.zoom != 0 {
            wrap(move || {
                title("View", 13., MUTED);
                for (i, name) in ["Full", "Left", "Right"].into_iter().enumerate() {
                    chip(name, e.zoom == i, move || {
                        ui.with_mut(|s| {
                            if s.zoom != i {
                                s.zoom = i;
                                s.bounds.lock().unwrap().fill(compost_ui::PxRect::ZERO);
                            }
                        })
                    })
                }
            });
        }
        let edge = KEYS.iter().map(|k| k.x + k.width).fold(0., f32::max);
        let (start, end) = match e.zoom {
            1 => (0., 10.5),
            2 => (edge - 10.5, edge),
            _ => (0., edge),
        };
        let unit = (width - 40.).max(40.) / (end - start) as f64;
        let h = unit.clamp(34., 53.);
        let gap = (unit * 0.09).clamp(1., 5.).round();
        let at = move |x: f32| ((x - start) as f64 * unit).round();
        column().item_spacing(Dp(gap)).children(move || {
            let mut y = 0.;
            for keys in KEYS.chunk_by(|a, b| a.y == b.y) {
                if keys[0].y > y {
                    spacer().modifier(size(1., (keys[0].y - y) as f64 * h));
                }
                y = keys[0].y + 1.;
                row().children(move || {
                    let e = ui.get();
                    let mut x = start;
                    let now = if e.page == Page::Lighting {
                        frame.get()
                    } else {
                        130
                    };
                    for key in keys {
                        if key.x < start || key.x + key.width > end {
                            continue;
                        }
                        let dx = at(key.x) - at(x);
                        if dx > 0.1 {
                            spacer().modifier(size(dx, 1.));
                        }
                        keycap(
                            ui,
                            &e,
                            key.index,
                            at(key.x + key.width) - at(key.x) - gap,
                            h - gap,
                            now,
                        );
                        spacer().modifier(size(gap, 1.));
                        x = key.x + key.width;
                    }
                });
            }
        });
        row().children(move || {
            let e = ui.get();
            let count = LEDS.iter().filter(|l| l.key.is_none()).count();
            for led in LEDS.iter().filter(|l| l.key.is_none()) {
                surface()
                    .modifier(size((width - 60.) / count as f64, 3.))
                    .shape(rounded(1.5))
                    .style(fill(preview(
                        &e,
                        *led,
                        if e.page == Page::Lighting {
                            frame.get()
                        } else {
                            130
                        },
                    )));
            }
        });
    });
}

const GROUPS: &[(&str, &[(u16, u16)])] = &[
    ("Basic", &[(4, 57), (224, 231), (101, 101)]),
    ("Navigation", &[(70, 83)]),
    ("Function", &[(58, 69), (104, 115)]),
    ("Media", &[(168, 174)]),
    ("Numpad", &[(84, 100), (103, 103)]),
    (
        "Layers",
        &[(0x5221, 0x5224), (0x5261, 0x5264), (0x5200, 0x5204), (1, 1)],
    ),
    ("Text", &[(0x7e10, 0x7e1f)]),
    ("Macros", &[(0x7700, 0x7707)]),
    ("Behaviours", &[(0x7e07, 0x7e07), (0x7e0a, 0x7e0e)]),
    ("Lighting", &[(0x7820, 0x782a)]),
    (
        "Device",
        &[
            (0x7e00, 0x7e02),
            (0x7013, 0x7013),
            (0x7e06, 0x7e06),
            (0x7c00, 0x7c00),
            (0, 1),
        ],
    ),
];
pub fn text_label(t: &isycat::Text, both: bool) -> String {
    let preview = |v: &str| {
        let mut label: String = v
            .chars()
            .take(16)
            .map(|c| match c {
                '\t' => '⇥',
                '\n' => '↵',
                '\r' => '␍',
                ' ' if v.trim().is_empty() => '␣',
                _ => c,
            })
            .collect();
        if v.chars().nth(16).is_some() {
            label.push('…');
        }
        label
    };
    let plain = preview(t.plain());
    if !t.shift().is_empty() && (both || plain.is_empty()) {
        format!("{plain}  ⇧ {}", preview(t.shift()))
            .trim_start()
            .to_owned()
    } else {
        plain
    }
}
fn matches_query(c: &Config, id: u16, cat: &str, label: &str, q: &str) -> bool {
    if q.is_empty() {
        return true;
    }
    let alias = match id {
        1 => "transparent fall through",
        40 => "return",
        41 => "escape",
        42 => "backspace",
        44 => "spacebar",
        57 => "caps lock",
        70 => "print screen",
        71 => "scroll lock",
        73 => "insert",
        75 => "page up",
        76 => "delete",
        78 => "page down",
        79 => "arrow right",
        80 => "arrow left",
        81 => "arrow down",
        82 => "arrow up",
        83 => "num lock",
        88 => "numpad enter",
        169 => "volume up",
        170 => "volume down",
        171 => "next track",
        172 => "previous track",
        174 => "play pause",
        224 => "left control",
        225 => "left shift",
        226 => "left alt",
        227 => "left windows command gui",
        228 => "right control",
        229 => "right shift",
        230 => "altgr",
        231 => "right windows command gui",
        0x7821..=0x7822 => "effect",
        0x7825..=0x7826 => "saturation",
        0x7827..=0x7828 => "brightness",
        0x7829..=0x782a => "speed",
        0x7e10..=0x7e1f => {
            let t = &c.texts[(id - 0x7e10) as usize];
            if t.plain().to_lowercase().contains(q) || t.shift().to_lowercase().contains(q) {
                return true;
            }
            "type text"
        }
        _ => "",
    };
    format!("{cat} {label} 0x{id:04x} {alias}")
        .to_lowercase()
        .contains(q)
}
#[test]
fn picker_finds_full_shift_text_and_aliases() {
    let mut c = Config::default();
    c.texts[5] = isycat::Text::new("", "This is a very long text ÅÄÖ").unwrap();
    assert!(matches_query(&c, 0x7e15, "Text", "", "åäö"));
    assert!(matches_query(&c, 80, "Navigation", "←", "left"));
    assert!(name(&c, 0x7e15).starts_with('⇧'));
}
fn picker(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let e = ui.get();
        title("Key picker", 19., INK);
        compost_ui::key(e.epoch, || {
            field(
                "Search names, text or hexadecimal codes",
                e.query.clone(),
                move |s| ui.with_mut(|e| e.query = s),
            )
        });
        wrap(move || {
            let e = ui.get();
            for (i, (cat, _)) in GROUPS.iter().enumerate() {
                chip(*cat, e.category == i && e.query.is_empty(), move || {
                    ui.with_mut(|s| {
                        s.category = i;
                        s.query.clear();
                        s.epoch += 1;
                    })
                });
            }
        });
        if e.target == Target::Key && GROUPS[e.category].0 == "Text" && e.query.trim().is_empty() {
            note(
                "Select a text to assign it. ⇧ shows what the key types with Shift.",
                MUTED,
            );
        } else if e.target != Target::Mask {
            wrap(move || {
                title("Combine with", 13., MUTED);
                for (i, m) in ["Ctrl", "Shift", "Alt", "Win", "Right side"]
                    .into_iter()
                    .enumerate()
                {
                    chip(m, e.mods & (1 << i) != 0, move || {
                        ui.with_mut(|s| s.mods ^= 1 << i)
                    });
                }
            });
        }
        wrap(move || {
            let e = ui.get();
            let mut count = 0;
            let q = e.query.trim().to_lowercase();
            for (i, (cat, ranges)) in GROUPS.iter().enumerate() {
                if q.is_empty() && i != e.category {
                    continue;
                }
                for &(start, end) in *ranges {
                    for id in start..=end {
                        let custom = e.info().custom_key(id);
                        let label = match id {
                            0x5221..=0x5224 => format!("Hold {}", name(&e.config, id)),
                            0xe6 => "Right Alt".into(),
                            0x7e10..=0x7e1f => {
                                let index = (id - 0x7e10) as usize;
                                let t = &e.config.texts[index];
                                if t == &isycat::Text::EMPTY {
                                    if q.is_empty()
                                        && e.config.texts[..index].contains(&isycat::Text::EMPTY)
                                    {
                                        continue;
                                    }
                                    if q.is_empty() {
                                        "+ New text".into()
                                    } else {
                                        format!("+ Text {}", index + 1)
                                    }
                                } else {
                                    text_label(t, true)
                                }
                            }
                            _ => custom.map_or_else(|| name(&e.config, id), |k| k.title.clone()),
                        };
                        if !matches_query(&e.config, id, cat, &label, &q)
                            && !custom.is_some_and(|k| {
                                k.help.to_lowercase().contains(&q)
                                    || name(&e.config, id).to_lowercase().contains(&q)
                            })
                        {
                            continue;
                        }
                        let code = if (1..=255).contains(&id) && e.mods & 15 != 0 {
                            id | (e.mods << 8)
                        } else {
                            id
                        };
                        let enabled = e.target.accepts(code);
                        let mut m = Modifier::new();
                        if e.target == Target::Key {
                            m = m.push_pointer_preview_input(Drag(ui, Source::Picker(code)));
                        }
                        action(
                            m,
                            label,
                            e.config.map.keys[e.layer][e.key].code == code
                                && e.target == Target::Key,
                            enabled,
                            move || ui.with_mut(|s| s.assign(code)),
                        );
                        count += 1;
                    }
                }
            }
            if count == 0 {
                note("No matching keys", MUTED)
            }
        });
    });
}

fn detail(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let e = ui.get();
        let (k, l) = (e.key, e.layer);
        let c = &*e.config;
        let key = name(c, isycat::board::DEFAULT.keys[0][k].code);
        if e.target != Target::Key {
            title(e.target_label(e.target), 18., INK);
            note("Choose a key or chord for this action.", MUTED);
            chip("Cancel", false, move || {
                ui.with_mut(|s| {
                    s.navigate(if s.target == Target::Macro {
                        Page::Macros
                    } else if s.target == Target::Game {
                        Page::Game
                    } else {
                        Page::Behaviour
                    })
                })
            });
            return;
        }
        let r = c.settings.resolve(&c.map, l, k).unwrap();
        let code = c.map.keys[l][k].code;
        let label = name(c, r.binding.code);
        let physical = format!("{}   ·   {}", key, layer(c.map.layers[l].name));
        let position = format!(
            "0x{code:04X}   ·   Matrix {}, {}",
            k / isycat::COLS,
            k % isycat::COLS
        );
        let custom = e.info().custom_key(r.binding.code);
        if let Some(entry) = custom {
            title(physical, 15., MUTED);
            group_title(&entry.title, entry.board.then_some(e.info().id.as_str()));
            note(position, MUTED);
            if !entry.help.is_empty() {
                note(&entry.help, MUTED);
            }
        } else if width > 300. {
            wrap(move || {
                title(physical.clone(), 14., MUTED);
                title(format!(" →  {label}"), 17., INK);
                title(position.clone(), 12., MUTED)
            });
        } else {
            title(physical, 15., MUTED);
            title(
                label,
                if name(c, r.binding.code).chars().count() > 10 {
                    17.
                } else {
                    27.
                },
                INK,
            );
            note(position, MUTED);
        }
        if r.source != l {
            note(
                format!(
                    "From {}{}",
                    layer(c.map.layers[r.source].name),
                    if r.mods != 0 {
                        format!(" with {}", mod_names(r.mods))
                    } else {
                        String::new()
                    }
                ),
                TEAL,
            );
        }
        match r.binding.code {
            0x7700..=0x7707 => chip("Edit macro", false, move || {
                ui.with_mut(|s| s.open_macro(usize::from(r.binding.code - 0x7700)))
            }),
            0x5221..=0x5224 => note("Active while held", TEAL),
            0x7e00 | 0x7e01 if custom.is_none_or(|k| k.help.is_empty()) => {
                note("Hold Ctrl and Shift to use this action.", TEAL)
            }
            0x7e07 => {
                let [first, second] = c.settings.dance;
                note(
                    format!(
                        "One tap   {}\nTwo taps   {}",
                        name(c, first),
                        name(c, second)
                    ),
                    TEAL,
                );
                chip("Edit tap dance", false, move || {
                    ui.with_mut(|s| s.navigate(Page::Behaviour))
                });
            }
            0x7c00 => note("Enters the bootloader immediately.", WARN),
            0x7e06 => note("Hold for 500 ms to enter the bootloader.", WARN),
            0x7e0a..=0x7e0d => {
                let (tap, hold) = c.settings.tap_hold[(r.binding.code - 0x7e0a) as usize];
                note(
                    format!("Tap {}  ·  Hold {}", name(c, tap), name(c, hold)),
                    TEAL,
                )
            }
            _ => {}
        }
        wrap(move || {
            chip("Type text", false, move || {
                ui.with_mut(|s| {
                    s.navigate(Page::Typing);
                    if (0x7e10..=0x7e1f).contains(&code) {
                        s.load_text(usize::from(code - 0x7e10))
                    } else if let Some(i) = s
                        .config
                        .texts
                        .iter()
                        .position(|t| t == &isycat::Text::EMPTY)
                    {
                        s.load_text(i)
                    }
                })
            });
            if l > 0 {
                chip("Inherit", code == 1, move || ui.with_mut(|s| s.assign(1)))
            }
            chip("None", code == 0, move || ui.with_mut(|s| s.assign(0)));
            chip("Reset key", false, move || {
                ui.with_mut(|s| s.assign(DEFAULT.keys[l][k].code))
            });
        });
    });
}
pub fn panel(ui: Ui, width: f64) {
    if width < 810. {
        detail(ui, width);
        picker(ui, width);
    } else {
        row().item_spacing(Dp(14.)).children(move || {
            detail(ui, 246.);
            picker(ui, width - 260.);
        });
    }
}
