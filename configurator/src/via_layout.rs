//! Import the binding matrix of an exported VIA layout. A product definition
//! is a different file and never provides authoritative key bindings.
use isycat::Config;
use serde_json::Value;

const LEGACY: [usize; 4] = [0, 2, 3, 4];
const NATIVE: [usize; 5] = [0, 1, 2, 3, 4];

fn nested<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    s.strip_prefix(name)?.strip_prefix('(')?.strip_suffix(')')
}

fn key(s: &str, layers: &[usize]) -> Option<u16> {
    if s.len() > 96 {
        return None;
    }
    if let Some(basic) = s.strip_prefix("KC_") {
        for (start, list) in [
            (0, "NO TRNS"),
            (
                4,
                "A B C D E F G H I J K L M N O P Q R S T U V W X Y Z 1 2 3 4 5 6 7 8 9 0 ENT ESC BSPC TAB SPC MINS EQL LBRC RBRC BSLS NUHS SCLN QUOT GRV COMM DOT SLSH CAPS F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 PSCR SLCK PAUS INS HOME PGUP DEL END PGDN RGHT LEFT DOWN UP NUM PSLS PAST PMNS PPLS PENT P1 P2 P3 P4 P5 P6 P7 P8 P9 P0 PDOT NUBS APP",
            ),
            (0x67, "PEQL F13 F14 F15 F16 F17 F18 F19 F20 F21 F22 F23 F24"),
            (0xa8, "MUTE VOLU VOLD MNXT MPRV MSTP MPLY"),
            (0xe0, "LCTL LSFT LALT LGUI RCTL RSFT RALT RGUI"),
        ] {
            if let Some(i) = list.split_ascii_whitespace().position(|v| v == basic) {
                return Some(start + i as u16);
            }
        }
    }
    if let Some(i) =
        "RGB_TOG RGB_MOD RGB_RMOD RGB_HUI RGB_HUD RGB_SAI RGB_SAD RGB_VAI RGB_VAD RGB_SPI RGB_SPD"
            .split_ascii_whitespace()
            .position(|v| s == v)
    {
        return Some(0x7820 + i as u16);
    }
    for (name, code) in [("MO", 0x5220), ("TG", 0x5260), ("TO", 0x5200)] {
        if let Some(index) = nested(s, name) {
            let mapped = *layers.get(index.parse::<usize>().ok()?)?;
            return (mapped != 0 || name == "TO").then_some(code + mapped as u16);
        }
    }
    if let Some(slot) = nested(s, "CUSTOM") {
        return match slot.parse::<u16>().ok()? {
            8 if layers == LEGACY => Some(0x5221),
            n @ (0..=2 | 6..=8 | 10..=14) => Some(0x7e00 + n),
            n @ 16..=31 if layers == NATIVE => Some(0x7e00 + n),
            _ => None,
        };
    }
    if let Some(slot) = nested(s, "MACRO") {
        let n = slot.parse::<u16>().ok()?;
        return (n < 8).then(|| 0x7700 + n);
    }
    for (name, mods) in [
        ("C", 1),
        ("S", 2),
        ("A", 4),
        ("G", 8),
        ("LCTL", 1),
        ("LSFT", 2),
        ("LALT", 4),
        ("LGUI", 8),
        ("RCTL", 17),
        ("RSFT", 18),
        ("RALT", 20),
        ("RGUI", 24),
    ] {
        if let Some(inner) = nested(s, name) {
            let code = key(inner, layers)?;
            if code >= 0x2000 || (code > 255 && ((code >> 8) ^ mods) & 16 != 0) {
                return None;
            }
            return Some((mods << 8) | code);
        }
    }
    match s {
        "MAGIC_TOGGLE_NKRO" => Some(0x7013),
        "QK_BOOT" | "RESET" => Some(0x7c00),
        _ => None,
    }
}

