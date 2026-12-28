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
    let alone = e.page == Page::Lighting && e.lights == crate::editor::Lights::Indicators;
    if alone && (light.zone != 3 || light.indicators_over_off) {
        // Their own tab shows them without the effect around them.
        light.zone = 3;
        light.indicators_over_off = true;
    }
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
        paint: match led.key {
            _ if alone => None,
            Some(k) => c.paint[k],
            None => c.edge_paint[isycat::board::edge_index(led.perimeter)].colour(&c.palette),
        },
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
        230 => "altgr right alt",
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
use stage::origin;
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
/// What the picker's target sends now.
fn current(e: &Editor) -> u16 {
    let c = &*e.config;
    match e.target {
        Target::Key => c.map.keys[e.layer][e.key].code,
        Target::Tap(i) => c.settings.tap_hold[i].0,
        Target::Hold(i) => c.settings.tap_hold[i].1,
        Target::Dance(i) => c.settings.dance[i],
        Target::Game => c.game.target,
        Target::Mask => c.settings.mask.into(),
        Target::Macro => e.sequence.key,
    }
}
fn assignable(ui: Ui, e: &Editor, id: u16, label: String) {
    let code = if (2..=255).contains(&id) && e.mods & 15 != 0 {
        id | (e.mods << 8)
    } else {
        id
    };
    let enabled = e.target.accepts(code);
    let bg = match origin(e, id) {
        Some(board::FROM_BOARD) => Ditto::colors().tertiary_container,
        Some(_) => Ditto::colors().track,
        _ => Ditto::colors().surface_highest,
    };
    let m = Modifier::new();
    let m = if enabled && e.target == Target::Key {
        m.push_pointer_preview_input(Drag(ui, Source::Picker(code)))
    } else {
        m
    };
    let (title, extra) = match id {
        0 => ("Nothing".to_owned(), String::new()),
        1 | 0x5221..=0x5224 => (label.clone(), String::new()),
        0x7e0a..=0x7e0d => (name(&e.config, id), stage::legends(e, id).0),
        0x7e10..=0x7e1f => {
            let text = &e.config.texts[(id - 0x7e10) as usize];
            if text == &isycat::Text::EMPTY {
                (label.clone(), String::new())
            } else {
                let plain = text_label(text, false);
                let shift = label
                    .strip_prefix(&plain)
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                (plain, shift)
            }
        }
        _ => (name(&e.config, id), String::new()),
    };
    let chord = (id != code).then(|| name(&e.config, code));
    let accessible = if let Some(chord) = &chord {
        format!("Assign {chord}")
    } else if extra.is_empty() {
        format!("Assign {title}")
    } else {
        format!("Assign {title}, {extra}")
    };
    let active = current(e) == code;
    let draw = move || {
        picker_chip(
            m.clone(),
            bg,
            [title.clone(), extra.clone()],
            accessible.clone(),
            active,
            enabled,
            move || ui.with_mut(|s| s.assign(code)),
        )
    };
    if let Some(chord) = chord {
        ditto::tooltip(chord, draw);
    } else {
        draw();
    }
}

// Group indices are also the bits in Editor::key_groups.
const FILTERS: [(&str, &[usize]); 4] = [
    ("Keys", &[0, 1, 2, 3, 4, 5]),
    ("Controls", &[6, 7, 8, 12]),
    ("Text", &[9, 13]),
    ("Firmware", &[10, 11]),
];

fn includes(mask: u16, group: usize) -> bool {
    mask == 0 || mask & (1 << group) != 0
}

fn filter_label(name: &str, groups: &[usize], mask: u16) -> (String, usize) {
    let mut chosen = groups.iter().copied().filter(|i| mask & (1 << i) != 0);
    match (chosen.next(), chosen.count()) {
        (None, _) => (name.to_owned(), 0),
        (Some(group), 0) => (GROUPS[group].0.to_owned(), 1),
        (_, others) => (name.to_owned(), others + 1),
    }
}

