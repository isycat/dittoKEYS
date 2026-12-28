//! Device-reported labels and facts. Only recognized IDs and matching field types
//! are editable. A keyboard cannot supply executable UI logic or change HID commands.
use isycat::{
    lighting::{EFFECTS, Rgb},
    typing::Timing,
};
use yaml_rust::{
    Yaml, YamlLoader,
    scanner::{Scanner, TokenType},
};
type Result<T> = std::result::Result<T, String>;

pub fn document(content: &str) -> Result<Yaml> {
    if content.len() > 64 * 1024 || content.trim_end().lines().last() != Some("...") {
        return Err("Use a YAML document up to 64 KiB ending with ...".into());
    }
    let mut depth = 0usize;
    for token in Scanner::new(content.chars()) {
        use TokenType::*;
        match token.1 {
            Alias(_) | Anchor(_) | Tag(..) => {
                return Err("Use plain YAML without aliases or tags.".into());
            }
            BlockSequenceStart | BlockMappingStart | FlowSequenceStart | FlowMappingStart => {
                depth += 1
            }
            BlockEnd | FlowSequenceEnd | FlowMappingEnd => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > 16 {
            return Err("Unexpected nesting in this document.".into());
        }
    }
    let mut docs = YamlLoader::load_from_str(content).map_err(|e| e.to_string())?;
    if docs.len() != 1 || docs[0].as_hash().is_none() {
        return Err("Expected one YAML mapping.".into());
    }
    Ok(docs.pop().unwrap())
}
fn label(node: &Yaml, field: &str) -> Result<String> {
    node.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 160 && !s.chars().any(char::is_control))
        .map(str::to_string)
        .ok_or_else(|| format!("Invalid keyboard description field {field}."))
}
fn optional(node: &Yaml, field: &str) -> Result<String> {
    if node.is_badvalue() {
        Ok(String::new())
    } else {
        label(node, field)
    }
}
fn usb_id(node: &Yaml) -> Result<u16> {
    node.as_i64()
        .and_then(|n| u16::try_from(n).ok())
        .ok_or_else(|| "Invalid USB identifier.".into())
}
#[derive(Debug)]
pub struct Setting {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub options: Vec<String>,
    pub when: String,
    pub live: bool,
    pub bounds: Bounds,
}
impl Setting {
    pub fn visible(&self, c: &isycat::Config) -> bool {
        let g = c.game;
        match self.when.as_str() {
            "" => true,
            "active" => g.active,
            "follow_num_lock" => g.follow,
            "f1_swap" => g.swap,
            "bypass" => g.bypass,
            "led" => g.led,
            "power_limit" => c.power_limit,
            _ => false,
        }
    }
}
#[derive(Debug, Default)]
pub struct Group {
    pub name: String,
    pub items: Vec<Setting>,
}
impl Group {
    fn parse(node: &Yaml) -> Result<Self> {
        if node.is_badvalue() {
            return Ok(Self::default());
        }
        let mut group = Self {
            name: label(&node["label"], "group label")?,
            items: Vec::new(),
        };
        let map = node["items"]
            .as_hash()
            .ok_or("Missing keyboard settings.")?;
        if map.len() > 64 {
            return Err("Too many settings in this group.".into());
        }
        for (key, v) in map {
            let id = label(key, "setting ID")?;
            let title = if v["label"].is_badvalue() {
                match id.as_str() {
                    "led_colour" => "Colour".into(),
                    "led_brightness" => "Brightness".into(),
                    _ => id.replace('_', " "),
                }
            } else {
                label(&v["label"], "setting label")?
            };
            let mut options = Vec::new();
            if let Some(choices) = v["options"].as_vec() {
                for opt in choices {
                    options.push(label(opt, "choice")?)
                }
            }
            group.items.push(Setting {
                id,
                label: title,
                kind: label(&v["type"], "setting type")?,
                options,
                when: optional(&v["show_if"], "visibility condition")?,
                live: v["live"].as_bool().unwrap_or(false),
                bounds: Bounds::parse(v, 0, 255, 1, 255, false),
            });
        }
        Ok(group)
    }
}
/// Device ranges may narrow the limits of the corresponding wire field.
#[derive(Debug, Clone, Copy)]
pub struct Bounds {
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub default: u32,
}
impl Bounds {
    fn parse(node: &Yaml, low: u32, high: u32, step: u32, fallback: u32, duration: bool) -> Self {
        let value = |id: &str, fallback: u32| {
            let v = &node[id];
            if duration {
                ms(v, fallback)
            } else {
                v.as_i64()
                    .and_then(|v| u32::try_from(v).ok())
                    .unwrap_or(fallback)
            }
        };
        let min = value("min", low).clamp(low, high);
        let max = value("max", high).clamp(low, high);
        let (min, max) = if min < max { (min, max) } else { (low, high) };
        let step = value("step", step).clamp(1, max - min);
        Self {
            min,
            max,
            step,
            default: value("default", fallback).clamp(min, max),
        }
    }
}
#[derive(Debug)]
pub struct Term {
    pub label: String,
    pub bounds: Bounds,
}
impl Term {
    fn parse(source: &Yaml, name: &str, min: u32, default: u32) -> Self {
        let setting = &source["term"]["setting"];
        Self {
            label: title_or(&setting["label"], name),
            bounds: Bounds::parse(setting, min, 2550, 10, default, true),
        }
    }
}
#[derive(Debug)]
pub struct Behaviour {
    pub dance: Term,
    pub hold: Term,
    pub tap_label: String,
    pub hold_label: String,
    pub interrupt_hold: bool,
    pub hide: bool,
    pub add_first: bool,
    pub groups: u32,
    pub rules: Vec<String>,
}
impl Behaviour {
    fn parse(personal: &Yaml) -> Result<Self> {
        let hold = &personal["tap_hold"];
        let remaps = &personal["remaps"];
        let mut groups = 0;
        let mut rules = Vec::new();
        if let Some(items) = remaps["groups"].as_hash() {
            if items.len() > 32 {
                return Err("Too many remap groups for this keyboard.".into());
            }
            for (i, item) in items.values().enumerate() {
                if item["setting"]["default"].as_bool() == Some(true) {
                    groups |= 1 << i;
                }
                let mut summary = Vec::new();
                for rule in item["rules"].as_vec().into_iter().flatten().take(32) {
                    let mods = |field: &str| {
                        let node = &rule[field];
                        node.as_vec()
                            .map(|list| {
                                list.iter()
                                    .filter_map(|m| label(m, field).ok())
                                    .take(8)
                                    .collect::<Vec<_>>()
                                    .join("+")
                            })
                            .unwrap_or_else(|| title_or(node, ""))
                    };
                    let need = mods("need");
                    let forbidden = mods("forbid");
                    let removed = mods("remove");
                    let key = label(&rule["on"], "remap key")?;
                    let send = label(&rule["send"], "remap output")?;
                    let mut chord = need
                        .split('+')
                        .filter(|m| !m.is_empty() && !removed.split('+').any(|r| r == *m))
                        .collect::<Vec<_>>();
                    chord.push(&send);
                    let input = if need.is_empty() {
                        key
                    } else {
                        format!("{need}+{key}")
                    };
                    let except = if forbidden.is_empty() {
                        String::new()
                    } else {
                        format!("   ·   without {}", forbidden.replace('+', " or "))
                    };
                    summary.push(format!("{input} → {}{except}", chord.join("+")));
                }
                rules.push(summary.join("\n"));
            }
        }
        let s = isycat::SETTINGS;
        Ok(Self {
            dance: Term::parse(
                &personal["tap_dance"]["pause"],
                "Double tap",
                100,
                s.dance_ms,
            ),
            hold: Term::parse(hold, "Hold after", 50, s.hold_ms),
            tap_label: title_or(&hold["slot"]["tap"]["setting"]["label"], "Tap {n}"),
            hold_label: title_or(&hold["slot"]["hold"]["setting"]["label"], "Hold {n}"),
            interrupt_hold: hold["hold_when_other_key_pressed"]
                .as_bool()
                .unwrap_or(s.interrupt_hold),
            hide: remaps["hide_until_released"].as_bool().unwrap_or(s.hide),
            add_first: remaps["add_before_remove"].as_bool().unwrap_or(s.add_first),
            groups,
            rules,
        })
    }
}
#[derive(Debug)]
pub struct Defaults {
    pub timing: Timing,
    pub methods: Vec<String>,
    pub hsv: Rgb,
    pub speed: u8,
    pub fps: u8,
    pub effect: u8,
    pub under_name: String,
    pub under: u8,
    pub under_hsv: Rgb,
    pub under_choices: Vec<u8>,
    pub locks: [Lock; 2],
    pub game_key: Option<usize>,
    pub game_colour: Rgb,
    pub paint_label: String,
    pub palette: [Rgb; 15],
}
#[derive(Debug)]
pub struct Lock {
    pub key: Option<usize>,
    pub label: String,
    pub colour: Rgb,
    pub personal: bool,
    pub enabled: bool,
}
fn byte(v: &Yaml, fallback: u8) -> u8 {
    v.as_i64()
        .and_then(|n| n.try_into().ok())
        .unwrap_or(fallback)
}
fn hsv(colour: &Yaml, brightness: &Yaml, base: Rgb) -> Rgb {
    [
        byte(&colour["h"], base[0]),
        byte(&colour["s"], base[1]),
        byte(brightness, byte(&colour["v"], base[2])),
    ]
}
fn ms(v: &Yaml, fallback: u32) -> u32 {
    v.as_str()
        .and_then(|s| s.strip_suffix("ms"))
        .and_then(|s| s.parse::<u16>().ok())
        .map(u32::from)
        .unwrap_or(fallback)
}
fn key(id: &str) -> Option<usize> {
    isycat::KEYS.iter().find(|k| k.id == id).map(|p| p.index)
}
fn title_or(v: &Yaml, fallback: &str) -> String {
    label(v, "setting").unwrap_or_else(|_| fallback.to_string())
}
pub const UNDER: [(&str, &str); 5] = [
    ("same_as_keys", "Follow keys"),
    ("own_colour", "Own colour"),
    ("own_colour_breathing", "Breathing"),
    ("rainbow", "Rainbow"),
    ("off", "Off"),
];
fn under(v: &Yaml) -> Option<u8> {
    UNDER
        .iter()
        .position(|&(id, _)| v.as_str() == Some(id))
        .map(|n| n as u8)
}
impl Defaults {
    fn parse(board: &Yaml, personal: &Yaml, leds: &Yaml) -> Self {
        let text = &personal["type_text"];
        let host = title_or(&text["host"], "windows");
        let params = &text["windows"];
        let methods = params["methods"]
            .as_vec()
            .into_iter()
            .flatten()
            .filter_map(|m| label(m, "method").ok())
            .take(8)
            .collect();
        let timing = Timing {
            host: match host.as_str() {
                "linux" => isycat::typing::Host::Linux,
                "macos" => isycat::typing::Host::Mac,
                "windows" => isycat::typing::Host::Windows,
                _ => isycat::TIMING.host,
            },
            key_ms: ms(&params["key_delay"], isycat::TIMING.key_ms),
            confirm_ms: ms(
                &params["num_lock"]["confirm_with_host"],
                isycat::TIMING.confirm_ms,
            ),
            restore_ms: ms(
                &params["num_lock"]["restore_after"],
                isycat::TIMING.restore_ms,
            ),
        };
        let light = &board["lighting"];
        let defaults = &light["defaults"];
        let options = &personal["lighting"];
        let overrides = &options["defaults"];
        let setting = |id: &str| {
            if overrides[id].is_badvalue() {
                &defaults[id]
            } else {
                &overrides[id]
            }
        };
        let base = isycat::lighting::Light::default();
        let effect = match setting("effect").as_str() {
            Some("cycle_left_right") => 3,
            Some(name) => EFFECTS
                .iter()
                .position(|s| s.eq_ignore_ascii_case(name))
                .map_or(base.effect, |i| i as u8),
            None => base.effect,
        };
        let underglow = &options["underglow"];
        let choices = &underglow["setting"];
        let paint = &options["paint"];
        let mut palette = isycat::PALETTE;
        if let Some(colours) = paint["palette"]["defaults"].as_vec() {
            for (p, value) in palette.iter_mut().zip(colours) {
                if let Some(channels) = value.as_vec() {
                    for (ch, v) in p.iter_mut().zip(channels) {
                        *ch = byte(v, *ch)
                    }
                }
            }
        }
        let locks = ["caps_lock", "scroll_lock"].map(|id| {
            let indicator = &light["indicators"][id];
            let setting = &indicator["setting"];
            let items = &setting["items"];
            let default_colour = hsv(
                &items["colour"]["default"],
                &items["brightness"]["default"],
                [0, 0, 255],
            );
            let custom = &options["indicators"][id]["defaults"];
            Lock {
                label: title_or(&setting["label"], id),
                personal: !custom.is_badvalue(),
                enabled: custom["enabled"]
                    .as_bool()
                    .or_else(|| items["enabled"]["default"].as_bool())
                    .unwrap_or(false),
                key: indicator["led"].as_str().and_then(key),
                colour: hsv(&custom["colour"], &custom["brightness"], default_colour),
            }
        });
        let game = &personal["custom"]["settings"]["game"]["items"];
        Self {
            methods,
            timing,
            effect,
            speed: byte(setting("speed"), base.speed),
            fps: byte(&leds["fps"], isycat::board::LED_FPS).clamp(10, 100),
            hsv: hsv(setting("color"), setting("brightness"), base.hsv),
            under_name: title_or(&choices["label"], "Underglow"),
            under: under(&choices["default"]).unwrap_or(base.under),
            under_choices: choices["options"]
                .as_vec()
                .into_iter()
                .flatten()
                .filter_map(under)
                .take(UNDER.len())
                .collect(),
            under_hsv: hsv(
                &underglow["colour"]["setting"]["default"],
                &underglow["brightness"]["setting"]["default"],
                base.under_hsv,
            ),
            locks,
            game_key: key("f1"),
            game_colour: hsv(
                &game["led_colour"]["default"],
                &game["led_brightness"]["default"],
                [0, 0, 255],
            ),
            paint_label: title_or(&paint["show"]["setting"]["label"], "Show painted colours"),
            palette,
        }
    }
}
#[derive(Debug)]
pub struct CustomKey {
    pub code: u16,
    pub board: bool,
    pub title: String,
    pub help: String,
}
fn custom_keys(map: &Yaml, features: &Yaml, personal: &Yaml) -> Result<Vec<CustomKey>> {
    let mut keys = Vec::new();
    for (slot, entry) in map["custom_keycodes"]
        .as_vec()
        .into_iter()
        .flatten()
        .take(16)
        .enumerate()
    {
        let Some(name) = entry.as_str() else { continue };
        let (source, board) = if let Some(id) = name
            .strip_prefix("Custom(")
            .and_then(|v| v.strip_suffix(')'))
        {
            let custom = &personal["custom"]["keys"][id];
            if custom.is_badvalue() {
                (&features["custom"]["keys"][id], true)
            } else {
                (custom, false)
            }
        } else if let Some(id) = name
            .strip_prefix("TapDance(")
            .and_then(|v| v.strip_suffix(')'))
        {
            (&personal["tap_dance"][id], false)
        } else {
            continue;
        };
        if source.is_badvalue() {
            continue;
        }
        keys.push(CustomKey {
            code: 0x7e00 + slot as u16,
            board,
            title: label(&source["label"], "custom key label")?,
            help: optional(&source["help"], "custom key help")?,
        });
    }
    Ok(keys)
}
#[derive(Debug)]
pub struct Device {
    // Keep the declarative inputs available to the offline editor. Unknown
    // custom groups can be edited locally without inventing HID commands.
    pub sources: [String; 5],
    pub custom_keys: Vec<CustomKey>,
    pub behaviour: Behaviour,
    pub defaults: Defaults,
    pub id: String,
    pub name: String,
    pub chip: String,
    pub bootloader: String,
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub manufacturer: String,
    pub release: String,
    pub leds: String,
    pub hub: String,
    pub keys: usize,
    pub rows: usize,
    pub cols: usize,
    pub led_count: usize,
    pub layer_count: usize,
    pub game: Group,
    pub usb: Group,
    pub remaps: Vec<String>,
    pub remap_names: Vec<String>,
}
impl Device {
    /// Settings bits are positional within one firmware build. Cross-device
    /// edits must use the YAML keys, never display labels or old bit indices.
    pub fn translate_groups(
        &self,
        source: &[String],
        mask: u32,
        mut destination: u32,
    ) -> Result<u32> {
        for names in [source, self.remap_names.as_slice()] {
            if names.len() > 32
                || names
                    .iter()
                    .enumerate()
                    .any(|(i, name)| name.is_empty() || names[..i].contains(name))
            {
                return Err(
                    "The remap names are missing, ambiguous or exceed the 32-switch limit.".into(),
                );
            }
        }
        if source.len() < 32 && mask >> source.len() != 0 {
            return Err("The editor has remap switches without a name. Keep the current profile until the original keyboard description is available.".into());
        }
        for (old, name) in source.iter().enumerate() {
            let index = self
                .remap_names
                .iter()
                .position(|key| key == name)
                .ok_or_else(|| format!("The target firmware has no remap group named ‘{name}’."))?;
            destination = (destination & !(1 << index)) | (((mask >> old) & 1) << index);
        }
        Ok(destination)
    }
    pub fn custom_key(&self, code: u16) -> Option<&CustomKey> {
        self.custom_keys.iter().find(|k| k.code == code)
    }
    pub fn offline() -> &'static Self {
        static BUILT_IN: std::sync::OnceLock<Device> = std::sync::OnceLock::new();
        BUILT_IN.get_or_init(|| {
            let docs = std::array::from_fn(|i| isycat::descriptor(i as u8).unwrap().to_string());
            Self::parse(&docs).expect("bundled keyboard description")
        })
    }
    pub fn parse(documents: &[String; 5]) -> Result<Self> {
        let board = document(&documents[0])?;
        let layout = document(&documents[1])?;
        let map = document(&documents[2])?;
        let features = document(&documents[3])?;
        let personal = document(&documents[4])?;
        let rows = board["matrix"]["strobe"]
            .as_vec()
            .ok_or("Missing matrix rows.")?
            .len();
        let cols = board["matrix"]["read"]
            .as_vec()
            .ok_or("Missing matrix columns.")?
            .len();
        let keys = layout["keys"].as_hash().ok_or("Missing physical keys.")?;
        let layer_count = map["layers"]
            .as_hash()
            .ok_or("Missing keymap layers.")?
            .len();
        // This client edits a fixed-size wire snapshot. Recheck the documents even
        // after the handshake so a stale description cannot label another layout.
        if rows != isycat::ROWS
            || cols != isycat::COLS
            || keys.len() != isycat::KEYS.len()
            || layer_count != isycat::DEFAULT.layers.len()
            || isycat::protocol::digest(documents[1].as_bytes()) != isycat::protocol::LAYOUT_ID
        {
            return Err("The reported layout or layer count differs from this editor.".into());
        }
        let led_count = keys.values().filter(|k| !k["led"].is_badvalue()).count()
            + layout["underglow"].as_vec().map_or(0, Vec::len);
        let mut remaps = Vec::new();
        let mut remap_names = Vec::new();
        if let Some(rules) = personal["remaps"]["groups"].as_hash() {
            for (name, g) in rules {
                remap_names.push(label(name, "remap name")?);
                remaps.push(label(&g["setting"]["label"], "remap label")?)
            }
        }
        let usb = &board["usb"];
        Ok(Self {
            sources: documents.clone(),
            custom_keys: custom_keys(&map, &features, &personal)?,
            behaviour: Behaviour::parse(&personal)?,
            defaults: Defaults::parse(&features, &personal, &board["leds"]),
            id: label(&board["id"], "board ID")?,
            name: label(&board["name"], "name")?,
            chip: label(&board["chip"], "chip")?,
            bootloader: optional(&board["bootloader"], "bootloader")?,
            product: label(&usb["product"], "product")?,
            manufacturer: label(&usb["manufacturer"], "manufacturer")?,
            vid: usb_id(&usb["vid"])?,
            pid: usb_id(&usb["pid"])?,
            release: optional(&usb["release"], "USB release")?,
            leds: optional(&board["leds"]["driver"], "LED driver")?,
            hub: optional(&board["extras"]["hub"]["driver"], "USB hub")?,
            keys: keys.len(),
            rows,
            cols,
            led_count,
            layer_count,
            usb: Group::parse(&features["custom"]["settings"]["usb"])?,
            game: Group::parse(&personal["custom"]["settings"]["game"])?,
            remaps,
            remap_names,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn docs() -> [String; 5] {
        std::array::from_fn(|i| isycat::descriptor(i as u8).unwrap().to_string())
    }
    #[test]
    fn personal_lighting_matches_the_firmware() {
        let d = Device::parse(&docs()).unwrap();
        let config = isycat::Config::default();
        assert_eq!(d.defaults.effect, 0);
        assert_eq!(d.defaults.speed, 0);
        assert_eq!(d.defaults.hsv, [251, 251, 0]);
        assert_eq!(d.defaults.game_colour, [147, 221, 255]);
        assert_eq!(d.defaults.effect, config.light.effect);
        assert_eq!(d.defaults.speed, config.light.speed);
        assert_eq!(d.defaults.hsv, config.light.hsv);
        assert_eq!(Some(d.defaults.game_colour), config.light.game);
        assert_eq!(config.paint_slots[key("esc").unwrap()], 1);
    }
    #[test]
    fn unset_lighting_defaults_inherit_board_values() {
        let board = document("lighting:\n  defaults: { effect: cycle_left_right, speed: 17, color: { h: 12, s: 34 }, brightness: 56 }\n...").unwrap();
        let empty = document("{}\n...").unwrap();
        let stock = Defaults::parse(&board, &empty, &empty);
        assert_eq!(stock.effect, 3);
        assert_eq!(stock.speed, 17);
        assert_eq!(stock.hsv, [12, 34, 56]);

        let personal = document("lighting:\n  defaults: { brightness: 0 }\n...").unwrap();
        let partial = Defaults::parse(&board, &personal, &empty);
        assert_eq!(partial.effect, 3);
        assert_eq!(partial.speed, 17);
        assert_eq!(partial.hsv, [12, 34, 0]);
    }
    #[test]
    fn defaults_come_from_both_feature_documents() {
        let mut docs = docs();
        docs[0] = docs[0].replace(&format!("fps: {}", isycat::board::LED_FPS), "fps: 55");
        docs[4] = docs[4]
            .replace("key_delay: 5ms", "key_delay: 12ms")
            .replace("170, s: 255", "42, s: 255");
        let d = Device::parse(&docs).unwrap();
        assert_eq!(d.defaults.fps, 55);
        assert_eq!(d.defaults.timing.key_ms, 12);
        assert_eq!(d.defaults.under_hsv, [42, 255, 128]);
        assert_eq!(d.defaults.locks[1].key, key("scrl"));
        assert_eq!(d.defaults.locks[1].colour, [0, 255, 255]);
        assert_eq!(d.defaults.palette, isycat::PALETTE);
    }
    #[test]
    fn reported_behaviour_drives_ranges_and_rules() {
        let mut d = docs();
        d[4] = d[4]
            .replace("min: 50ms", "min: 75ms")
            .replace("Hold after", "Threshold")
            .replace("step: 10ms", "step: 25ms")
            .replace("send: Ctrl+Left", "send: Ctrl+Enter");
        let d = Device::parse(&d).unwrap();
        assert_eq!(d.behaviour.hold.label, "Threshold");
        assert_eq!(d.behaviour.hold.bounds.min, 75);
        assert_eq!(d.behaviour.hold.bounds.step, 25);
        assert_eq!(d.behaviour.groups, isycat::SETTINGS.groups);
        assert!(d.behaviour.rules.iter().any(|r| r.contains("Ctrl+Enter")));
        assert!(
            d.behaviour
                .rules
                .iter()
                .any(|r| r.contains("Ctrl+Alt+Left → Ctrl+Shift+Tab"))
        );
    }
    #[test]
    fn remap_switches_follow_keys_and_preserve_new_destination_values() {
        let mut target = Device::parse(&docs()).unwrap();
        target.remap_names = vec![
            "new".into(),
            "third".into(),
            "first".into(),
            "second".into(),
        ];
        let old = ["first".into(), "second".into(), "third".into()];
        assert_eq!(
            target.translate_groups(&old, 0b101, 0b1001).unwrap(),
            0b0111
        );
        assert_eq!(
            target.translate_groups(&old, 0b010, 0b0110).unwrap(),
            0b1000
        );
        assert!(target.translate_groups(&old, 0b1000, 0).is_err());
        assert!(target.translate_groups(&["unknown".into()], 0, 0).is_err());
        assert!(
            target
                .translate_groups(&["first".into(), "first".into()], 0, 0)
                .is_err()
        );
        target.remap_names.push("first".into());
        assert!(target.translate_groups(&old, 0, 0).is_err());
    }
    #[test]
    fn reported_identity_and_controls() {
        let mut d = docs();
        d[0] = d[0].replace("name: Drop CTRL", "name: Test keyboard");
        d[4] = d[4].replace("Game mode on", "Playing");
        let device = Device::parse(&d).unwrap();
        assert_eq!(device.name, "Test keyboard");
        assert_eq!(device.led_count, 119);
        assert!(device.custom_key(0x7e00).unwrap().board);
        assert!(device.custom_key(0x7e01).unwrap().help.contains("weak USB"));
        assert!(device.custom_key(0x7e09).is_none());
        assert!(!device.custom_key(0x7e0e).unwrap().board);
        assert_eq!(device.custom_key(0x7e07).unwrap().title, "Play / Next");
        assert_eq!((device.vid, device.pid), (0x04d8, 0xeed2));
        assert_eq!(device.usb.items[0].options, ["auto", "always_on"]);
        assert!(
            device
                .game
                .items
                .iter()
                .any(|v| v.id == "active" && v.label == "Playing" && v.live)
        );
        assert_eq!(device.remaps, isycat::GROUP_LABELS);
    }
    #[test]
    fn reject_stale_layout_and_unsafe_yaml() {
        let mut d = docs();
        d[1] = d[1].replace("esc:", "other:");
        assert!(Device::parse(&d).is_err());
        assert!(document("---\nx: &x [yes]\ny: *x\n...\n").is_err());
        assert!(document("a: 1\n...\n---\nb: 2\n...\n").is_err());
        assert!(document(&format!("x: {}1{}\n...\n", "[".repeat(32), "]".repeat(32))).is_err());
    }
}