pub fn import(content: &str, current: &Config) -> Result<Config, String> {
    if content.len() > 65536 {
        return Err("VIA layout exceeds 64 KiB.".into());
    }
    let doc: Value =
        serde_json::from_str(content).map_err(|e| format!("Invalid VIA layout. {e}"))?;
    let id = (u64::from(isycat::board::VID) << 16) | u64::from(isycat::board::PID);
    if doc["vendorProductId"].as_u64() != Some(id) {
        return Err("Choose a Drop CTRL v1 VIA layout backup.".into());
    }
    let matrix = doc["layers"].as_array().ok_or("Missing VIA layer data.")?;
    let layers: &[usize] = match matrix.len() {
        4 => &LEGACY,
        5 => &NATIVE,
        _ => return Err("Expected four v12 layers or five dittoKEYS layers.".into()),
    };
    let mut result = current.clone();
    for (i, layer) in matrix.iter().enumerate() {
        let bindings = &mut result.map.keys[layers[i]];
        let values = layer
            .as_array()
            .filter(|v| v.len() == bindings.len())
            .ok_or_else(|| format!("Layer {i} must have 88 matrix entries."))?;
        for (index, (binding, value)) in bindings.iter_mut().zip(values).enumerate() {
            let name = value.as_str().ok_or("Invalid VIA key name.")?;
            let code = key(name, layers).ok_or_else(|| {
                format!(
                    "Unsupported VIA binding at layer {i}, row {}, column {}.",
                    index / isycat::COLS,
                    index % isycat::COLS
                )
            })?;
            *binding = isycat::binding(code);
        }
    }
    Ok(result)
}

#[cfg(test)]
pub fn test_layout() -> String {
    serde_json::json!({"vendorProductId":0x04d8_eed2u32,"layers":vec![vec!["KC_NO";88];4]})
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_layer_translation() {
        let original = Config::default();
        let mut d: Value = serde_json::from_str(&test_layout()).unwrap();
        d["layers"][0][25] = "CUSTOM(8)".into();
        d["layers"][0][26] = "MO(1)".into();
        d["layers"][1][27] = "C(KC_P5)".into();
        let got = import(&d.to_string(), &original).unwrap();
        assert_eq!(got.map.keys[1], original.map.keys[1]);
        assert_eq!(got.map.keys[0][25].code, 0x5221);
        assert_eq!(got.map.keys[0][26].code, 0x5222);
        assert_eq!(got.map.keys[2][27].code, 0x15d);
        assert_eq!(key("MO(1)", &NATIVE), Some(0x5221));
        assert_eq!(key("CUSTOM(16)", &NATIVE), Some(0x7e10));
        assert_eq!(key("C(KC_TRNS)", &LEGACY), Some(0x101));
        assert_eq!(key("KC_F24", &LEGACY), Some(0x73));
        assert_eq!(key("C(RALT(KC_A))", &LEGACY), None);
        for bad in ["MO(4)", "CUSTOM(9)", "KC_UNKNOWN", "MACRO(8)"] {
            d["layers"][3][87] = bad.into();
            assert!(import(&d.to_string(), &original).is_err());
        }
    }
    #[test]
    fn reject_other_devices_and_incomplete_matrices() {
        let c = Config::default();
        let mut d: Value = serde_json::from_str(&test_layout()).unwrap();
        d["vendorProductId"] = 123.into();
        assert!(import(&d.to_string(), &c).is_err());
        d["vendorProductId"] = 0x04d8_eed2u32.into();
        d["layers"][2].as_array_mut().unwrap().pop();
        assert!(import(&d.to_string(), &c).is_err());
        assert!(import(&" ".repeat(65537), &c).is_err());
    }

    #[test]
    #[ignore = "requires the owner's private exported VIA layout"]
    fn owner_layout() {
        let backup =
            std::fs::read_to_string(std::env::var_os("DITTOKEYS_VIA_BACKUP").unwrap()).unwrap();
        let c = import(&backup, &Config::default()).unwrap();
        let changes: Vec<_> = LEGACY
            .iter()
            .flat_map(|&layer| {
                c.map.keys[layer]
                    .iter()
                    .zip(isycat::DEFAULT.keys[layer])
                    .enumerate()
                    .filter_map(move |(i, (a, b))| {
                        (a.code != b.code).then_some((layer, i, a.code, b.code))
                    })
            })
            .collect();
        assert_eq!(changes, [(2, 0, 1, 0x7c00)]);
        let mut saved = Config::default();
        saved.map.keys[2][0] = isycat::binding(1);
        assert_eq!(c, saved);
        let yaml = crate::profiles::export(&c);
        assert_eq!(crate::profiles::import(&yaml).unwrap(), c);
        if let Some(path) = std::env::var_os("DITTOKEYS_PROFILE_EXPORT") {
            std::fs::write(path, yaml).unwrap();
        }
        assert_eq!(
            Config::decode(&c.encode().unwrap()).unwrap().encode(),
            c.encode()
        );
    }
}