#[test]
fn filters_cover_every_group_once_and_combine_across_menus() {
    let mut indices: Vec<_> = FILTERS
        .iter()
        .flat_map(|(_, groups)| groups.iter().copied())
        .collect();
    indices.sort();
    assert_eq!(indices, (0..GROUPS.len()).collect::<Vec<_>>());
    assert!(indices.iter().all(|i| includes(0, *i)));
    let mask = 1 << 2 | 1 << 3 | 1 << 13;
    let labels = FILTERS.map(|(name, groups)| filter_label(name, groups, mask));
    assert_eq!(
        labels,
        [
            ("Keys".into(), 2),
            ("Controls".into(), 0),
            ("Macros".into(), 1),
            ("Firmware".into(), 0)
        ]
    );
    assert_eq!(
        indices
            .into_iter()
            .filter(|i| includes(mask, *i))
            .collect::<Vec<_>>(),
        [2, 3, 13]
    );
}

fn picker_filters(ui: Ui, room: f64) {
    let e = ui.get();
    // Keep the open menu when a longer selected name moves the filters
    // below the search field.
    let active_menu = remember(|| None::<usize>);
    let measurer = compost_components::canvas::TextMeasurer::default();
    let labels = FILTERS.map(|(name, groups)| filter_label(name, groups, e.key_groups));
    let filters_width = labels
        .iter()
        .map(|(title, active)| {
            let w = measurer
                .measure_style(title, Ditto::types().label)
                .metrics()
                .size[0];
            let padding = if Ditto::touch() { GAP_XL } else { CARD_GAP };
            let icon = CARD_ICON_GAP + GAP_S;
            Dp::from_pixels_f32(w as f32).0.ceil()
                + 2. * padding
                + icon
                + if *active > 1 { ICON_L + GAP_S } else { 0. }
                + GAP_S
        })
        .sum::<f64>();
    let single = room >= filters_width + PICKER_SEARCH_MIN;
    let search = move || {
        let e = ui.get();
        compost_ui::key(e.epoch, || {
            search_field(
                &e.query,
                move |s: String| ui.with_mut(|e| e.query = s),
                "Search keys…",
            )
            .modifier(if single { weight(1.) } else { wide() })
        });
    };
    let menus = move || {
        for (i, (_, groups)) in FILTERS.into_iter().enumerate() {
            compost_ui::key(i, || {
                let (title, active) = labels[i].clone();
                boxed().children(move || {
                    chip(title.clone(), active > 0, move |_| {
                        active_menu.set((active_menu.get() != Some(i)).then_some(i))
                    })
                    .opens_menu(true)
                    .count_optional((active > 1).then_some(active));
                    if active_menu.get() == Some(i) {
                        menu(
                            move || active_menu.set(None),
                            move || {
                                let mask = ui.with(|s| s.key_groups);
                                groups
                                    .iter()
                                    .map(|&group| {
                                        let bit = 1 << group;
                                        MenuItem::new(GROUPS[group].0, move || {
                                            ui.with_mut(|s| s.key_groups ^= bit)
                                        })
                                        .toggle(mask & bit != 0)
                                        .into()
                                    })
                                    .collect::<Vec<MenuEntry>>()
                            },
                        );
                    }
                });
            });
        }
    };
    if single {
        row()
            .modifier(wide())
            .item_spacing(Dp(GAP_S))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                search();
                menus();
            });
    } else {
        column()
            .modifier(wide())
            .item_spacing(Dp(GAP))
            .children(move || {
                search();
                flow_row()
                    .modifier(wide())
                    .item_spacing(Dp(GAP_S))
                    .line_spacing(Dp(GAP_S))
                    .children(menus.clone());
            });
    }
}

fn keymap_card(width: f64, contents: impl Fn() + 'static) {
    use ditto::DittoModifier as _;
    let contents = std::rc::Rc::new(contents);
    let surface = Modifier::new()
        .width(Dp(width))
        .card()
        .padding(Padding::new(
            Dp(GAP_XL),
            Dp(CARD_GAP),
            Dp(GAP_XL),
            Dp(GAP_XL),
        ));
    ditto::card_content(move || {
        let contents = contents.clone();
        column()
            .modifier(surface.clone())
            .item_spacing(Dp(GAP_L))
            .children(move || contents());
    });
}

