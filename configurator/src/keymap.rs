use super::*;
use compost_components::modifier::ModifierExt as _;
mod stage;
pub use stage::stage;

use compost_ui::{
    CursorEventContent as Event, PointerInput, PointerInputModifierNode, PressKeyEventType,
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
};

#[derive(Debug, Clone, Copy)]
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
                ui.with(|s| s.set_drag(Some((id, pos))));
                if ui.with(|s| s.drop_target.is_some()) {
                    ui.with_mut(|s| s.drop_target = None);
                }
                continue;
            }
            let Some((pointer, start)) = ui.with(|s| s.drag()) else {
                continue;
            };
            if id != pointer {
                continue;
            }
            if let Source::Key(k) = self.1
                && !ui.with(|s| s.bounds.lock().unwrap()[k].contains(start))
            {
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
                    ui.with(|s| s.set_drag(None));
                    if !drop && ui.with(|s| s.drop_target.is_none()) {
                        continue;
                    }
                    ui.with_mut(|s| {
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
use isycat::lighting::{Hit, Led, Light};

pub fn rgb([r, g, b]: [u8; 3]) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}
#[derive(Clone, Copy)]
struct Preview {
    light: Light,
    led: Led,
    hit: Option<Hit>,
    paint: Option<[u8; 3]>,
    indicator: Option<[u8; 3]>,
}

impl Preview {
    fn sample(self, now: u32) -> u32 {
        rgb(self
            .light
            .pixel(self.led, now, self.hit, self.paint, self.indicator))
    }

    // Fixed overlays and disabled zones need no animation subscription.
    fn animated(self) -> bool {
        let l = self.light;
        if self.indicator.is_some() || self.paint.is_some() && l.show_paint || l.zone == 3 {
            return false;
        }
        if self.led.key.is_none() {
            if l.zone == 1 {
                return false;
            }
            if l.under != 0 {
                return matches!(l.under, 2 | 3);
            }
        } else if l.zone == 2 {
            return false;
        }
        match l.effect {
            0 => false,
            8 => self
                .hit
                .is_some_and(|p| p.x == self.led.x && p.y == self.led.y),
            _ => true,
        }
    }
}

fn preview(e: &Editor, led: Led) -> Preview {
    let c = &*e.config;
    let mut light = c.light;
    light.show_paint |= c.paint_mode;
    let d = &e.info().defaults;
    let game = e.game_active();
    let indicator = match led.key {
        Some(k) if d.locks[0].key == Some(k) && e.locks & 2 != 0 => light.caps,
        Some(k) if d.locks[1].key == Some(k) && e.locks & 4 != 0 => light.scroll,
        Some(k) if d.game_key == Some(k) && game && c.game.led => light.game,
        _ => None,
    };
    let hit = if matches!(light.effect, 8 | 9) {
        LEDS.iter().find(|p| p.key == Some(e.key)).map(|p| Hit {
            at: 0,
            x: p.x,
            y: p.y,
        })
    } else {
        None
    };
    Preview {
        light,
        led,
        hit,
        paint: led.key.and_then(|k| c.paint[k]),
        indicator,
    }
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
        "Vol +" if cfg!(target_family = "wasm") => "Vo+",
        "Vol −" if cfg!(target_family = "wasm") => "Vo−",
        "Vol +" => "♪+",
        "Vol −" => "♪−",
        "Ctrl+Num 5" => "^N5",
        _ => return label.replace("Tap/hold ", "T/H "),
    }
    .into()
}
const GROUPS: &[(&str, &[(u16, u16)])] = &[
    ("Letters & numbers", &[(4, 39)]),
    (
        "Punctuation",
        &[(53, 53), (45, 52), (54, 56), (44, 44), (40, 43)],
    ),
    ("Modifiers", &[(224, 231), (101, 101), (57, 57)]),
    ("Navigation", &[(73, 78), (79, 82), (70, 72), (83, 83)]),
    ("F keys", &[(58, 69), (104, 115)]),
    ("Keypad", &[(84, 100), (103, 103)]),
    ("Media", &[(168, 174)]),
    ("Lighting", &[(0x7820, 0x782a)]),
    (
        "Layers",
        &[(0x5221, 0x5224), (0x5261, 0x5264), (0x5200, 0x5204)],
    ),
    ("Type text", &[(0x7e10, 0x7e1f)]),
    (
        "Your firmware",
        &[(0x7e0a, 0x7e0d), (0x7e07, 0x7e07), (0x7e0e, 0x7e0e)],
    ),
    ("From the board", &[(0x7e00, 0x7e01)]),
    (
        "Special",
        &[
            (0, 1),
            (0x7c00, 0x7c00),
            (0x7e06, 0x7e06),
            (0x7013, 0x7013),
            (0x7e02, 0x7e02),
        ],
    ),
    ("Macros", &[(0x7700, 0x7707)]),
];
pub fn text_label(t: &isycat::Text, both: bool) -> String {
    let preview = |v: &str| {
        let mut label: String = v
            .chars()
            .take(16)
            .map(|c| match c {
                '\t' => '⇥',
                '\n' => '↵',
                '\r' if cfg!(target_family = "wasm") => '↩',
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
use stage::{info, legends, origin, shorten};
fn physical(e: &Editor) -> String {
    key_position(e, e.key)
}
fn key_position(e: &Editor, k: usize) -> String {
    let board = &isycat::board::DEFAULT;
    let code = board.keys[0][k].code;
    if let Some(target) = code
        .checked_sub(0x5220)
        .and_then(|i| board.layers.get(i as usize))
    {
        return layer(target.name).into();
    }
    name(&e.config, code)
}
fn section(width: f64, content: impl Fn() + Send + Sync + 'static) {
    let content = std::sync::Arc::new(content);
    surface()
        .modifier(Modifier::new().width(Dp(width)))
        .style(fill(WELL))
        .shape(rounded(28.))
        .child(move || {
            let content = content.clone();
            column()
                .modifier(Modifier::new().fill_max_width().padding_all(Dp(20.)))
                .item_spacing(Dp(12.))
                .children(move || content());
        });
}
fn choice(label: &'static str, selected: bool, click: impl Fn() + Send + Sync + 'static) {
    surface()
        .shape(rounded(if selected { 18. } else { 8. }))
        .modifier(Modifier::new().height(Dp(36.)))
        .style(if selected {
            fill(0x37364b)
        } else {
            SurfaceStyle::Outlined {
                color: color(0x363545),
                width: Dp(1.),
            }
        })
        .content_alignment(Alignment::Center)
        .accessibility_label(label)
        .on_click(click)
        .child(move || {
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(14.), Dp(0.)))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .item_spacing(Dp(4.))
                .children(move || {
                    if selected {
                        symbol(round::CHECK_SVG, 0xe4ddff, 16.)
                    }
                    weighted(label, 14., if selected { 0xe4ddff } else { INK }, 500)
                });
        });
}
fn tile(ui: Ui, e: &Editor, id: u16, label: String, width: f64) {
    let code = if (1..=255).contains(&id) && e.mods & 15 != 0 {
        id | (e.mods << 8)
    } else {
        id
    };
    let enabled = e.target.accepts(code);
    let bg = match origin(e, id) {
        Some(0x5fb3cc) => 0x1e4652,
        Some(_) => ACCENT_BG,
        _ => HIGH,
    };
    let m = size(width, 58.);
    let m = if enabled && e.target == Target::Key {
        m.push_pointer_preview_input(Drag(ui, Source::Picker(code)))
    } else {
        m
    };
    let text = match id {
        0 => "∅".into(),
        1 => "▽".into(),
        0x7e10..=0x7e1f if label.starts_with('+') => label.clone(),
        _ => legends(e, id).0,
    };
    let caption = match id {
        0 => "Nothing".into(),
        1 => "Transparent".into(),
        0x7e10..=0x7e1f if label.starts_with('+') => "Paste anything".into(),
        _ if code != id => name(&e.config, code),
        _ => label.clone(),
    };
    let text = shorten(&text, width - 18., 15.);
    let caption = shorten(&caption, width - 18., 11.5);
    let m = m.background_with_shape(color(bg), rounded(16.)).clickable(
        compost_foundation::modifier::ClickableArgs {
            enabled,
            label: Some(format!("Assign {label}")),
            on_click: (move || ui.with_mut(|s| s.assign(code))).into(),
            ..Default::default()
        },
    );
    column()
        .modifier(m.padding_symmetric(Dp(10.), Dp(8.)))
        .item_spacing(Dp(8.))
        .children(move || {
            weighted(&text, 15., if enabled { INK } else { MUTED }, 700);
            weighted(&caption, 11.5, MUTED, 400)
        });
}
fn picker(ui: Ui, width: f64) {
    section(width, move || {
        let e = ui.get();
        row()
            .modifier(Modifier::new().fill_max_width())
            .item_spacing(Dp(8.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                let e = ui.get();
                let target = if e.target == Target::Key {
                    physical(&e)
                } else {
                    e.target_label(e.target)
                };
                weighted(format!("Assign to {target}"), 18., INK, 600);
                if width > 470. && e.target == Target::Key {
                    spacer().modifier(Modifier::new().weight(1.));
                    weighted("click or drag onto any key", 13., MUTED, 400)
                }
            });
        compost_ui::key(e.epoch, || {
            compost_components::md3::text_field::text_field()
                .modifier(Modifier::new().fill_max_width().height(Dp(52.)))
                .min_width(Dp(0.))
                .min_height(Dp(52.))
                .padding(Dp(10.))
                .horizontal_padding(Dp(20.))
                .font_size(Dp(16.))
                .initial_text(e.query.clone())
                .accessibility_label("Search keys, actions, characters…")
                .placeholder("Search keys, actions, characters…")
                .show_scrollbar(false)
                .show_indicator(false)
                .background_color(color(CHIP))
                .text_color(color(INK))
                .shape(rounded(26.))
                .on_change(move |s: String| {
                    ui.with_mut(|e| e.query = s.clone());
                    s
                });
        });
        flow_row()
            .item_spacing(Dp(8.))
            .line_spacing(Dp(8.))
            .children(move || {
                let e = ui.get();
                for (i, (cat, _)) in GROUPS.iter().enumerate() {
                    choice(cat, e.category == i && e.query.is_empty(), move || {
                        ui.with_mut(|s| {
                            s.category = i;
                            s.query.clear();
                            s.epoch += 1;
                        })
                    });
                }
            });
        if e.target == Target::Key
            && GROUPS[e.category].0 == "Type text"
            && e.query.trim().is_empty()
        {
            info(
                "Select a text to assign it. ⇧ shows what the key types with Shift.",
                13.,
                MUTED,
            );
        }
        let cols = ((width - 32.) / 104.).floor().max(1.);
        let tile_width = ((width - 32.) / cols).floor() - 8.;
        let scroll = remember(ScrollableController::new);
        flow_row()
            .modifier(
                Modifier::new()
                    .fill_max_width()
                    .height(Dp(340.))
                    .vertical_scroll(scroll),
            )
            .item_spacing(Dp(8.))
            .line_spacing(Dp(8.))
            .children(move || {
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
                                            && e.config.texts[..index]
                                                .contains(&isycat::Text::EMPTY)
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
                                _ => {
                                    custom.map_or_else(|| name(&e.config, id), |k| k.title.clone())
                                }
                            };
                            if !matches_query(&e.config, id, cat, &label, &q)
                                && !custom.is_some_and(|k| {
                                    k.help.to_lowercase().contains(&q)
                                        || name(&e.config, id).to_lowercase().contains(&q)
                                })
                            {
                                continue;
                            }

                            tile(ui, &e, id, label, tile_width);
                            count += 1;
                        }
                    }
                }
                if count == 0 {
                    note("Nothing matches.", MUTED)
                }
            });
        if e.target != Target::Mask {
            wrap(move || {
                title("Add modifiers", 13., MUTED);
                for (i, m) in ["Ctrl", "Shift", "Alt", "Win", "Right side"]
                    .into_iter()
                    .enumerate()
                {
                    choice(m, e.mods & (1 << i) != 0, move || {
                        ui.with_mut(|s| s.mods ^= 1 << i)
                    })
                }
            });
        }
    });
}
fn full_name(e: &Editor, code: u16) -> (String, String) {
    let c = &*e.config;
    let [first, second] = c.settings.dance;
    let tap = |code| match code {
        174 => "Play / pause".into(),
        171 => "Next track".into(),
        172 => "Previous track".into(),
        _ => name(c, code),
    };
    match code {
        0x7e07 => (
            format!("Tap dance “{}”", legends(e, code).0),
            format!("1 tap = {}, 2 taps = {}", tap(first), tap(second)),
        ),
        0x7e0a..=0x7e0d => {
            let (tap, hold) = c.settings.tap_hold[(code - 0x7e0a) as usize];
            (
                name(c, code),
                format!("Tap {}  ·  Hold {}", name(c, tap), name(c, hold)),
            )
        }
        0x5221..=0x5224 => (format!("Hold for {} layer", name(c, code)), String::new()),
        0 => ("Nothing".into(), String::new()),
        1 => ("Transparent".into(), String::new()),
        _ => e.info().custom_key(code).map_or_else(
            || (name(c, code), String::new()),
            |k| (k.title.clone(), k.help.clone()),
        ),
    }
}
fn description(e: &Editor, code: u16) -> String {
    let (name, help) = full_name(e, code);
    if help.is_empty() {
        name
    } else {
        format!("{name}: {help}")
    }
}
fn detail(ui: Ui, width: f64) {
    section(width, move || {
        let e = ui.get();
        let (k, l) = (e.key, e.layer);
        let c = &*e.config;
        let key = physical(&e);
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

        let custom = e.info().custom_key(r.binding.code);
        let defaults = DEFAULT.keys[l][k].code;
        // The stock map has no AltGr layer. Translate the layer and hold targets by name.
        let board = &isycat::board::DEFAULT;
        let stock = board
            .layers
            .iter()
            .position(|b| b.name == c.map.layers[l].name)
            .map_or(1, |i| board.keys[i][k].code);
        let stock = if (0x5221..=0x5224).contains(&stock) {
            board
                .layers
                .get((stock - 0x5220) as usize)
                .and_then(|b| c.map.layers.iter().position(|l| l.name == b.name))
                .map_or(stock, |i| 0x5220 + i as u16)
        } else {
            stock
        };
        let (main, sub) = legends(&e, r.binding.code);
        let big = shorten(&main, 60., 20.);
        let subtitle = shorten(&sub, 60., 11.);
        let (label, help) = full_name(&e, code);
        let physical = format!("{} layer · key “{}”", layer(c.map.layers[l].name), key);
        row()
            .modifier(Modifier::new().fill_max_width())
            .item_spacing(Dp(16.))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                let big = big.clone();
                let subtitle = subtitle.clone();
                column()
                    .modifier(
                        stage::face(size(84., 84.), 84., 22., 0x1b1a24, None)
                            .padding_symmetric(Dp(12.), Dp(10.)),
                    )
                    .children(move || {
                        weighted(big.clone(), 20., INK, 600);
                        spacer().modifier(Modifier::new().weight(1.));
                        weighted(subtitle.clone(), 11., MUTED, 500);
                    });
                let label = label.clone();
                let help = help.clone();
                let physical = physical.clone();
                column()
                    .modifier(Modifier::new().weight(1.))
                    .item_spacing(Dp(4.))
                    .children(move || {
                        let e = ui.get();
                        weighted(physical.clone(), 13., MUTED, 400);
                        if label.chars().count() as f64 * 12. < width - 140. {
                            weighted(label.clone(), 24., INK, 600)
                        } else {
                            info(&label, 21., INK)
                        }
                        if !help.is_empty() {
                            info(&help, 13., MUTED)
                        }
                        if let Some(source) = origin(&e, code) {
                            let board = source == 0x5fb3cc;
                            let ink = if board { 0xc7ecf9 } else { 0xe3ddff };
                            surface()
                                .style(fill(if board { 0x1e4652 } else { ACCENT_BG }))
                                .shape(rounded(8.))
                                .child(move || {
                                    row()
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(10.), Dp(4.)),
                                        )
                                        .item_spacing(Dp(4.))
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .children(move || {
                                            symbol(
                                                if board {
                                                    round::MEMORY_SVG
                                                } else {
                                                    round::PERSON_SVG
                                                },
                                                ink,
                                                15.,
                                            );
                                            weighted(
                                                if board {
                                                    format!(
                                                        "Board · {}",
                                                        ui.with(|s| s.info().id.clone())
                                                    )
                                                } else {
                                                    "Yours · isycat".to_string()
                                                },
                                                12.,
                                                ink,
                                                600,
                                            )
                                        });
                                });
                        }
                    });
            });
        column()
            .item_spacing(Dp(6.))
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                for (label, id) in [("Your default", defaults), ("Board stock", stock)] {
                    row()
                        .item_spacing(Dp(14.))
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            column()
                                .modifier(Modifier::new().width(Dp(78.)))
                                .children(move || weighted(label, 14., MUTED, 400));
                            column()
                                .modifier(Modifier::new().weight(1.))
                                .children(move || info(ui.with(|s| description(s, id)), 14., INK));
                        });
                }
            });
        wrap(move || {
            if code != defaults {
                choice("Reset", false, move || ui.with_mut(|s| s.assign(defaults)))
            }
            if l > 0 {
                choice("Make transparent", code == 1, move || {
                    ui.with_mut(|s| s.assign(1))
                })
            }
            choice("Disable key", code == 0, move || {
                ui.with_mut(|s| s.assign(0))
            });
        });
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

            0x7e07 => choice("Edit tap dance", false, move || {
                ui.with_mut(|s| {
                    s.behaviour = 1;
                    s.navigate(Page::Behaviour)
                })
            }),
            0x7e0a..=0x7e0d => choice("Edit tap/hold", false, move || {
                ui.with_mut(|s| {
                    s.behaviour = 2;
                    s.navigate(Page::Behaviour)
                })
            }),
            0x7c00 => info("Enters the bootloader immediately.", 13., WARN),
            0x7e06 => info(
                "Hold for 500 ms and release to enter the bootloader.",
                13.,
                WARN,
            ),
            0x7e0e => choice("Game mode settings", false, move || {
                ui.with_mut(|s| s.navigate(Page::Game))
            }),
            _ => {}
        }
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

        info(
            format!(
                "0x{code:04X}   ·   Matrix {}, {}",
                k / isycat::COLS,
                k % isycat::COLS
            ),
            13.,
            MUTED,
        );
    });
}
pub fn panel(ui: Ui, width: f64) {
    if width < 986. {
        detail(ui, width);
        picker(ui, width);
    } else {
        let left = ((width - 16.) * 5. / 12.).round();
        row().item_spacing(Dp(16.)).children(move || {
            detail(ui, left);
            picker(ui, width - 16. - left);
        });
    }
}
#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use compost_ui::{MOUSE_POINTER_ID, PxPosition, headless::HeadlessConfig};
    #[test]
    fn fn_uses_the_stock_layer_name_without_altgr_offset() {
        let e = Editor::default();
        let key = KEYS.iter().find(|k| k.id == "fn").unwrap();
        assert_eq!(key_position(&e, key.index), "Fn");
    }
    #[test]
    fn offline_num_lock_uses_the_game_indicator() {
        let mut e = Editor::default();
        e.edit(|c| {
            c.game.follow = true;
            c.game.active = false;
            c.game.led = true;
            c.light.game = Some([85, 255, 255]);
        });
        e.locks = 1;
        let led = LEDS
            .iter()
            .find(|l| l.key == e.info().defaults.game_key)
            .unwrap();
        let pixel = preview(&e, *led);
        assert_eq!(pixel.sample(0), 0x00ff00);
        assert!(!pixel.animated());
    }

    #[test]
    fn static_leds_do_not_depend_on_the_animation_clock() {
        let e = Editor::default();
        let mut key = preview(&e, *LEDS.iter().find(|p| p.key == Some(e.key)).unwrap());
        key.indicator = None;
        key.paint = None;
        key.light = Light::default();
        assert!(key.animated());
        assert_ne!(key.sample(0), key.sample(500));
        key.paint = Some([0, 255, 255]);
        assert!(!key.animated());
        assert_eq!(key.sample(0), key.sample(500));
        key.light.show_paint = false;
        assert!(key.animated());
        key.light.zone = 2;
        assert!(!key.animated());
        let mut edge = preview(&e, *LEDS.iter().find(|p| p.key.is_none()).unwrap());
        edge.light = key.light;
        assert!(edge.animated());
        edge.light.under = 1;
        assert!(!edge.animated());
        edge.light.under = 3;
        assert!(edge.animated());
        edge.light.zone = 1;
        assert!(!edge.animated());
    }
    #[compost]
    fn paint_editor() {
        let ui = remember(|| {
            let mut e = Editor::default();
            e.navigate(Page::Lighting);
            e.animate = false;
            e.painting = true;
            e.slot = Some(0);
            e
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || {
                column().children(move || {
                    stage(ui, 498.);
                    let count = ui.with(|s| {
                        KEYS.iter()
                            .filter(|k| {
                                matches!(k.id, "a" | "s") && s.config.paint_slots[k.index] == 1
                            })
                            .count()
                    });
                    title(format!("Painted {count}"), 13., INK);
                    chip("Undo stroke", false, move || {
                        ui.with_mut(|s| s.history(true))
                    });
                });
            });
    }
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn narrow_board_supports_painting_and_undo() {
        let mut renderer = EntryPoint::new(paint_editor)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 530,
                height: 756,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(3);
        let center = |name: &str| {
            let r = renderer
                .inspect_components()
                .matching_label(name)
                .filter_map(|n| n.bounds())
                .next()
                .unwrap();
            PxPosition::from_f32_xy(r.x + r.width / 2., r.y + r.height / 2.)
        };
        let a = center("a: A");
        let s = center("s: S");
        let undo = center("Undo stroke");
        let pointer = MOUSE_POINTER_ID;
        for (from, to, button, expected) in [
            (a, s, PressKeyEventType::Left, "Painted 2"),
            (undo, undo, PressKeyEventType::Left, "Painted 0"),
            (a, a, PressKeyEventType::Left, "Painted 1"),
            (a, a, PressKeyEventType::Right, "Painted 0"),
        ] {
            renderer.pointer_move(pointer, from);
            renderer.pointer_press(pointer, from, button);
            renderer.step_frame();
            renderer.pointer_move(pointer, to);
            renderer.step_frame();
            renderer.pointer_release(pointer, to, button);
            renderer.render_frames(3);
            renderer.inspect_components().labeled(expected);
        }
    }
}
