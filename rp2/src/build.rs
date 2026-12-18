use std::collections::BTreeSet;
use yaml_rust::{Yaml, YamlLoader};

// YamlLoader replaces an earlier occurrence of a key. Reject duplicates
// before accepting a package, reservation or pin assignment from it.
fn unique_keys(source: &str) -> Result<(), String> {
    use yaml_rust::parser::{Event::*, Parser};
    let mut stack: Vec<Option<(bool, BTreeSet<String>)>> = Vec::new();
    let mut parser = Parser::new(source.chars());
    loop {
        let (event, _) = parser.next().map_err(|e| e.to_string())?;
        if stack.len() > 32 {
            return Err("board nesting exceeds 32 levels".into());
        }
        match event {
            Alias(_)
            | Scalar(_, _, 1.., _)
            | Scalar(_, _, _, Some(_))
            | MappingStart(1..)
            | SequenceStart(1..) => {
                return Err("expected plain YAML without aliases, anchors or tags".into());
            }
            _ => {}
        }
        if let Some(Some((key, seen))) = stack.last_mut() {
            if *key {
                if let Scalar(name, ..) = &event {
                    if !seen.insert(name.clone()) {
                        return Err(format!("duplicate field {name}"));
                    }
                } else if !matches!(event, MappingEnd) {
                    return Err("expected scalar board field".into());
                }
            }
            *key = !*key;
        }
        match event {
            StreamEnd => return Ok(()),
            MappingStart(_) => stack.push(Some((true, BTreeSet::new()))),
            SequenceStart(_) => stack.push(None),
            MappingEnd | SequenceEnd => {
                stack.pop();
            }
            _ => {}
        }
    }
}

pub(super) fn document(source: &str) -> Result<Yaml, String> {
    if source.len() > 64 * 1024 {
        return Err("board exceeds 64 KiB".into());
    }
    if source.trim_end().lines().last() != Some("...") {
        return Err("end the YAML document with ... on its own line".into());
    }
    unique_keys(source)?;
    let mut docs = YamlLoader::load_from_str(source).map_err(|e| e.to_string())?;
    if docs.len() != 1 || docs[0].as_hash().is_none() {
        return Err("expected exactly one YAML mapping".into());
    }
    Ok(docs.pop().unwrap())
}

/// Generate a constant for inclusion alongside the generated keymap.
/// The chip name selects the MCU crate. Package limits apply before any
/// bit shifts, including when a board reserves pins for other peripherals.
pub fn inputs(source: &str) -> Result<String, String> {
    let board = &document(source)?;
    let Wiring {
        chip,
        rows,
        cols,
        settle,
        release,
        ..
    } = wiring(board)?;
    let mut code = format!(
        "pub const MATRIX:{chip}::Matrix<{},{}>={chip}::Matrix::new({rows:?},{cols:?},{settle},{release});",
        rows.len(),
        cols.len()
    );
    if chip == "rp2350" {
        code += &format!(
            "pub const PACKAGE:rp2350::Package=rp2350::Package::{};",
            board["package"].as_str().unwrap()
        );
    }
    Ok(code)
}

struct Wiring {
    chip: &'static str,
    rows: Vec<u8>,
    cols: Vec<u8>,
    settle: u32,
    release: u32,
    used: BTreeSet<u8>,
    count: u8,
}

/// Check a parsed, duplicate-free board using the firmware rules. Return
/// only pins left free after reserving matrix and peripheral connections.
pub fn available_pins(board: &Yaml) -> Result<Vec<u8>, String> {
    let pins = wiring(board)?;
    Ok((0..pins.count).filter(|p| !pins.used.contains(p)).collect())
}

