//! Checked physical wiring shared by both panel revisions.
use std::{collections::BTreeSet, fmt::Write};
use yaml_rust::{Yaml, YamlLoader};

fn doc(source: &str) -> Result<Yaml, String> {
    if source.trim_end().lines().last() != Some("...") {
        return Err("expected YAML ending".into());
    }
    let mut docs = YamlLoader::load_from_str(source).map_err(|e| e.to_string())?;
    if docs.len() != 1 {
        return Err("expected one document".into());
    }
    Ok(docs.pop().unwrap())
}

fn units(value: &Yaml) -> Result<f64, String> {
    value
        .as_f64()
        .or_else(|| value.as_i64().map(|n| n as f64))
        .filter(|n| n.is_finite() && *n >= 0.0)
        .ok_or("invalid key geometry".into())
}

pub fn generate(board: &str, layout: &str) -> Result<String, String> {
    let b = doc(board)?;
    let layout = doc(layout)?;
    let mut out = String::new();
    if b["flash"]["bus"].as_str() != Some("spi1") || b["flash"]["cs"].as_str() != Some("A13") {
        return Err("AK820 Pro external flash requires SPI1 and A13".into());
    }
    let debounce = b["matrix"]["debounce"]["time"]
        .as_str()
        .and_then(|s| s.strip_suffix("ms"))
        .and_then(|n| n.parse::<u16>().ok())
        .ok_or("expected debounce time in milliseconds")?;
    writeln!(out, "pub const DEBOUNCE_MS:u32={debounce};").unwrap();
    if b["radio"]["bus"].as_str() != Some("uart2")
        || b["radio"]["driver"].as_str() != Some("ch582f")
        || b["buses"]["uart2"]["baud"].as_i64() != Some(115200)
        || b["matrix"]["diodes"].as_str() != Some("col_to_row")
        || b["matrix"]["unselected"].as_str() != Some("high")
    {
        return Err("unsupported UART or matrix configuration".into());
    }
    // The corresponding SN32 PFPA fields select specific pads.
    for (bus, field, pad) in [
        ("uart2", "tx", "B7"),
        ("uart2", "rx", "B6"),
        ("spi0", "sck", "D0"),
        ("spi0", "mosi", "D2"),
        ("spi1", "sck", "A12"),
        ("spi1", "mosi", "B11"),
        ("spi1", "miso", "B10"),
    ] {
        if b["buses"][bus][field].as_str() != Some(pad) {
            return Err(format!("expected {bus}.{field} on {pad}"));
        }
    }
    let mut used = BTreeSet::new();
    let mut pin = |v: &Yaml| -> Result<String, String> {
        let name = v.as_str().ok_or("missing pin")?;
        let (port, n) = name.split_at_checked(1).ok_or("invalid pin")?;
        let n = n.parse::<u8>().map_err(|_| format!("invalid pin {name}"))?;
        if !matches!(port, "A" | "B" | "C" | "D")
            || n > 19
            || name != format!("{port}{n}")
            || !used.insert(name.to_owned())
        {
            return Err(format!("invalid or repeated pin {name}"));
        }
        Ok(format!("Pin{{port:b'{port}', bit:{n}}}"))
    };
    for (field, size) in [("strobe", 6), ("read", 15)] {
        let pins = b["matrix"][field].as_vec().ok_or("missing pins")?;
        if pins.len() != size {
            return Err(format!("wrong {field} count"));
        }
        if field == "read"
            && pins.iter().any(|p| {
                !matches!(
                    p.as_str().and_then(|s| s.as_bytes().first()),
                    Some(b'A' | b'C')
                )
            })
        {
            return Err("matrix read port must be A or C".into());
        }
        let pins = pins.iter().map(&mut pin).collect::<Result<Vec<_>, _>>()?;
        writeln!(
            out,
            "pub const {}:[Pin;{size}]=[{}];",
            field.to_uppercase(),
            pins.join(",")
        )
        .unwrap();
    }
    if b["leds"]["columns"].as_str() != Some("matrix.read") {
        return Err("RGB columns must share matrix.read".into());
    }
    let groups = b["leds"]["rows"].as_vec().ok_or("missing LEDs")?;
    if groups.len() != 6 {
        return Err("expected six RGB rows".into());
    }
    out.push_str("pub const LED_ROWS:[[Pin;3];6]=[");
    for group in groups {
        let pins = group.as_vec().ok_or("missing RGB pins")?;
        if pins.len() != 3 {
            return Err("expected R, B, G pins".into());
        }
        let pins = pins.iter().map(&mut pin).collect::<Result<Vec<_>, _>>()?;
        write!(out, "[{}],", pins.join(",")).unwrap();
    }
    out.push_str("];");
    for (group, fields) in [
        ("encoder", &["a", "b"][..]),
        ("switches", &["windows", "bluetooth", "dongle"]),
        ("indicators", &["caps_lock", "windows_lock", "charging"]),
        ("charge", &["charging", "standby"]),
        ("lcd", &["cs", "dc", "reset", "backlight"]),
        ("flash", &["cs"]),
        ("spi0", &["sck", "mosi"]),
        ("spi1", &["sck", "mosi", "miso"]),
        ("uart2", &["tx", "rx"]),
        ("rtc", &["scl", "sda"]),
    ] {
        let group_yaml = if matches!(group, "spi0" | "spi1" | "rtc" | "uart2") {
            &b["buses"][group]
        } else {
            &b[group]
        };
        for &field in fields {
            let item = &group_yaml[field];
            let encoded = pin(item)?;
            if matches!(group, "switches" | "charge") && !item.as_str().unwrap().starts_with('B') {
                return Err("panel inputs must be sampled on port B".into());
            }
            writeln!(
                out,
                "pub const {}_{}:Pin={encoded};",
                group.to_uppercase(),
                field.to_uppercase()
            )
            .unwrap();
        }
    }
    let lcd = &b["lcd"];
    for (field, pair) in [("size", [128, 128]), ("offset", [1, 2])] {
        if lcd[field].as_vec().map(Vec::as_slice) != Some(&pair.map(Yaml::Integer)[..]) {
            return Err(format!("unsupported LCD {field}"));
        }
        writeln!(
            out,
            "pub const LCD_{}:[u8;2]={pair:?};",
            field.to_uppercase()
        )
        .unwrap();
    }
    if lcd["bus"].as_str() != Some("spi0")
        || lcd["driver"].as_str() != Some("gc9107")
        || lcd["variants"].as_hash().map(|m| m.len()) != Some(2)
    {
        return Err("expected two GC9107 variants on SPI0".into());
    }
    for (v, expected, invert) in [("v1", 0xa8, false), ("v2", 0x68, true)] {
        let panel = &lcd["variants"][v];
        if panel["madctl"].as_i64() != Some(expected)
            || panel["inversion"].as_bool() != Some(invert)
            || panel.as_hash().map(|m| m.len()) != Some(2)
        {
            return Err(format!("invalid LCD settings for {v}"));
        }
        writeln!(
            out,
            "pub const LCD_{}:Lcd=Lcd{{madctl:{expected}, inversion:{invert}}};",
            v.to_uppercase()
        )
        .unwrap();
    }
    let keys = layout["keys"].as_hash().ok_or("missing keys")?;
    let knob = b["encoder"]["press"].as_str().ok_or("missing knob")?;
    if keys.len() != 82 || b["encoder"]["edges"].as_i64() != Some(2) {
        return Err("expected 82 switches and a two-edge encoder".into());
    }
    let mut occupied = BTreeSet::new();
    let mut bounds = Vec::new();
    for (key, spec) in keys {
        let id = key.as_str().ok_or("missing key ID")?;
        let pos = &spec["m"];
        let r = pos[0].as_i64().ok_or("row")?;
        let c = pos[1].as_i64().ok_or("column")?;
        if !(0..6).contains(&r)
            || !(0..15).contains(&c)
            || !occupied.insert((r, c))
            || matches!((r,c), (3,12) | (4,1 | 14) | (5,3..=5 | 7..=8))
        {
            return Err(format!("invalid matrix position {id}"));
        }
        let x = units(&spec["at"][0])?;
        let y = units(&spec["at"][1])?;
        let w = if spec["w"].is_badvalue() {
            1.0
        } else {
            units(&spec["w"])?
        };
        if w == 0.0
            || x + w > 16.5
            || y > 5.5
            || bounds.iter().any(|&(left, top, right, bottom)| {
                x < right && x + w > left && y < bottom && y + 1.0 > top
            })
        {
            return Err(format!("overlapping or out of bounds key {id}"));
        }
        bounds.push((x, y, x + w, y + 1.0));
        if id == knob {
            if (r, c) != (0, 14) || !spec["led"].is_badvalue() {
                return Err("invalid knob position or LED".into());
            }
            writeln!(out, "pub const KNOB:(u8,u8)=({r},{c});").unwrap();
        } else if spec["led"] != *pos
            || !matches!(spec["pixel"][0].as_i64(), Some(0..=224))
            || !matches!(spec["pixel"][1].as_i64(), Some(0..=64))
        {
            return Err(format!("invalid LED at {id}"));
        }
    }
    Ok(out)
}
