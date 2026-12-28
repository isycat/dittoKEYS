use std::{env, fs, path::PathBuf};
use yaml_rust::{Yaml, YamlLoader};

fn parse(source: &str) -> Yaml {
    assert_eq!(
        source.trim_end().lines().last(),
        Some("..."),
        "end YAML with ..."
    );
    let mut docs = YamlLoader::load_from_str(source).expect("invalid YAML");
    assert_eq!(docs.len(), 1);
    docs.pop().unwrap()
}
fn number(v: &Yaml) -> f32 {
    v.as_i64()
        .map(|n| n as f32)
        .unwrap_or_else(|| v.as_f64().unwrap() as f32)
}
fn index(v: &Yaml) -> usize {
    usize::try_from(v.as_i64().unwrap()).unwrap()
}
fn string(v: &Yaml) -> &str {
    v.as_str().expect("expected a string")
}
fn release(text: &str) -> u16 {
    let mut parts = text.split('.');
    let mut digit = |digits| {
        parts
            .next()
            .filter(|s| s.len() <= digits && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|part| part.parse::<u16>().ok())
            .expect("USB release must be major.minor.patch with decimal digits")
    };
    let major = digit(2);
    let value = ((major / 10) << 12) | ((major % 10) << 8) | (digit(1) << 4) | digit(1);
    assert!(parts.next().is_none(), "unexpected USB release suffix");
    value
}
#[test]
fn release_bcd() {
    assert_eq!(release("1.0.1"), 0x101);
    assert_eq!(release("2.3.4"), 0x234);
    assert_eq!(release("12.3.4"), 0x1234);
    for bad in ["100.0.0", "1.20.1", "2.0", "1.0.+", "1.2.3.4"] {
        assert!(std::panic::catch_unwind(|| release(bad)).is_err());
    }
}
pub fn generate(board: &str, layout: &str, map: &str) {
    let board = parse(board);
    let cols = board["matrix"]["read"].as_vec().unwrap().len();
    let rows = board["matrix"]["strobe"].as_vec().unwrap().len();
    let count = cols * rows;
    let layout = parse(layout);
    let keys = layout["keys"].as_hash().unwrap();
    let mut out = format!(
        "pub const NAME:&str={:?};pub const COLS:usize={cols};pub const ROWS:usize={rows};pub const KEYS:[keyboard_core::Key;{}]=[",
        string(&board["name"]),
        keys.len()
    );
    let mut shapes = vec![(1., 1., None); count];
    let mut positions = Vec::new();
    let mut ids = std::collections::BTreeMap::new();
    let mut used = vec![false; count];
    for (id, key) in keys {
        let id = string(id);
        let (r, c) = (index(&key["m"][0]), index(&key["m"][1]));
        assert!(r < rows && c < cols, "invalid position for {id}");
        let i = r * cols + c;
        assert!(!used[i], "duplicate matrix position {id}");
        used[i] = true;
        ids.insert(id, i);
        let (x, y) = (number(&key["at"][0]), number(&key["at"][1]));
        let dim = |name: &str, default| {
            if key[name].is_badvalue() {
                default
            } else {
                number(&key[name])
            }
        };
        let (w, h) = (dim("w", 1.), dim("h", 1.));
        assert!(w > 0. && h > 0., "invalid size for {id}");
        let secondary = if ["x2", "y2", "w2", "h2"]
            .iter()
            .any(|name| !key[*name].is_badvalue())
        {
            let (w2, h2) = (dim("w2", w), dim("h2", h));
            assert!(w2 > 0. && h2 > 0., "invalid second rectangle for {id}");
            Some([dim("x2", 0.), dim("y2", 0.), w2, h2])
        } else {
            None
        };
        shapes[i] = (w, h, secondary);
        positions.push((y, x, i));
        out += &format!(
            "keyboard_core::Key{{id:{id:?},index:{i},x:{x:?},y:{y:?},width:{w:?},height:{h:?},secondary:{secondary:?}}},"
        );
    }
    positions.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let map = parse(map);
    let custom: Vec<_> = map["custom_keycodes"]
        .as_vec()
        .into_iter()
        .flatten()
        .map(|v| if v.is_null() { "" } else { string(v) })
        .collect();
    assert!(custom.len() <= 16, "too many legacy keycodes");
    let codes = named_codes(&map["keycodes"], &custom);
    let binding = |name: &str| {
        codes
            .get(name)
            .copied()
            .unwrap_or_else(|| keycode(name, &custom))
    };
    let layers = map["layers"].as_hash().unwrap();
    let names: Vec<_> = layers.keys().map(string).collect();
    assert_eq!(names.first(), Some(&"base"));
    let layer_id = |name: &str| {
        names
            .iter()
            .position(|&n| n == name)
            .unwrap_or_else(|| panic!("unknown layer {name}"))
    };
    out += &format!(
        "]; pub type Map=keyboard_core::Keymap<{},{}>;pub const DEFAULT:Map=Map{{layers:[",
        layers.len(),
        count
    );
    let mut parents = vec![];
    for (name, l) in layers {
        let parent = if name == &Yaml::String("base".into()) {
            assert!(l["parent"].is_badvalue());
            0
        } else {
            layer_id(string(&l["parent"]))
        };
        parents.push(parent);
        let mods = match l["unlisted_keys"].as_str() {
            None => 0,
            Some("with_right_alt") => 64,
            Some(v) => panic!("unknown fallback {v}"),
        };
        out += &format!(
            "keyboard_core::Layer{{name:{:?},parent:{parent},fallback_mods:{mods}}},",
            string(name)
        );
    }
    for mut p in parents.iter().copied() {
        for _ in 0..parents.len() {
            p = parents[p]
        }
        assert_eq!(p, 0, "parent cycle")
    }
    out += "],keys:[";
    let mut texts = vec![];
    for (name, l) in layers {
        let mut values = vec![None; count];
        if let Some(rows) = l["keys"].as_vec() {
            let mut pos = positions.iter().peekable();
            for row in rows {
                let y = pos.peek().expect("extra row").0;
                for action in row.as_vec().unwrap() {
                    let &(actual, _, i) = pos.next().expect("too many keys");
                    assert_eq!(actual, y, "row too wide");
                    values[i] = Some(action);
                }
                assert!(pos.peek().is_none_or(|p| p.0 != y), "row too short")
            }
            assert!(pos.next().is_none(), "missing rows")
        } else {
            for (id, action) in l["keys"].as_hash().unwrap() {
                values[ids[string(id)]] = Some(action)
            }
        }
        out += "[";
        for (i, v) in values.into_iter().enumerate() {
            let (label, code, shift) = match v {
                Some(v) if v.as_hash().is_some() => {
                    let text = string(&v["type"]);
                    let shift = v["shift"].as_str().unwrap_or(text);
                    let pair = (text, shift);
                    let slot = texts.iter().position(|p| *p == pair).unwrap_or_else(|| {
                        texts.push(pair);
                        texts.len() - 1
                    });
                    assert!(slot < 16);
                    (text, 0x7e10 + slot as u16, Some(shift))
                }
                _ => {
                    let label = v
                        .map(string)
                        .unwrap_or(if used[i] && string(name) != "base" {
                            "Transparent"
                        } else {
                            "None"
                        });
                    let code = if let Some(n) = label
                        .strip_prefix("Layer(")
                        .and_then(|n| n.strip_suffix(')'))
                    {
                        0x5220 + layer_id(n) as u16
                    } else if let Some(n) = label
                        .strip_prefix("ToggleLayer(")
                        .and_then(|n| n.strip_suffix(')'))
                    {
                        0x5260 + layer_id(n) as u16
                    } else if let Some(n) = label
                        .strip_prefix("SwitchLayer(")
                        .and_then(|n| n.strip_suffix(')'))
                    {
                        0x5200 + layer_id(n) as u16
                    } else {
                        binding(label)
                    };
                    (label, code, None)
                }
            };
            out +=
                &format!("keyboard_core::Binding{{name:{label:?},code:{code},shift:{shift:?}}},");
        }
        out += "],";
    }
    out += "]};";
    let encoder = board["encoder"]["press"].as_str().map(|name| ids[name]);
    if encoder.is_some() {
        let mut turns = Vec::new();
        for layer in layers.values() {
            let pair = layer["encoder"]
                .as_vec()
                .expect("expected encoder: [counterclockwise, clockwise]");
            assert_eq!(pair.len(), 2);
            turns.push([binding(string(&pair[0])), binding(string(&pair[1]))]);
        }
        out += &format!("pub const ENCODER:[[u16;2];{}]={turns:?};", turns.len());
    }
    #[cfg(feature = "via")]
    if env::var_os("CARGO_FEATURE_VIA").is_some() {
        via::export(
            &board,
            &positions,
            &shapes,
            &texts,
            &custom,
            (rows, cols),
            encoder,
        );
    }
    let usb = &board["usb"];
    out += &format!(
        "pub const VID:u16={};pub const PID:u16={};pub const RELEASE:u16={};",
        index(&usb["vid"]),
        index(&usb["pid"]),
        release(string(&usb["release"]))
    );
    out += &lighting(&board, &layout, cols);
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("map.rs"),
        out,
    )
    .unwrap();
}

