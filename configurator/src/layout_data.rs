//! Offline physical layout. Retain all unedited YAML fields for round trips.
use super::Result;
use std::{collections::BTreeSet, sync::Arc};
use yaml_rust::{
    Yaml, YamlEmitter,
    parser::{Event, Parser},
    yaml::Hash,
};

pub type Fields = [String; 13];
pub const LABELS: [&str; 13] = [
    "Key ID",
    "Matrix row",
    "Matrix column",
    "X (u)",
    "Y (u)",
    "Width (u)",
    "Pixel X",
    "Pixel Y",
    "LED driver",
    "CS",
    "SW red",
    "SW green",
    "SW blue",
];
#[derive(Clone, Debug)]
pub struct Key {
    pub id: String,
    pub row: usize,
    pub col: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub fields: Fields,
}
#[derive(Clone, Debug)]
pub struct Board {
    pub name: String,
    pub rows: Vec<String>,
    pub cols: Vec<String>,
    drivers: Option<Vec<String>>,
    is31: bool,
}
#[derive(Debug)]
pub struct Plan {
    root: Yaml,
    pub keys: Vec<Key>,
    pub rows: usize,
    pub cols: usize,
    pub board: Option<Arc<Board>>,
    pub edge: usize,
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}
fn scalar(name: &str) -> Yaml {
    Yaml::String(name.into())
}
fn mapping(node: &mut Yaml) -> &mut Hash {
    let Yaml::Hash(h) = node else {
        unreachable!("previously checked YAML mapping")
    };
    h
}
fn number(node: &Yaml) -> Result<f64> {
    node.as_f64()
        .or_else(|| node.as_i64().map(|n| n as f64))
        .filter(|n| n.is_finite() && n.abs() <= 128.)
        .ok_or_else(|| "Expected a finite coordinate from −128 to 128.".into())
}
fn integer(node: &Yaml, max: usize) -> Result<usize> {
    node.as_i64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n <= max)
        .ok_or_else(|| format!("Expected an integer from 0 to {max}."))
}
fn array(node: &Yaml, n: usize) -> Result<&[Yaml]> {
    node.as_vec()
        .filter(|v| v.len() == n)
        .map(|v| v.as_slice())
        .ok_or_else(|| format!("Expected an array of {n} entries."))
}
fn id(node: &Yaml) -> Result<&str> {
    node.as_str()
        .filter(|s| {
            !s.is_empty() && s.len() <= 80 && s.trim() == *s && !s.chars().any(char::is_control)
        })
        .ok_or_else(|| "Expected a name of 1–80 bytes. Quote numeric IDs.".into())
}
pub(super) fn parse(input: &str) -> Result<Yaml> {
    let doc = crate::descriptor::document(input)?;
    // yaml-rust overwrites duplicate mapping keys. Refuse a lossy import.
    fn count(doc: &Yaml) -> usize {
        1 + match doc {
            Yaml::Hash(items) => items.iter().map(|(k, v)| count(k) + count(v)).sum(),
            Yaml::Array(items) => items.iter().map(count).sum(),
            _ => 0,
        }
    }
    let mut parser = Parser::new(input.chars());
    let mut seen = 0;
    loop {
        match parser.next().map_err(|e| e.to_string())?.0 {
            Event::StreamEnd => break,
            Event::MappingStart(_) | Event::SequenceStart(_) | Event::Scalar(..) => seen += 1,
            _ => {}
        }
    }
    if seen != count(&doc) {
        return Err("Duplicate YAML keys would overwrite data.".into());
    }
    Ok(doc)
}
impl Board {
    pub fn parse(input: &str) -> Result<Self> {
        let root = parse(input)?;
        if matches!(root["chip"].as_str(), Some("rp2040" | "rp2350")) {
            rp2_matrix::available_pins(&root)?;
        }
        let mut used = BTreeSet::new();
        let mut pins = |key: &str| -> Result<Vec<String>> {
            let pins = root["matrix"][key]
                .as_vec()
                .filter(|v| (1..=64).contains(&v.len()))
                .ok_or_else(|| format!("Expected 1–64 pins in matrix.{key}."))?;
            pins.iter()
                .map(|pin| {
                    let pin = id(pin)?;
                    if !used.insert(pin.to_string()) {
                        return Err(format!("Matrix pin {pin} is used more than once."));
                    }
                    Ok(pin.to_string())
                })
                .collect()
        };
        let drivers = root["leds"]["chips"].as_hash().map(|h| {
            h.keys()
                .filter_map(|k| k.as_str().map(String::from))
                .collect()
        });
        Ok(Self {
            name: id(&root["name"])?.into(),
            rows: pins("strobe")?,
            cols: pins("read")?,
            drivers,
            is31: root["leds"]["driver"].as_str() == Some("is31fl3733"),
        })
    }
}
fn lighting(
    node: &Yaml,
    board: Option<&Board>,
    used: &mut BTreeSet<(String, usize, usize)>,
    fields: &mut Fields,
) -> Result<()> {
    if !node["pixel"].is_badvalue() {
        let pixel = array(&node["pixel"], 2)?;
        fields[6] = integer(&pixel[0], 224)?.to_string();
        fields[7] = integer(&pixel[1], 64)?.to_string();
    }
    if node["led"].is_badvalue() {
        return Ok(());
    }
    let wire = array(&node["led"], 3)?;
    let driver = id(&wire[0])?;
    if let Some(drivers) = board.and_then(|b| b.drivers.as_ref())
        && !drivers.iter().any(|d| d == driver)
    {
        return Err(format!("Unknown LED driver {driver}."));
    }
    let cs = integer(&wire[1], 255)?;
    fields[8] = driver.into();
    fields[9] = cs.to_string();
    for (i, pin) in array(&wire[2], 3)?.iter().enumerate() {
        let sw = integer(pin, 255)?;
        if board.is_some_and(|b| b.is31) && (!(1..=16).contains(&cs) || !(1..=12).contains(&sw)) {
            return Err("IS31FL3733 requires CS 1–16 and SW 1–12.".into());
        }
        if !used.insert((driver.into(), cs, sw)) {
            return Err(format!("Duplicate LED channel {driver} CS {cs} SW {sw}."));
        }
        fields[10 + i] = sw.to_string();
    }
    Ok(())
}
pub(super) fn export(root: &Yaml) -> Result<String> {
    let mut out = String::new();
    YamlEmitter::new(&mut out)
        .dump(root)
        .map_err(|e| e.to_string())?;
    out.push_str("\n...\n");
    if parse(&out)? != *root {
        return Err("YAML round trip changed the data. Export cancelled.".into());
    }
    Ok(out)
}

