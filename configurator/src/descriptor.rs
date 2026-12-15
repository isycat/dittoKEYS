//! Device-reported labels and facts. Only recognized IDs and matching field types
//! are editable. A keyboard cannot supply executable UI logic or change HID commands.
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
                id.replace('_', " ")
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
            });
        }
        Ok(group)
    }
}
#[derive(Debug)]
pub struct Device {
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
}
impl Device {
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
        if let Some(rules) = personal["remaps"]["groups"].as_hash() {
            for g in rules.values() {
                remaps.push(label(&g["setting"]["label"], "remap label")?)
            }
        }
        let usb = &board["usb"];
        Ok(Self {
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
    fn reported_identity_and_controls() {
        let mut d = docs();
        d[0] = d[0].replace("name: Drop CTRL", "name: Test keyboard");
        d[4] = d[4].replace("Game mode on", "Playing");
        let device = Device::parse(&d).unwrap();
        assert_eq!(device.name, "Test keyboard");
        assert_eq!(device.led_count, 119);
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