// Board-specific wire codes are explicit. They must never shift legacy VIA
// slots or silently reinterpret built-in actions.
fn named_codes<'a>(node: &'a Yaml, custom: &[&str]) -> std::collections::BTreeMap<&'a str, u16> {
    let mut codes = std::collections::BTreeMap::new();
    if node.is_badvalue() {
        return codes;
    }
    for (name, code) in node.as_hash().expect("expected keycodes mapping") {
        let name = string(name);
        assert!(
            !name.trim().is_empty()
                && name.trim() == name
                && !name.contains(['(', ')'])
                && !custom.contains(&name)
                && builtin(name).is_none(),
            "invalid or reserved action name {name}"
        );
        let code = code
            .as_i64()
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or_else(|| panic!("expected 16-bit code for {name}"));
        codes.insert(name, code);
    }
    codes
}

fn keycode(name: &str, custom: &[&str]) -> u16 {
    builtin(name).unwrap_or_else(|| {
        0x7e00
            + custom
                .iter()
                .position(|&s| !s.is_empty() && s == name)
                .unwrap_or_else(|| panic!("unknown action {name}")) as u16
    })
}

fn builtin(name: &str) -> Option<u16> {
    for (start, list) in [
        (0, "None Transparent"),
        (
            4,
            "A B C D E F G H I J K L M N O P Q R S T U V W X Y Z 1 2 3 4 5 6 7 8 9 0 Enter Esc Backspace Tab Space Minus Equal LBracket RBracket Backslash NonUsHash Semicolon Quote Grave Comma Dot Slash CapsLock F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 PrintScreen ScrollLock Pause Insert Home PgUp Delete End PgDn Right Left Down Up",
        ),
        (0xe0, "LCtrl LShift LAlt LGui RCtrl RShift RAlt RGui"),
        (
            0xa8,
            "Consumer.Mute Consumer.VolumeUp Consumer.VolumeDown Consumer.NextTrack Consumer.PreviousTrack Consumer.Stop Consumer.PlayPause",
        ),
        (
            0x7820,
            "Lighting.NextZone Rgb.Next Rgb.Previous Rgb.HueUp Rgb.HueDown Rgb.SaturationUp Rgb.SaturationDown Rgb.BrightnessUp Rgb.BrightnessDown Rgb.SpeedUp Rgb.SpeedDown",
        ),
    ] {
        if let Some(i) = list.split_whitespace().position(|n| n == name) {
            return Some(start + i as u16);
        }
    }
    Some(match name {
        "F22" => 0x71,
        "F23" => 0x72,
        "F24" => 0x73,
        "NonUsBackslash" => 0x64,
        "App" => 0x65,
        "Ctrl+Transparent" => 0x101,
        "Ctrl+Keypad5" => 0x15d,
        "Bootloader" => 0x7c00,
        "NkroToggle" => 0x7013,
        _ => return None,
    })
}