impl Plan {
    pub fn load(input: &str) -> Result<Self> {
        Self::load_with_board(input, None)
    }
    pub fn load_with_board(input: &str, board: Option<Arc<Board>>) -> Result<Self> {
        Self::validate(parse(input)?, board)
    }
    pub fn check(&self, board: Option<Arc<Board>>) -> Result<Self> {
        Self::validate(self.root.clone(), board)
    }
    pub fn export(&self) -> Result<String> {
        export(&self.root)
    }
    fn validate(root: Yaml, board: Option<Arc<Board>>) -> Result<Self> {
        if root["units"].as_str() != Some("key") && !root["units"].is_badvalue() {
            return Err("Expected key units.".into());
        }
        let entries = root["keys"]
            .as_hash()
            .filter(|h| (1..=256).contains(&h.len()))
            .ok_or("Expected 1–256 keys in hardware_layout.yaml.")?;
        let mut keys = Vec::<Key>::new();
        let mut used = BTreeSet::new();
        let (mut rows, mut cols) = (0, 0);
        let (mut left, mut top, mut right, mut bottom) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for (name, node) in entries {
            let name = id(name)?;
            let read = || -> Result<Key> {
                let m = array(&node["m"], 2)?;
                let (row, col) = (integer(&m[0], 63)?, integer(&m[1], 63)?);
                if let Some(b) = &board
                    && (row >= b.rows.len() || col >= b.cols.len())
                {
                    return Err(format!(
                        "Matrix [{row}, {col}] is outside the {} × {} board.",
                        b.rows.len(),
                        b.cols.len()
                    ));
                }
                let at = array(&node["at"], 2)?;
                let (x, y) = (number(&at[0])?, number(&at[1])?);
                let w = if node["w"].is_badvalue() {
                    1.
                } else {
                    number(&node["w"])?
                };
                if !(0.25..=32.).contains(&w) {
                    return Err("Width must be between 0.25 and 32 key units.".into());
                }
                let mut fields = Fields::default();
                fields[..6].clone_from_slice(&[
                    name.into(),
                    row.to_string(),
                    col.to_string(),
                    x.to_string(),
                    y.to_string(),
                    w.to_string(),
                ]);
                Ok(Key {
                    id: name.into(),
                    row,
                    col,
                    x,
                    y,
                    w,
                    fields,
                })
            };
            let mut k = read().map_err(|e| format!("{name} · {e}"))?;
            for other in &keys {
                if (k.row, k.col) == (other.row, other.col) {
                    return Err(format!(
                        "{} and {name} share matrix [{}, {}].",
                        other.id, k.row, k.col
                    ));
                }
                // CTRL v12 places left Alt's right edge at 3.755u and space at 3.75u.
                const TOLERANCE: f64 = 0.005 + 1e-9;
                if (k.y - other.y).abs() < 1. - TOLERANCE
                    && (k.x + k.w).min(other.x + other.w) - k.x.max(other.x) > TOLERANCE
                {
                    return Err(format!("{name} overlaps {}.", other.id));
                }
            }
            lighting(node, board.as_deref(), &mut used, &mut k.fields)
                .map_err(|e| format!("{name} · {e}"))?;
            left = left.min(k.x);
            top = top.min(k.y);
            right = right.max(k.x + k.w);
            bottom = bottom.max(k.y + 1.);
            rows = rows.max(k.row + 1);
            cols = cols.max(k.col + 1);
            keys.push(k);
        }
        let edge = if root["underglow"].is_badvalue() {
            0
        } else {
            let list = root["underglow"]
                .as_vec()
                .ok_or("Expected an underglow list.")?;
            for (i, led) in list.iter().enumerate() {
                let at = array(&led["at"], 2)?;
                number(&at[0])?;
                number(&at[1])?;
                lighting(led, board.as_deref(), &mut used, &mut Fields::default())
                    .map_err(|e| format!("Underglow {} · {e}", i + 1))?;
            }
            list.len()
        };
        if let Some(b) = &board {
            rows = b.rows.len();
            cols = b.cols.len();
        }
        Ok(Self {
            root,
            keys,
            rows,
            cols,
            left,
            top,
            right,
            bottom,
            board,
            edge,
        })
    }
    fn change(&self, edit: impl FnOnce(&mut Hash)) -> Result<Self> {
        let mut root = self.root.clone();
        let keys = mapping(mapping(&mut root).get_mut(&scalar("keys")).unwrap());
        edit(keys);
        let result = Self::validate(root, self.board.clone())?;
        result.export()?;
        Ok(result)
    }
    pub fn swap(&self, first: usize, second: usize) -> Result<Self> {
        let a = scalar(&self.keys[first].id);
        let b = scalar(&self.keys[second].id);
        self.change(|keys| {
            let (left, right) = (keys[&a]["m"].clone(), keys[&b]["m"].clone());
            mapping(keys.get_mut(&a).unwrap()).insert(scalar("m"), right);
            mapping(keys.get_mut(&b).unwrap()).insert(scalar("m"), left);
        })
    }
    pub fn remove(&self, index: usize) -> Result<Self> {
        self.change(|keys| {
            keys.remove(&scalar(&self.keys[index].id));
        })
    }
    pub fn edit(&self, index: Option<usize>, f: &Fields) -> Result<Self> {
        let new_id = scalar(&f[0]);
        let old = index.map(|i| scalar(&self.keys[i].id));
        let all = self.root["keys"].as_hash().unwrap();
        if all.contains_key(&new_id) && old.as_ref() != Some(&new_id) {
            return Err("This key ID is already in use.".into());
        }
        let mut node = old
            .as_ref()
            .map(|k| all[k].clone())
            .unwrap_or_else(|| Yaml::Hash(Hash::new()));
        let props = mapping(&mut node);
        let int = |i: usize| {
            f[i].trim()
                .parse::<i64>()
                .map(Yaml::Integer)
                .map_err(|_| format!("{} requires a whole number.", LABELS[i]))
        };
        let real = |i: usize| {
            f[i].trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .map(|v| {
                    if v.fract() == 0. {
                        Yaml::Integer(v as i64)
                    } else {
                        Yaml::Real(v.to_string())
                    }
                })
                .ok_or_else(|| format!("{} requires a finite number.", LABELS[i]))
        };
        props.insert(scalar("m"), Yaml::Array(vec![int(1)?, int(2)?]));
        props.insert(scalar("at"), Yaml::Array(vec![real(3)?, real(4)?]));
        if f[5].trim() == "1" {
            props.remove(&scalar("w"));
        } else {
            props.insert(scalar("w"), real(5)?);
        }
        if f[6..8].iter().all(String::is_empty) {
            props.remove(&scalar("pixel"));
        } else {
            props.insert(scalar("pixel"), Yaml::Array(vec![int(6)?, int(7)?]));
        }
        if f[8..].iter().all(String::is_empty) {
            props.remove(&scalar("led"));
        } else {
            id(&scalar(&f[8]))?;
            props.insert(
                scalar("led"),
                Yaml::Array(vec![
                    scalar(&f[8]),
                    int(9)?,
                    Yaml::Array(vec![int(10)?, int(11)?, int(12)?]),
                ]),
            );
        }
        self.change(|keys| {
            if let Some(k) = old {
                if new_id == k {
                    *keys.get_mut(&k).unwrap() = node;
                } else {
                    *keys = std::mem::take(keys)
                        .into_iter()
                        .map(|(name, value)| {
                            if name == k {
                                (new_id.clone(), node.clone())
                            } else {
                                (name, value)
                            }
                        })
                        .collect();
                }
            } else {
                keys.insert(new_id, node);
            }
        })
    }
}