fn picker(ui: Ui, width: f64) {
    keymap_card(width, move || {
        let e = ui.get();
        let target = if e.target == Target::Key {
            physical(&e)
        } else {
            e.target_label(e.target)
        };
        let drag = e.target == Target::Key;
        row()
            .modifier(wide())
            .item_spacing(Dp(GAP))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                text(format!("Assign to {target}"))
                    .modifier(weight(1.))
                    .style(Ditto::types().panel_title)
                    .color(Ditto::colors().primary);
                if drag {
                    text("click or drag onto any key")
                        .style(Ditto::types().caption)
                        .color(quiet());
                }
            });
        picker_filters(ui, width - 2. * GAP_XL);
        if e.target == Target::Key && e.key_groups == 1 << 9 && e.query.trim().is_empty() {
            note("Select a text to assign it. ⇧ shows what the key types with Shift.");
        }
        compost_ui::key((e.key_groups, e.query.clone()), || {
            picker_rows(move || {
                flow_row()
                    .modifier(wide())
                    .item_spacing(Dp(GAP_S))
                    .line_spacing(Dp(GAP_S))
                    .children(move || {
                        let e = ui.get();
                        let mut count = 0;
                        let q = e.query.trim().to_lowercase();
                        for &i in FILTERS.iter().flat_map(|(_, groups)| groups.iter()) {
                            let (cat, ranges) = GROUPS[i];
                            if !includes(e.key_groups, i) {
                                continue;
                            }
                            let mut new_text = None;
                            for &(start, end) in ranges {
                                for id in start..=end {
                                    let custom = e.info().custom_key(id);
                                    let label = match id {
                                        1 if e.layer == 0 || e.target != Target::Key => continue,
                                        1 => same_as(&e),
                                        0x5221..=0x5224 => format!("Hold {}", name(&e.config, id)),
                                        0xe6 => "AltGr".into(),
                                        0x7e10..=0x7e1f => {
                                            let index = (id - 0x7e10) as usize;
                                            let t = &e.config.texts[index];
                                            if t == &isycat::Text::EMPTY {
                                                if q.is_empty() {
                                                    new_text.get_or_insert(id);
                                                    continue;
                                                }
                                                format!("+ Text {}", index + 1)
                                            } else {
                                                text_label(t, true)
                                            }
                                        }
                                        _ => custom.map_or_else(
                                            || name(&e.config, id),
                                            |k| k.title.clone(),
                                        ),
                                    };
                                    if !matches_query(&e.config, id, cat, &label, &q)
                                        && !custom.is_some_and(|k| {
                                            k.help.to_lowercase().contains(&q)
                                                || name(&e.config, id).to_lowercase().contains(&q)
                                        })
                                    {
                                        continue;
                                    }

                                    compost_ui::key(id, || assignable(ui, &e, id, label));
                                    count += 1;
                                }
                            }
                            if let Some(id) = new_text {
                                button("New text", move || ui.with_mut(|s| s.assign(id)))
                                    .modifier(Modifier::new().height(Dp(PICKER_KEY_HEIGHT)))
                                    .icon(DittoIcons::ADD)
                                    .enabled(e.target.accepts(id));
                                count += 1;
                            }
                        }
                        if count == 0 {
                            text("Nothing matches.").color(quiet());
                        }
                    });
            });
        });
        if e.target != Target::Mask {
            wrap(move || {
                text("Add modifiers").color(quiet());
                for (i, m) in ["Ctrl", "Shift", "Alt", "Win", "Right side"]
                    .into_iter()
                    .enumerate()
                {
                    chip(m, e.mods & (1 << i) != 0, move |_| {
                        ui.with_mut(|s| s.mods ^= 1 << i)
                    });
                }
            });
        }
    });
}
/// What the firmware calls its tap dance. The key itself shows both taps.
fn dance_title(e: &Editor) -> String {
    e.info()
        .custom_key(0x7e07)
        .map_or_else(|| name(&e.config, 0x7e07), |k| k.title.clone())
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
            format!("Tap dance “{}”", dance_title(e)),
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
        1 => (same_as(e), String::new()),
        _ => e.info().custom_key(code).map_or_else(
            || (name(c, code), String::new()),
            |k| (k.title.clone(), k.help.clone()),
        ),
    }
}
fn parent_name(e: &Editor) -> &'static str {
    let layers = &e.config.map.layers;
    layer(layers[layers[e.layer].parent].name)
}
fn same_as(e: &Editor) -> String {
    format!("Same as {}", parent_name(e))
}
fn description(e: &Editor, code: u16) -> String {
    let (name, help) = full_name(e, code);
    if help.is_empty() {
        name
    } else {
        format!("{name}: {help}")
    }
}
fn key_context(e: &Editor, label: &str, inherited: bool) -> String {
    let name = layer(e.config.map.layers[e.layer].name);
    if inherited {
        return format!("{name} layer · same as {}", parent_name(e));
    }
    let key = physical(e);
    if key == label {
        format!("{name} layer")
    } else {
        format!("{name} layer · key “{key}”")
    }
}
fn binding_chip(label: String, inherited: bool) {
    const HEIGHT: f64 = 28.;
    const FONT: f64 = 15.;
    let colors = Ditto::colors();
    let mut style = Ditto::types().key;
    style.font_size = Dp(FONT);
    style.line_height = Ditto::types().panel_title.line_height;
    let shape = rounded(GAP_S);
    boxed()
        .modifier(
            Modifier::new()
                .size_in(Some(Dp(HEIGHT)), None, None, None)
                .height(Dp(HEIGHT))
                .background_with_shape(colors.surface_highest, shape)
                .border_with_shape(Dp(HAIR), colors.edge, shape)
                .padding_symmetric(Dp(CARD_GAP), Dp::ZERO),
        )
        .alignment(Alignment::Center)
        .children(move || {
            text(label.clone())
                .lines(1)
                .style(style)
                .color(if inherited {
                    colors.on_surface_variant
                } else {
                    colors.on_surface
                });
        });
}
fn binding_header(e: &Editor, label: String, bound: u16, inherited: bool) {
    let context = key_context(e, &label, inherited);
    let source = origin(e, bound);
    let id = e.info().id.clone();
    row()
        .modifier(wide())
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let title = label.clone();
            boxed()
                .modifier(weight(1.))
                .alignment(Alignment::CenterStart)
                .children(move || {
                    let name = title.clone();
                    ditto::tooltip(title.clone(), move || binding_chip(name.clone(), inherited));
                });
            if let Some(source) = source {
                source_badge((source == board::FROM_BOARD).then_some(id.as_str()));
            }
        });
    let k = e.key;
    let code = e.config.map.keys[e.layer][k].code;
    row()
        .modifier(wide().size_in(None, None, Ditto::types().body.line_height, None))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            text(context.clone())
                .modifier(weight(1.))
                .style(Ditto::types().caption)
                .color(quiet())
                .lines(LINES);
            ditto::tooltip("Key code and matrix position", move || {
                text(format!(
                    "0x{code:04X} · [{}, {}]",
                    k / isycat::COLS,
                    k % isycat::COLS
                ))
                .style(Ditto::types().caption)
                .color(quiet());
            });
        });
}
fn binding_field(ui: Ui, label: &'static str, target: Target, code: u16) {
    column()
        .modifier(weight(1.))
        .item_spacing(Dp(GAP_S / 2.))
        .children(move || {
            text(label).style(Ditto::types().caption).color(quiet());
            let (value, title) = ui.with(|s| (name(&s.config, code), s.target_label(target)));
            single_reference_field(
                (code != 0).then_some(value),
                move || ui.with_mut(|s| s.pick(target)),
                title,
            )
            .placeholder("Choose a key");
        });
}
fn linked_line(words: String, link: &'static str, action: impl Fn() + Copy + 'static) {
    const HELP_LINE: f64 = 17.;
    row()
        .modifier(wide())
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            if words.is_empty() {
                stretch();
            } else {
                let mut style = Ditto::types().small;
                style.line_height = Some(Dp(HELP_LINE));
                text(words.clone())
                    .modifier(weight(1.))
                    .style(style)
                    .color(quiet())
                    .lines(LINES);
            }
            button(link, action).kind(ButtonKind::Text);
        });
}
fn edit_key_text(e: &mut Editor) {
    // Follow the configured parent, even for an AltGr preset that is temporarily disabled.
    let c = &e.config;
    let slot = c
        .map
        .resolve(e.layer, e.key)
        .and_then(|r| r.binding.code.checked_sub(0x7e10))
        .map(usize::from)
        .filter(|&i| i < c.texts.len())
        .or_else(|| c.texts.iter().position(|t| t == &isycat::Text::EMPTY));
    let Some(slot) = slot else {
        e.status = "All text slots are in use. Clear a slot in Typing first.".into();
        return;
    };
    e.navigate(Page::Typing);
    e.load_text(slot);
}