#[test]
fn named_board_codes_leave_standard_and_legacy_slots_intact() {
    let map = parse("keycodes: {PlayNext: 0x7e13, Mac: 0x0904}\n...\n");
    let codes = named_codes(&map["keycodes"], &["GameMode"]);
    assert_eq!(codes["PlayNext"], 0x7e13);
    assert_eq!(codes["Mac"], 0x0904);
    assert_eq!(keycode("GameMode", &["GameMode"]), 0x7e00);
    assert_eq!(keycode("Esc", &[]), 0x29);
    assert!(named_codes(&map["absent"], &[]).is_empty());
    for invalid in [
        "Esc: 5",
        "GameMode: 0",
        "Layer(fn): 9",
        "X: -1",
        "X: 65536",
        "X: abc",
    ] {
        let doc = parse(&format!("{invalid}\n...\n"));
        assert!(std::panic::catch_unwind(|| named_codes(&doc, &["GameMode"])).is_err());
    }
}

#[cfg(feature = "via")]
pub mod via;

fn modifier(s: &str) -> u8 {
    match s {
        "Ctrl" => 1,
        "Shift" => 2,
        "Alt" => 4,
        "Gui" => 8,
        _ => panic!("invalid modifier {s}"),
    }
}
fn mods(y: &Yaml) -> u8 {
    if y.is_badvalue() {
        0
    } else if let Some(items) = y.as_vec() {
        items.iter().fold(0, |bits, m| bits | modifier(string(m)))
    } else {
        modifier(string(y))
    }
}
fn chord(y: &Yaml) -> u16 {
    let mut pieces = string(y).rsplit('+');
    let key = keycode(pieces.next().unwrap(), &[]);
    pieces.fold(key, |code, m| code | u16::from(modifier(m)) << 8)
}
fn ms(y: &Yaml) -> u32 {
    string(y).strip_suffix("ms").unwrap().parse().unwrap()
}
mod migrations;

