//! Offline physical layout. Retain all unedited YAML fields for round trips.
use super::Result;
use std::{collections::BTreeSet, sync::Arc};
use yaml_rust::{
    Yaml, YamlEmitter,
    parser::{Event, Parser},
    yaml::Hash,
};

pub type Fields = [String; 18];
pub const LABELS: [&str; 18] = [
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
    "Height (u)",
    "Second X offset (u)",
    "Second Y offset (u)",
    "Second width (u)",
    "Second height (u)",
];
const SHAPE: [&str; 5] = ["h", "x2", "y2", "w2", "h2"];

#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Rect {
    fn overlaps(self, other: Self) -> bool {
        // CTRL v12 places left Alt's right edge at 3.755u and space at 3.75u.
        const TOLERANCE: f64 = 0.005 + 1e-9;
        (self.x + self.w).min(other.x + other.w) - self.x.max(other.x) > TOLERANCE
            && (self.y + self.h).min(other.y + other.h) - self.y.max(other.y) > TOLERANCE
    }
}
#[derive(Clone, Debug)]
pub struct Key {
    pub id: String,
    pub row: usize,
    pub col: usize,
    pub primary: Rect,
    pub secondary: Option<Rect>,
    pub fields: Fields,
}
impl Key {
    fn rectangles(&self) -> impl Iterator<Item = Rect> {
        std::iter::once(self.primary).chain(self.secondary)
    }
}
#[derive(Clone, Debug)]
pub struct Board {
    pub name: String,
    pub rows: Vec<String>,
    pub cols: Vec<String>,
    drivers: Option<Vec<String>>,
    driver: String,
    encoder: Option<String>,
}
#[derive(Debug)]
pub struct Plan {
    root: Yaml,
    pub keys: Vec<Key>,
    pub rows: usize,
    pub cols: usize,
    pub board: Option<Arc<Board>>,
    pub matrix_leds: bool,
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
            driver: root["leds"]["driver"].as_str().unwrap_or_default().into(),
            encoder: root["encoder"]["press"].as_str().map(str::to_owned),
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
    let kind = board.map(|b| b.driver.as_str());
    if node["led"].is_null() && !node["m"].is_badvalue() && matches!(kind, None | Some("aw20216s"))
    {
        return Ok(());
    }
    if node["led"].is_badvalue() {
        if kind == Some("aw20216s") {
            return Err("Use led: null for an unlit key.".into());
        }
        return Ok(());
    }
    if node["led"].as_vec().is_some_and(|a| a.len() == 2) {
        if !matches!(kind, None | Some("sn32f2xx")) || node["led"] != node["m"] {
            return Err("Matrix LED wiring must match the key position.".into());
        }
        let pair = array(&node["led"], 2)?;
        fields[8] = integer(&pair[0], 63)?.to_string();
        fields[9] = integer(&pair[1], 63)?.to_string();
        return Ok(());
    }
    if kind == Some("sn32f2xx") {
        return Err("Expected an LED matrix position.".into());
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
        if kind == Some("is31fl3733") && (!(1..=16).contains(&cs) || !(1..=12).contains(&sw)) {
            return Err("IS31FL3733 requires CS 1–16 and SW 1–12.".into());
        }
        if kind == Some("aw20216s") && (!(1..=12).contains(&cs) || !(1..=18).contains(&sw)) {
            return Err("AW20216S requires SW 1–12 and CS 1–18.".into());
        }
        if !used.insert((driver.into(), cs, sw)) {
            if kind == Some("aw20216s") {
                return Err(format!("Duplicate LED channel {driver} SW {cs} CS {sw}."));
            }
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
    fn aw(&self) -> bool {
        self.board.as_ref().is_some_and(|b| b.driver == "aw20216s")
    }
    pub fn label(&self, index: usize) -> &'static str {
        if self.aw() && (9..=12).contains(&index) {
            ["SW", "CS red", "CS green", "CS blue"][index - 9]
        } else {
            LABELS[index]
        }
    }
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
        let matrix_leds = board.as_ref().map_or_else(
            || {
                entries
                    .values()
                    .any(|k| k["led"].as_vec().is_some_and(|v| v.len() == 2))
            },
            |b| b.driver == "sn32f2xx",
        );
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
                let dim = |field: &str, fallback: f64| {
                    if node[field].is_badvalue() {
                        Ok(fallback)
                    } else {
                        number(&node[field])
                    }
                };
                let size = |field: &str, fallback, label: &str| {
                    let value = dim(field, fallback)?;
                    if !(0.25..=32.).contains(&value) {
                        return Err(format!("{label} must be between 0.25 and 32 key units."));
                    }
                    Ok(value)
                };
                let w = size("w", 1., "Width")?;
                let h = size("h", 1., "Height")?;
                let secondary = if SHAPE[1..].iter().any(|&s| !node[s].is_badvalue()) {
                    Some(Rect {
                        x: x + dim("x2", 0.)?,
                        y: y + dim("y2", 0.)?,
                        w: size("w2", w, "Second width")?,
                        h: size("h2", h, "Second height")?,
                    })
                } else {
                    None
                };
                let mut fields = Fields::default();
                fields[13] = h.to_string();
                for (field, &name) in fields[14..].iter_mut().zip(&SHAPE[1..]) {
                    if !node[name].is_badvalue() {
                        *field = number(&node[name])?.to_string();
                    }
                }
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
                    primary: Rect { x, y, w, h },
                    secondary,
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
                if k.rectangles()
                    .any(|a| other.rectangles().any(|b| a.overlaps(b)))
                {
                    return Err(format!("{name} overlaps {}.", other.id));
                }
            }
            lighting(node, board.as_deref(), &mut used, &mut k.fields)
                .map_err(|e| format!("{name} · {e}"))?;
            if matrix_leds && !node["led"].is_badvalue() && node["led"] != node["m"] {
                return Err(format!("{name} mixes matrix and driver wiring."));
            }
            if let Some(b) = &board {
                let knob = b.encoder.as_deref() == Some(name);
                if matrix_leds
                    && (knob != node["led"].is_badvalue() || knob != node["pixel"].is_badvalue())
                {
                    return Err(format!(
                        "{name} needs matching matrix LED and pixel data. Only the knob is unlit."
                    ));
                }
                if b.driver == "aw20216s" && !node["led"].is_null() && node["pixel"].is_badvalue() {
                    return Err(format!("{name} needs a pixel position."));
                }
            }
            for r in k.rectangles() {
                left = left.min(r.x);
                top = top.min(r.y);
                right = right.max(r.x + r.w);
                bottom = bottom.max(r.y + r.h);
            }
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
                if board.as_ref().is_some_and(|b| b.driver == "aw20216s")
                    && led["pixel"].is_badvalue()
                {
                    return Err(format!("Underglow {} needs a pixel position.", i + 1));
                }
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
            matrix_leds,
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
        if self.matrix_leds
            && [first, second]
                .iter()
                .any(|&i| self.keys[i].fields[8].is_empty())
        {
            return Err("The unlit switch has a fixed matrix position.".into());
        }
        let a = scalar(&self.keys[first].id);
        let b = scalar(&self.keys[second].id);
        self.change(|keys| {
            let (left, right) = (keys[&a]["m"].clone(), keys[&b]["m"].clone());
            for (key, position) in [(a, right), (b, left)] {
                let props = mapping(keys.get_mut(&key).unwrap());
                if self.matrix_leds && props.contains_key(&scalar("led")) {
                    props.insert(scalar("led"), position.clone());
                }
                props.insert(scalar("m"), position);
            }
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
        if self.matrix_leds
            && let Some(i) = index
        {
            let key = &self.keys[i];
            if key.fields[8].is_empty() && key.fields[..3] != f[..3] {
                return Err("The unlit switch has a fixed matrix position.".into());
            }
        }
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
                .map_err(|_| format!("{} requires a whole number.", self.label(i)))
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
        for (i, name) in (13..).zip(SHAPE) {
            if (i == 13 && f[i].trim() == "1" && !props.contains_key(&scalar(name)))
                || (i > 13 && f[i].trim().is_empty())
            {
                props.remove(&scalar(name));
            } else {
                props.insert(scalar(name), real(i)?);
            }
        }
        if f[6..8].iter().all(String::is_empty) {
            props.remove(&scalar("pixel"));
        } else {
            props.insert(scalar("pixel"), Yaml::Array(vec![int(6)?, int(7)?]));
        }
        if self.matrix_leds && !f[6].is_empty() {
            props.insert(scalar("led"), Yaml::Array(vec![int(1)?, int(2)?]));
        } else if self.matrix_leds || f[8..13].iter().all(String::is_empty) {
            if self.aw() || props.get(&scalar("led")).is_some_and(Yaml::is_null) {
                props.insert(scalar("led"), Yaml::Null);
            } else {
                props.remove(&scalar("led"));
            }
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