fn wiring(board: &Yaml) -> Result<Wiring, String> {
    crate::flash::for_board(board)?;
    let (chip, n) = match (board["chip"].as_str(), &board["package"]) {
        (Some("rp2040"), Yaml::BadValue) => ("rp2040", 30),
        (Some("rp2350"), p) if p.as_str() == Some("A") => ("rp2350", 30),
        (Some("rp2350"), p) if p.as_str() == Some("B") => ("rp2350", 48),
        _ => return Err("expected rp2040 or rp2350 with package A or B".into()),
    };
    let m = &board["matrix"];
    if m["diodes"].as_str() != Some("col_to_row") {
        return Err("only active-low col_to_row matrices are supported".into());
    }
    let mut used = BTreeSet::new();
    let mut pin = |p: &Yaml| -> Result<u8, String> {
        let name = p.as_str().ok_or("expected GPIO name")?;
        let number = name
            .strip_prefix("GP")
            .and_then(|s| s.parse::<u8>().ok())
            .ok_or_else(|| format!("invalid GPIO {name}"))?;
        if number >= n || name != format!("GP{number}") || !used.insert(number) {
            return Err(format!("invalid, reserved or duplicate GPIO {name}"));
        }
        Ok(number)
    };
    if !board["reserved_pins"].is_badvalue() {
        for value in board["reserved_pins"]
            .as_vec()
            .ok_or("expected reserved_pins list")?
        {
            pin(value)?;
        }
    }
    // Board declarations own their pins even if the corresponding bus is
    // not in use by the selected firmware build.
    let mut reserve = |value: &Yaml| -> Result<(), String> {
        if !value.is_badvalue() {
            pin(value)?;
        }
        Ok(())
    };
    if !board["buses"].is_badvalue() {
        for bus in board["buses"]
            .as_hash()
            .ok_or("expected buses mapping")?
            .values()
        {
            for name in ["scl", "sda", "sck", "mosi", "miso", "cs", "tx", "rx"] {
                reserve(&bus[name])?;
            }
        }
    }
    for (group, field) in [
        ("encoder", "a"),
        ("encoder", "b"),
        ("leds", "enable"),
        ("leds", "data"),
    ] {
        reserve(&board[group][field])?;
    }
    if let Some(chips) = board["leds"]["chips"].as_hash() {
        for cs in chips.values() {
            reserve(cs)?;
        }
    }
    let mut pins = |name: &str| -> Result<Vec<u8>, String> {
        m[name]
            .as_vec()
            .ok_or_else(|| format!("{name} must be a pin list"))?
            .iter()
            .map(&mut pin)
            .collect()
    };
    let rows = pins("strobe")?;
    let cols = pins("read")?;
    if rows.is_empty() || cols.is_empty() || cols.len() > 32 {
        return Err("invalid matrix dimensions".into());
    }
    let timing = |name: &str| {
        m[name]
            .as_str()
            .and_then(|s| s.strip_suffix("us"))
            .and_then(|v| v.parse::<u32>().ok())
            .ok_or_else(|| format!("expected {name} in us"))
    };
    let settle = timing("settle")?;
    let release = timing("release")?;
    if settle == 0 {
        return Err("settle must be positive".into());
    }
    Ok(Wiring {
        chip,
        rows,
        cols,
        settle,
        release,
        used,
        count: n,
    })
}

#[test]
fn board_is_the_only_pin_source() {
    let doc = "---\nchip: rp2350\npackage: B\nreserved_pins: [GP4]\nmatrix:\n  strobe: [GP1, GP2]\n  read: [GP3, GP47]\n  diodes: col_to_row\n  settle: 3us\n  release: 1us\n...\n";
    assert!(inputs(&doc.replace("package: B", "package: A\npackage: B")).is_err());
    assert!(inputs(&doc.replace("  read:", "  read: [GP9]\n  read:")).is_err());
    for peripheral in [
        "buses: { spi0: { mosi: GP1 } }",
        "encoder: { a: GP3 }",
        "leds: { data: GP2 }",
    ] {
        assert!(inputs(&doc.replace("...", &format!("{peripheral}\n..."))).is_err());
    }
    let out = inputs(doc).unwrap();
    assert!(out.contains("Matrix::new([1, 2],[3, 47],3,1)"));
    assert!(out.contains("Package::B"));
    for (from, to) in [
        ("GP47", "GP48"),
        ("GP47", "GP4"),
        ("GP47", "GP2"),
        ("GP47", "GP03"),
        ("3us", "0us"),
        ("package: B", "package: A"),
        ("...", ""),
        ("col_to_row", "row_to_col"),
    ] {
        assert!(inputs(&doc.replace(from, to)).is_err(), "{to}");
    }
    let small = doc
        .replace("rp2350\npackage: B", "rp2040")
        .replace("GP47", "GP29");
    assert!(inputs(&small).unwrap().contains("rp2040::Matrix"));
    assert!(inputs(&small.replace("GP29", "GP30")).is_err());
}