/// Compile the shared input engine and text timings independently of board-specific features.
pub fn engine_settings(board: &str, features: &str, keymap: &str) -> String {
    engine_settings_for(&parse(board), &parse(features), &parse(keymap))
}

fn engine_settings_for(b: &Yaml, f: &Yaml, map: &Yaml) -> String {
    let altgr = &map["layers"]["altgr"];
    let enabled = altgr["enabled"].as_bool().unwrap_or(true);
    let plain = altgr["plain_right_alt"].as_bool().unwrap_or(false);
    let extra = altgr["enable_extra_keys"].as_bool().unwrap_or(true);
    let aliases: Vec<u16> = altgr["extra_keys"]
        .as_vec()
        .into_iter()
        .flatten()
        .map(chord)
        .collect();
    let tap = match altgr["tap_alone"].as_str() {
        Some("RAlt") => true,
        None | Some("nothing") => false,
        _ => panic!("tap_alone must be nothing or RAlt"),
    };
    let debounce = ms(&b["matrix"]["debounce"]["time"]);
    let th = &f["tap_hold"];
    let td = &f["tap_dance"]["pause"];
    let mut slots = [(0u16, 0u16); 4];
    for (id, v) in th["defaults"].as_hash().unwrap() {
        slots[index(id) - 1] = (chord(&v["tap"]), chord(&v["hold"]))
    }
    let remaps = &f["remaps"];
    let mut rules = String::new();
    let mut groups = 0u32;
    for (i, (_, group)) in remaps["groups"].as_hash().unwrap().iter().enumerate() {
        assert!(i < 32);
        if group["setting"]["default"].as_bool().unwrap() {
            groups |= 1 << i
        }
        for r in group["rules"].as_vec().unwrap() {
            rules += &format!(
                "keyboard_core::engine::Rule{{group:{i},key:{},need:{},forbid:{},remove:{},send:{}}},",
                chord(&r["on"]),
                mods(&r["need"]),
                mods(&r["forbid"]),
                mods(&r["remove"]),
                chord(&r["send"])
            );
        }
    }
    let out = format!(
        "pub const SETTINGS:keyboard_core::engine::Settings=keyboard_core::engine::Settings{{altgr_enabled:{enabled},plain_ralt:{plain},altgr_extra:{extra},tap_ralt:{tap},extra_keys:&{aliases:?},debounce:{debounce},hold_ms:{},interrupt_hold:{},dance_ms:{},dance:[{},{}],tap_hold:{slots:?},rules:&[{rules}],groups:{groups},mask:{},hide:{},add_first:{}}};",
        ms(&th["term"]["setting"]["default"]),
        th["hold_when_other_key_pressed"].as_bool().unwrap(),
        ms(&td["term"]["setting"]["default"]),
        chord(&td["taps"][0]),
        chord(&td["taps"][1]),
        chord(&remaps["alt_mask_key"]),
        remaps["hide_until_released"].as_bool().unwrap(),
        remaps["add_before_remove"].as_bool().unwrap()
    );
    let w = &f["type_text"]["windows"];
    let lock = &w["num_lock"];
    let host = match string(&f["type_text"]["host"]) {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" => "Mac",
        name => panic!("Unknown host {name}"),
    };
    out + &format!(
        "pub const TIMING:keyboard_core::typing::Timing=keyboard_core::typing::Timing{{host:keyboard_core::typing::Host::{host},key_ms:{},confirm_ms:{},restore_ms:{}}};",
        ms(&w["key_delay"]),
        ms(&lock["confirm_with_host"]),
        ms(&lock["restore_after"])
    )
}