fn reset_key(e: &mut Editor) {
    let (layer, key) = (e.layer, e.key);
    let binding = DEFAULT.keys[layer][key];
    if let Some(shift) = binding.shift {
        let slot = usize::from(binding.code - 0x7e10);
        if e.config.texts[slot] == isycat::Text::EMPTY {
            // Clearing a text also removes its bindings. Recreate the preset
            // and the selected binding together, preserving all other keys.
            let shift = if shift == binding.name { "" } else { shift };
            if e.config.text_bytes() + binding.name.len() + shift.len() > e.config.text_capacity() {
                e.status = "Free space in Typing or Macros to restore this text.".into();
                return;
            }
            e.edit(|c| {
                c.texts[slot] = isycat::Text::new(binding.name, shift).expect("bundled preset");
                c.map.keys[layer][key] = binding;
            });
            return;
        }
    }
    e.assign(binding.code);
}

fn reset_line(ui: Ui, default: String) {
    let height = Ditto::sizes().row;
    row()
        .modifier(wide().height(height))
        .item_spacing(Dp(GAP))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            let value = default.clone();
            ditto::tooltip(default.clone(), move || {
                text(value.clone())
                    .style(Ditto::types().small)
                    .color(quiet());
            })
            .modifier(weight(1.));
            button("Reset", move || ui.with_mut(reset_key))
                .kind(ButtonKind::Text)
                .icon(DittoIcons::UNDO)
                .modifier(Modifier::new().height(height));
        });
}
fn detail(ui: Ui, width: f64) {
    keymap_card(width, move || {
        let e = ui.get();
        if e.target != Target::Key {
            titled(e.target_label(e.target), || {});
            note("Choose a key or chord for this action.");
            wrap(move || {
                button("Cancel", move || {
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
            });
            return;
        }
        let (k, l) = (e.key, e.layer);
        let c = &*e.config;
        let r = c.settings.resolve(&c.map, l, k).unwrap();
        let inherited = r.source != l;
        let bound = r.binding.code;
        let code = c.map.keys[l][k].code;
        let defaults = DEFAULT.keys[l][k].code;
        let (label, help) = full_name(&e, bound);
        column()
            .modifier(wide())
            .item_spacing(Dp(GAP_S))
            .children(move || ui.with(|s| binding_header(s, label.clone(), bound, inherited)));
        if inherited && (r.source != c.map.layers[l].parent || r.mods != 0) {
            let mut source = format!("From {}", layer(c.map.layers[r.source].name));
            if r.mods != 0 {
                source.push_str(&format!(" with {}", mod_names(r.mods)));
            }
            note(source);
        }
        match bound {
            0x7e0a..=0x7e0d => {
                let i = usize::from(bound - 0x7e0a);
                let (tap, hold) = c.settings.tap_hold[i];
                column()
                    .modifier(wide())
                    .item_spacing(Dp(GAP_S))
                    .children(move || {
                        row()
                            .modifier(wide())
                            .item_spacing(Dp(GAP))
                            .children(move || {
                                binding_field(ui, "Tap", Target::Tap(i), tap);
                                binding_field(ui, "Hold", Target::Hold(i), hold);
                            });
                        let used = format!("Slot TH{}. Every key that uses it changes too.", i + 1);
                        linked_line(used, "Edit tap/hold", move || {
                            ui.with_mut(|s| {
                                s.behaviour = 2;
                                s.navigate(Page::Behaviour)
                            })
                        });
                    });
            }
            0x7700..=0x7707 => linked_line(help, "Edit macro", move || {
                ui.with_mut(|s| s.open_macro(usize::from(bound - 0x7700)))
            }),
            0x7e07 => linked_line(help, "Edit tap dance", move || {
                ui.with_mut(|s| {
                    s.behaviour = 1;
                    s.navigate(Page::Behaviour)
                })
            }),
            0x7e0e => linked_line(help, "Game mode settings", move || {
                ui.with_mut(|s| s.navigate(Page::Game))
            }),
            0x5221..=0x5224 => note("Active while held"),
            0x7e00 | 0x7e01 if help.is_empty() => note("Hold Ctrl and Shift to use this action."),
            _ if !help.is_empty() => note(help),
            _ => {}
        }
        match bound {
            0x7c00 => warn("Enters the bootloader immediately."),
            0x7e06 => warn("Hold for 500 ms and release to enter the bootloader."),
            _ => {}
        }
        if code != defaults {
            let label = match DEFAULT.keys[l][k].shift {
                Some(shift) if c.texts[usize::from(defaults - 0x7e10)] == isycat::Text::EMPTY => {
                    format!("{} · {shift}", DEFAULT.keys[l][k].name)
                }
                _ => description(&e, defaults),
            };
            reset_line(ui, format!("Your default · {label}"));
        }
        let inherit = (l > 0).then(|| same_as(&e));
        wrap(move || {
            if let Some(label) = &inherit {
                // A modified transparent key still adds modifiers. A disabled
                // AltGr preset also resolves through its parent temporarily.
                button(label.clone(), move || ui.with_mut(|s| s.assign(1))).enabled(code != 1);
            }
            button("Disable key", move || ui.with_mut(|s| s.assign(0))).enabled(code != 0);
            button("Type text", move || ui.with_mut(edit_key_text)).icon(icons::TITLE);
        });
    });
}
pub fn panel(ui: Ui, width: f64) {
    beside(
        width,
        TWO_COLUMNS,
        vec![
            (1., std::rc::Rc::new(move |w| detail(ui, w))),
            (2., std::rc::Rc::new(move |w| picker(ui, w))),
        ],
    );
}
#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use compost_ui::{MOUSE_POINTER_ID, PxPosition, headless::HeadlessConfig};
    #[test]
    fn type_text_follows_inheritance_and_never_opens_an_unrelated_full_slot() {
        let mut e = Editor::default();
        e.navigate(Page::Keymap);
        e.key = KEYS.iter().find(|k| k.id == "a").unwrap().index;
        e.layer = 3;
        e.edit(|c| assert!(c.map.set_parent(3, 1)));
        edit_key_text(&mut e);
        assert!(e.page == Page::Typing);
        assert_eq!((&e.draft[..], &e.shift[..]), ("å", "Å"));
        e.navigate(Page::Keymap);
        e.layer = 0;
        e.edit(|c| c.texts.fill(isycat::Text::new("occupied", "").unwrap()));
        e.load_text(9);
        edit_key_text(&mut e);
        assert!(e.page == Page::Keymap);
        assert!(e.status.contains("All text slots"));
        assert_eq!(e.text_slot, 9);
    }

    #[test]
    fn reset_recreates_a_removed_text_and_binding_as_one_edit() {
        let mut e = Editor::default();
        e.navigate(Page::Keymap);
        e.layer = 1;
        e.key = KEYS.iter().find(|k| k.id == "a").unwrap().index;
        let slot = usize::from(DEFAULT.keys[1][e.key].code - 0x7e10);
        e.load_text(slot);
        e.clear_text();
        let before = e.config.clone();
        reset_key(&mut e);
        assert!(e.page == Page::Keymap);
        assert_eq!(e.config.texts[slot].plain(), "å");
        assert_eq!(e.config.texts[slot].shift(), "Å");
        assert_eq!(e.config.map.keys[1][e.key], DEFAULT.keys[1][e.key]);
        e.history(true);
        assert!(e.config == before);
    }
    #[test]
    fn detail_names_the_physical_key_only_when_its_action_differs() {
        let mut e = Editor::default();
        e.layer = 0;
        e.key = KEYS.iter().find(|k| k.id == "esc").unwrap().index;
        assert_eq!(key_context(&e, "Esc", false), "Base layer");
        assert_eq!(
            key_context(&e, "Tap/hold 1", false),
            "Base layer · key “Esc”"
        );
    }

    #[test]
    fn inheritance_labels_follow_the_configured_parent_even_across_multiple_layers() {
        let mut e = Editor::default();
        e.layer = 2;
        e.key = KEYS.iter().find(|k| k.id == "a").unwrap().index;
        let k = e.key;
        e.edit(|c| {
            assert!(c.map.set_parent(2, 1));
            c.map.keys[2][k] = isycat::binding(1);
            c.map.keys[1][k] = isycat::binding(1);
        });
        let r = e.config.map.resolve(2, k).unwrap();
        assert_eq!(r.source, 0);
        assert_eq!(same_as(&e), "Same as AltGr");
        assert_eq!(description(&e, 1), "Same as AltGr");
        assert_eq!(key_context(&e, "A", true), "Fn layer · same as AltGr");
        e.edit(|c| assert!(c.map.set_parent(2, 0)));
        assert_eq!(same_as(&e), "Same as Base");
        assert_eq!(key_context(&e, "A", true), "Fn layer · same as Base");
    }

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
    fn modified_parent() {
        let ui = remember(|| {
            let mut e = Editor::default();
            e.navigate(Page::Keymap);
            e.layer = 2;
            e.key = KEYS.iter().find(|k| k.id == "l").unwrap().index;
            e
        });
        ditto_theme(move || {
            column().children(move || {
                detail(ui, 510.);
                text(ui.with(|e| format!("Binding {}", e.config.map.keys[e.layer][e.key].code)));
            });
        });
    }

    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn same_as_base_removes_added_ctrl() {
        let mut renderer = EntryPoint::new(modified_parent)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 530,
                height: 600,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(4);
        let tree = renderer.inspect_components();
        assert!(tree.matching_label("Binding 257").next().is_some());
        let b = tree
            .matching_label("Same as Base")
            .filter_map(|n| n.bounds())
            .last()
            .unwrap();
        let p = PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.);
        renderer.pointer_move(MOUSE_POINTER_ID, p);
        renderer.pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
        renderer.step_frame();
        renderer.pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Left);
        renderer.render_frames(5);
        assert!(
            renderer
                .inspect_components()
                .matching_label("Binding 1")
                .next()
                .is_some()
        );
    }

    #[compost]
    fn paint_editor() {
        let ui = remember(|| {
            let mut e = Editor::default();
            e.navigate(Page::Lighting);
            e.animate = false;
            e.lights = crate::editor::Lights::Paint;
            e.slot = Some(0);
            e
        });
        ditto_theme(move || {
            column().children(move || {
                stage(ui, 498.);
                let count = ui.with(|s| {
                    KEYS.iter()
                        .filter(|k| matches!(k.id, "a" | "s") && s.config.paint_slots[k.index] == 1)
                        .count()
                });
                text(format!("Painted {count}"));
                chip("Undo stroke", false, move |_| {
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
            (a, s, PressKeyEventType::Left, "Painted 2"),
            // A drag with the right button erases every key it crosses.
            (a, s, PressKeyEventType::Right, "Painted 0"),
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