pub fn settings(board: &str, layout: &str, board_features: &str, features: &str, keymap: &str) {
    let b = parse(board);
    let f = parse(features);
    let out = engine_settings_for(&b, &f, &parse(keymap));
    let remaps = &f["remaps"];
    let game = &f["custom"]["settings"]["game"]["items"];
    let toggle = |name: &str| game[name]["default"].as_bool().unwrap();
    let out = out
        + &format!(
            "\n pub const GAME:game_mode::GameMode=game_mode::GameMode{{active:false,follow:{},swap:{},target:{},bypass:{},led:{}}};",
            toggle("follow_num_lock"),
            toggle("f1_swap"),
            chord(&game["f1_target"]["default"]),
            toggle("bypass"),
            toggle("led")
        );
    let paint = &f["lighting"]["paint"]["palette"];
    let group_labels: Vec<_> = remaps["groups"]
        .as_hash()
        .unwrap()
        .values()
        .map(|g| string(&g["setting"]["label"]))
        .collect();
    let game_labels: Vec<_> = game
        .as_hash()
        .unwrap()
        .iter()
        .map(|(key, item)| {
            let name = string(key);
            let label = item["label"].as_str().unwrap_or(match name {
                "led_colour" => "F1 light colour",
                "led_brightness" => "F1 light brightness",
                _ => name,
            });
            (name, label)
        })
        .collect();
    let out = out
        + &format!(
            "pub const GROUP_LABELS:&[&str]=&{group_labels:?};
        pub const GAME_LABELS:&[(&str,&str)]=&{game_labels:?};
        pub const GAME_TITLE:&str={:?}; pub const MCU:&str={:?};
        pub const LED_DRIVER:&str={:?}; pub const USB_HUB:&str={:?};",
            f["custom"]["settings"]["game"]["label"]
                .as_str()
                .unwrap_or_default(),
            b["chip"].as_str().unwrap_or_default(),
            b["leds"]["driver"].as_str().unwrap_or_default(),
            b["extras"]["hub"]["driver"].as_str().unwrap_or_default()
        );
    let palette: Vec<[u8; 3]> = paint["defaults"]
        .as_vec()
        .unwrap()
        .iter()
        .map(|col| {
            assert_eq!(col.as_vec().unwrap().len(), 3);
            core::array::from_fn(|i| {
                index(&col[i])
                    .try_into()
                    .expect("Invalid palette component")
            })
        })
        .collect();
    assert_eq!(palette.len(), index(&paint["size"]));
    let layout = parse(layout);
    let mut slots = vec![
        0u8;
        b["matrix"]["read"].as_vec().unwrap().len()
            * b["matrix"]["strobe"].as_vec().unwrap().len()
    ];
    let painted = &f["lighting"]["paint"]["keys"];
    if !painted.is_badvalue() {
        for (name, slot) in painted
            .as_hash()
            .expect("paint.keys must map key ids to palette slots")
        {
            let id = string(name);
            let m = &layout["keys"][id]["m"];
            assert!(!m.is_badvalue(), "unknown painted key {id}");
            let slot = index(slot);
            assert!(
                (1..=palette.len()).contains(&slot),
                "invalid palette slot for {id}"
            );
            slots[index(&m[0]) * b["matrix"]["read"].as_vec().unwrap().len() + index(&m[1])] =
                slot as u8;
        }
    }
    let stock = parse(board_features);
    let base = &stock["lighting"]["defaults"];
    let personal = &f["lighting"]["defaults"];
    let setting = |id: &str| {
        if personal[id].is_badvalue() {
            &base[id]
        } else {
            &personal[id]
        }
    };
    let effect = match string(setting("effect")) {
        "cycle_left_right" => 3,
        name => [
            "solid",
            "breathing",
            "cycle",
            "horizontal",
            "vertical",
            "chevron",
            "spiral",
            "raindrops",
            "reactive",
            "splash",
        ]
        .iter()
        .position(|v| v.eq_ignore_ascii_case(name))
        .expect("invalid lighting effect"),
    };
    let hsv = |colour: &Yaml, brightness: &Yaml| {
        [&colour["h"], &colour["s"], brightness]
            .map(|v| u8::try_from(index(v)).expect("invalid HSV channel"))
    };
    let scroll = &f["lighting"]["indicators"]["scroll_lock"]["defaults"];
    let out = out
        + &format!(
            "pub const PAINT_SLOTS:[u8;{}]={slots:?};
        pub const GAME_HSV:[u8;3]={:?};
        pub const SCROLL_HSV:[u8;3]={:?};
        pub const SCROLL_ENABLED:bool={};
        pub const EFFECT:u8={effect};pub const SPEED:u8={};pub const EFFECT_HSV:[u8;3]={:?};",
            slots.len(),
            hsv(
                &game["led_colour"]["default"],
                &game["led_brightness"]["default"]
            ),
            hsv(&scroll["colour"], &scroll["brightness"]),
            scroll["enabled"].as_bool().unwrap(),
            index(setting("speed")),
            hsv(setting("color"), setting("brightness"))
        );
    let out = out
        + &format!("pub const PALETTE:[[u8;3];{}]={palette:?};", palette.len())
        + &migrations::generate(&f);
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("settings.rs"),
        out,
    )
    .unwrap();
}

pub fn hardware(source: &str) {
    let b = parse(source);
    let m = &b["matrix"];
    // The MCU reserves these two pins for the USB peripheral.
    let mut used = std::collections::BTreeSet::from(["pa24".to_owned(), "pa25".to_owned()]);
    let mut pin = |v: &Yaml| {
        let name = string(v).to_ascii_lowercase();
        assert!(
            name.len() == 4
                && (name.starts_with("pa") || name.starts_with("pb"))
                && name[2..].bytes().all(|v| v.is_ascii_digit())
                && name[2..].parse::<u8>().unwrap() < 32,
            "invalid pin {name}"
        );
        assert!(used.insert(name.clone()), "pin assigned twice: {name}");
        name
    };
    let mut pins = |key: &str| {
        m[key]
            .as_vec()
            .unwrap()
            .iter()
            .map(|p| {
                let pin = pin(p);
                format!("DynPin::from($p.{pin})")
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let out = format!(
        "macro_rules! matrix {{($p:ident)=>{{Matrix{{rows:[{}],columns:[{}],settle_us:{}}}}}}}
 pub const MAKER:&str={:?};pub const PRODUCT:&str={:?};",
        pins("strobe"),
        pins("read"),
        string(&m["settle"])
            .strip_suffix("us")
            .unwrap()
            .parse::<u32>()
            .unwrap(),
        string(&b["usb"]["manufacturer"]),
        string(&b["usb"]["product"])
    );
    let packed = m["read"]
        .as_vec()
        .unwrap()
        .iter()
        .enumerate()
        .all(|(i, p)| string(p) == format!("PA{i:02}"));
    let hub = &b["extras"]["hub"];
    let extras = &b["extras"];
    let sr = &extras["shift_register"];
    let spi = &b["buses"][string(&sr["spi"])];
    let [data, clock, latch, enable, active] = [
        &spi["mosi"],
        &spi["sck"],
        &sr["latch"],
        &sr["output_enable"],
        &extras["hub_active"],
    ]
    .map(&mut pin);
    let mut adc = String::new();
    for (name, field) in [("VBUS", "vbus_5v"), ("CC1", "con1_cc"), ("CC2", "con2_cc")] {
        let entry = &extras["adc"][field];
        let p = pin(&entry["pin"]);
        let channel = index(&entry["ain"]);
        assert!(
            matches!(
                (p.as_str(), channel),
                ("pb00", 12) | ("pb01", 13) | ("pb02", 14)
            ),
            "invalid CTRL ADC0 pin/channel for {field}"
        );
        adc += &format!(
            "pub const {name}:u8={channel}; macro_rules! {field} {{($p:ident)=>{{$p.{p}.into_alternate::<hal::gpio::B>()}}}}"
        );
    }
    let out=out+&adc+&format!("macro_rules! shift_pins {{($p:ident)=>{{($p.{data},$p.{clock},$p.{latch},$p.{enable})}}}}
    macro_rules! hub_active_pin {{($p:ident)=>{{$p.{active}}}}}");
    let mut out = out;
    for (name, id, sercom) in [
        ("Hub", string(&hub["bus"]), 0),
        ("Led", string(&b["leds"]["bus"]), 1),
    ] {
        let bus = &b["buses"][id];
        assert_eq!(
            index(&bus["sercom"]),
            sercom,
            "unsupported {name} controller"
        );
        assert_eq!(
            bus["dma"].as_bool(),
            Some(sercom == 1),
            "unsupported {name} DMA selection"
        );
        let sda = pin(&bus["sda"]);
        let scl = pin(&bus["scl"]);
        out += &format!(
            "type {name}Pads=i2c::PadsFromIds<Sercom{sercom},hal::gpio::{},hal::gpio::{}>;
             macro_rules! {}_pads {{($p:ident)=>{{{name}Pads::new($p.{sda},$p.{scl})}}}}",
            sda.to_ascii_uppercase(),
            scl.to_ascii_uppercase(),
            name.to_ascii_lowercase()
        );
    }
    let freq = |id: &str| {
        string(&b["buses"][id]["speed"])
            .strip_suffix("kHz")
            .unwrap()
            .parse::<u32>()
            .unwrap()
            * 1000
    };
    let out = out
        + &format!(
            "pub const PACKED:bool={packed};pub const HUB_ADDRESS:u8={};pub const HUB_IDS:[u16;3]=[{},{},{}];pub const HUB_NAMES:[&str;3]=[{:?},{:?},\"Unavailable\"];pub const HUB_HZ:u32={};pub const LED_HZ:u32={};",
            index(&hub["address"]),
            index(&hub["vid"]),
            index(&hub["pid"]),
            release(string(&hub["release"])),
            string(&hub["manufacturer"]),
            string(&hub["product"]),
            freq(string(&hub["bus"])),
            freq(string(&b["leds"]["bus"]))
        );
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("hardware.rs"),
        out,
    )
    .unwrap();
}

fn lighting(b: &Yaml, layout: &Yaml, cols: usize) -> String {
    let Some(chips) = b["leds"]["chips"].as_hash() else {
        return String::new();
    };
    if b["leds"]["driver"].as_str() == Some("aw20216s") {
        return aw20216s(b, layout, cols);
    }
    let fps = index(&b["leds"]["fps"]);
    assert!((1..=255).contains(&fps), "leds.fps must fit in 1..=255");
    let keys = layout["keys"].as_hash().unwrap();
    let lower = layout["underglow"]
        .as_vec()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut out = format!(
        "pub const ADDRESSES:[u8;{}]={:?};pub const CURRENT_LIMIT:u8={};pub const LED_FPS:u8={fps};pub const LEDS:[keyboard_core::lighting::Led;{}]=[",
        chips.len(),
        chips.values().map(index).collect::<Vec<_>>(),
        index(&b["leds"]["max_current"]),
        keys.len() + lower.len()
    );
    let mut channels = std::collections::BTreeSet::new();
    for group in [
        keys.values().collect::<Vec<_>>(),
        lower.iter().collect::<Vec<_>>(),
    ] {
        let coord = |led: &Yaml, axis: usize| number(&led["at"][axis]);
        let pixel = |led: &Yaml, axis: usize| {
            let extent = [224, 64][axis];
            if !led["pixel"].is_badvalue() {
                let point = led["pixel"].as_vec().expect("pixel must be [x, y]");
                assert_eq!(point.len(), 2, "pixel must be [x, y]");
                let value = index(&point[axis]);
                assert!(value <= extent, "pixel outside the 224 by 64 effect grid");
                return value as u8;
            }
            let min = group
                .iter()
                .map(|l| coord(l, axis))
                .fold(f32::INFINITY, f32::min);
            let max = group
                .iter()
                .map(|l| coord(l, axis))
                .fold(f32::NEG_INFINITY, f32::max);
            ((coord(led, axis) - min) * extent as f32 / (max - min).max(0.001)).round() as u8
        };
        for (i, &led) in group.iter().enumerate() {
            let addr = &led["led"];
            let chip = chips
                .keys()
                .position(|k| k == &addr[0])
                .expect("unknown LED driver");
            let cs = index(&addr[1]);
            assert!((1..=16).contains(&cs));
            let sw: Vec<_> = addr[2].as_vec().unwrap().iter().map(index).collect();
            for &line in &sw {
                assert!(
                    (1..=12).contains(&line) && channels.insert((chip, cs, line)),
                    "invalid or reused LED channel {chip}/{cs}/{line}"
                )
            }
            let key = led["m"]
                .as_vec()
                .map(|m| index(&m[0]) * cols + index(&m[1]));
            let perimeter = if key.is_none() {
                i * 256 / group.len()
            } else {
                0
            };
            out += &format!(
                "keyboard_core::lighting::Led{{key:{key:?},chip:{chip},cs:{cs},sw:{sw:?},x:{},y:{},perimeter:{perimeter}}},",
                pixel(led, 0),
                pixel(led, 1)
            );
        }
    }
    out += "];";
    out
}

// AW20216S uses a common SW line with separate colour sinks. Keep its
// channel addressing independent of the CTRL's IS31FL3733 wiring.
fn aw20216s(board: &Yaml, layout: &Yaml, cols: usize) -> String {
    let chips = board["leds"]["chips"].as_hash().unwrap();
    let selects: Vec<_> = chips.values().map(string).collect();
    let mut channels = std::collections::BTreeSet::new();
    let mut count = 0;
    let mut entries = String::new();
    let keys = layout["keys"].as_hash().unwrap().values();
    let strip = layout["underglow"].as_vec().into_iter().flatten();
    for light in keys.chain(strip) {
        let wire = &light["led"];
        let key = light["m"]
            .as_vec()
            .map(|m| index(&m[0]) * cols + index(&m[1]));
        if wire.is_null() && key.is_some() {
            continue;
        }
        let chip = chips
            .keys()
            .position(|v| v == &wire[0])
            .expect("unknown AW20216S");
        let sw = index(&wire[1]);
        let cs: Vec<_> = wire[2].as_vec().unwrap().iter().map(index).collect();
        assert_eq!(cs.len(), 3);
        for &sink in &cs {
            assert!(
                (1..=12).contains(&sw)
                    && (1..=18).contains(&sink)
                    && channels.insert((selects[chip], sw, sink)),
                "invalid or reused AW20216S channel"
            );
        }
        let pixel = [index(&light["pixel"][0]), index(&light["pixel"][1])];
        assert!(pixel[0] <= 224 && pixel[1] <= 64);
        count += 1;
        entries += &format!(
            "aw20216s::Led{{key:{key:?},pixel:{pixel:?},chip:{chip},channels:aw20216s::Channels::new({sw},{cs:?})}},"
        );
    }
    format!(
        "pub const CHIP_SELECT:[&str;{}]={selects:?};pub const LEDS:[aw20216s::Led;{count}]=[{entries}];",
        selects.len()
    )
}
