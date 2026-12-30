//! Local source forms. Only typed scalar changes are applied to a document.
//! No custom descriptor can add a USB command or run code in the editor.
use super::*;
use std::collections::BTreeMap;
use yaml_rust::Yaml;

const NAMES: [&str; 5] = [
    "Board",
    "Hardware layout",
    "Keymap",
    "Board features",
    "Personal features",
];
const FILES: [&str; 5] = [
    "board.yaml",
    "hardware_layout.yaml",
    "keymap.yaml",
    "features.yaml",
    "features.yaml",
];
const PAGE: usize = 10;
type Path = Vec<usize>;

#[derive(Clone, Default)]
pub(super) struct Project {
    pub open: bool,
    active: usize,
    docs: [Option<Arc<Draft>>; 5],
    epoch: u32,
    message: Option<Result<String>>,
}

#[derive(Clone)]
struct Change {
    path: Path,
    old: Option<String>,
    new: String,
    gesture: Option<Arc<()>>,
}

#[derive(Clone)]
struct Draft {
    source: String,
    root: Arc<Yaml>,
    path: Path,
    page: usize,
    definitions: bool,
    edits: BTreeMap<Path, String>,
    undo: Vec<Change>,
    redo: Vec<Change>,
}

fn contents(node: &Yaml) -> usize {
    match node {
        Yaml::Hash(map) => map.len(),
        Yaml::Array(items) => items.len(),
        _ => 0,
    }
}

fn value(node: &Yaml) -> String {
    match node {
        Yaml::String(s) | Yaml::Real(s) => s.clone(),
        Yaml::Integer(i) => i.to_string(),
        Yaml::Boolean(b) => b.to_string(),
        Yaml::Null => "Reserved".into(),
        _ => String::new(),
    }
}

fn child(node: &Yaml, index: usize) -> Option<(String, &Yaml)> {
    match node {
        Yaml::Hash(map) => map.iter().nth(index).map(|(k, v)| (value(k), v)),
        Yaml::Array(items) => items.get(index).map(|v| ((index + 1).to_string(), v)),
        _ => None,
    }
}

fn property(node: &Yaml, name: &str) -> Option<usize> {
    node.as_hash()?
        .keys()
        .position(|k| k.as_str() == Some(name))
}

fn at<'a>(mut root: &'a Yaml, path: &[usize]) -> Option<&'a Yaml> {
    for &i in path {
        root = child(root, i)?.1;
    }
    Some(root)
}

fn at_mut<'a>(mut root: &'a mut Yaml, path: &[usize]) -> Option<&'a mut Yaml> {
    for &i in path {
        root = match root {
            Yaml::Hash(map) => map.iter_mut().nth(i)?.1,
            Yaml::Array(items) => items.get_mut(i)?,
            _ => return None,
        };
    }
    Some(root)
}

fn typed(original: &Yaml, input: &str) -> Result<Yaml> {
    match original {
        Yaml::String(_) => Ok(Yaml::String(input.to_owned())),
        Yaml::Integer(_) => input
            .strip_prefix("0x")
            .map_or_else(|| input.parse(), |s| i64::from_str_radix(s, 16))
            .map(Yaml::Integer)
            .map_err(|_| "Enter a whole number.".into()),
        Yaml::Real(_) => {
            let n = input
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .ok_or("Enter a finite number.")?;
            Ok(Yaml::Real(if input.parse::<i64>().is_ok() {
                format!("{n:.1}")
            } else {
                input.to_owned()
            }))
        }
        Yaml::Boolean(_) => input
            .parse()
            .map(Yaml::Boolean)
            .map_err(|_| "Choose on or off.".into()),
        _ => Err("Select a value to edit.".into()),
    }
}

impl Draft {
    fn parse(index: usize, source: String, input: &str) -> Result<Self> {
        let doc = data::parse(input)?;
        match index {
            0 => {
                Board::parse(input)?;
            }
            1 => {
                Plan::load(input)?;
            }
            2 if doc["layers"].as_hash().is_none_or(|m| m.is_empty()) => {
                return Err("Expected keymap layers.".into());
            }
            3 | 4
                if doc["settings"]["schema"]
                    .as_i64()
                    .is_none_or(|v| !(1..=255).contains(&v)) =>
            {
                return Err("Expected a feature settings schema from 1 to 255.".into());
            }
            _ => {}
        }
        let mut draft = Self {
            source,
            root: Arc::new(doc),
            path: Vec::new(),
            page: 0,
            definitions: false,
            edits: BTreeMap::new(),
            undo: Vec::new(),
            redo: Vec::new(),
        };
        if index == 1
            && let Some(i) = property(&draft.root, "underglow")
        {
            draft.path.push(i);
        }
        Ok(draft)
    }

    fn set(&mut self, path: Path, new: String, gesture: Option<Arc<()>>) {
        let Some(node) = at(&self.root, &path) else {
            return;
        };
        let base = value(node);
        let old = self.edits.get(&path).cloned();
        if old.as_ref().unwrap_or(&base) == &new || new.len() > 65536 {
            return;
        }
        if new == base {
            self.edits.remove(&path);
        } else {
            self.edits.insert(path.clone(), new.clone());
        }
        if let Some(last) = self.undo.last_mut()
            && last.path == path
            && let (Some(a), Some(b)) = (&gesture, &last.gesture)
            && Arc::ptr_eq(a, b)
        {
            last.new = new;
            return;
        }
        if self.undo.len() == 64 {
            self.undo.remove(0);
        }
        self.undo.push(Change {
            path,
            old,
            new,
            gesture,
        });
        self.redo.clear();
    }

    fn history(&mut self, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(change) = from.pop() else {
            return;
        };
        let current = at(&self.root, &change.path).unwrap();
        let base = value(current);
        let next = if undo {
            change.old.as_ref().unwrap_or(&base)
        } else {
            &change.new
        };
        if *next == base {
            self.edits.remove(&change.path);
        } else {
            self.edits.insert(change.path.clone(), next.clone());
        }
        self.path = change.path.clone();
        self.page = self.path.pop().unwrap_or(0) / PAGE;
        to.push(change);
    }

    fn edited(&self) -> Result<Yaml> {
        let mut root = (*self.root).clone();
        for (path, text) in &self.edits {
            let node = at_mut(&mut root, path).ok_or("This field no longer exists.")?;
            *node = typed(node, text)
                .map_err(|e| format!("{} · {e}", names(&self.root, path).join("  /  ")))?;
        }
        Ok(root)
    }

    fn export(&self, index: usize) -> Result<String> {
        let root = self.edited()?;
        if index == 0 && self.rp_board() {
            rp2_matrix::available_pins(&root)?;
        }
        let text = data::export(&root)?;
        Self::parse(index, String::new(), &text)?;
        Ok(text)
    }

    fn rp_board(&self) -> bool {
        matches!(self.root["chip"].as_str(), Some("rp2040" | "rp2350"))
    }

    fn pin_axis(&self) -> Option<&'static str> {
        if !self.rp_board()
            || !(2..=3).contains(&self.path.len())
            || self.path[0] != property(&self.root, "matrix")?
        {
            return None;
        }
        let matrix = &self.root["matrix"];
        if Some(self.path[1]) == property(matrix, "strobe") {
            Some("Row")
        } else if Some(self.path[1]) == property(matrix, "read") {
            Some("Column")
        } else {
            None
        }
    }
}

/// What each step of a path is called.
fn names(root: &Yaml, path: &[usize]) -> Vec<String> {
    let mut names = Vec::new();
    let mut at = root;
    for &i in path {
        let Some((name, node)) = child(at, i) else {
            break;
        };
        names.push(caption(&name));
        at = node;
    }
    names
}

impl Project {
    #[cfg(not(target_family = "wasm"))]
    pub fn edited(&self) -> bool {
        self.docs.iter().flatten().any(|d| !d.edits.is_empty())
    }
    fn draft(&self) -> Option<&Arc<Draft>> {
        self.docs[self.active].as_ref()
    }
    fn change(&mut self, reset: bool, action: impl FnOnce(&mut Draft)) {
        if let Some(d) = &mut self.docs[self.active] {
            action(Arc::make_mut(d));
        }
        if reset {
            self.epoch = self.epoch.wrapping_add(1);
        }
        self.message = None;
    }
}

fn source_count(w: &Workspace) -> usize {
    if w.preset == 0 {
        NAMES.len()
    } else {
        bundles()[w.preset].sources.len()
    }
}

fn select(ui: Ui, index: usize) {
    let w = current(ui);
    if index >= source_count(&w) {
        return;
    }
    let next = if w.project.docs[index].is_none() {
        let input = if index == 1 {
            w.plan.export().map(|text| ("Layout preview".into(), text))
        } else if w.preset != 0 {
            let bundle = &bundles()[w.preset];
            Ok((
                format!("{} · {}", bundle.board.name, NAMES[index]),
                bundle.sources[index].to_owned(),
            ))
        } else {
            Ok(ui.with(|s| {
                let info = s.info();
                let source = if index == 2 || index == 4 {
                    "Personal · isycat".to_owned()
                } else {
                    format!("Board · {}", info.id)
                };
                (source, info.sources[index].clone())
            }))
        };
        Some(input.and_then(|(name, text)| Draft::parse(index, name, &text)))
    } else {
        None
    };
    ui.with_mut(|s| s.files.result[Kind::Board as usize] = None);
    edit(ui, |w| {
        let p = &mut w.project;
        p.open = true;
        p.active = index;
        p.epoch = p.epoch.wrapping_add(1);
        p.message = None;
        match next {
            Some(Ok(doc)) => p.docs[index] = Some(Arc::new(doc)),
            Some(Err(e)) => p.message = Some(Err(e)),
            None => {}
        }
    });
}

pub(super) fn open(ui: Ui) {
    select(ui, current(ui).project.active)
}
pub(super) fn history(ui: Ui, undo: bool) {
    edit(ui, |w| w.project.change(true, |d| d.history(undo)))
}

pub(super) fn load(ui: Ui, previous: &Workspace, name: &str, input: &str) -> Result<String> {
    let index = previous.project.active;
    let doc = Arc::new(Draft::parse(index, name.to_owned(), input)?);
    let mut result = Err(
        "The selected source changed. Save or discard edits before opening another file.".into(),
    );
    edit(ui, |w| {
        let p = &mut w.project;
        if p.open
            && w.preset == previous.preset
            && p.active == index
            && p.epoch == previous.project.epoch
            && p.draft().is_none_or(|d| d.edits.is_empty())
        {
            p.docs[index] = Some(doc);
            p.epoch = p.epoch.wrapping_add(1);
            p.message = None;
            result = Ok(format!("{name} · {}", NAMES[index]));
        }
    });
    result
}

fn save(ui: Ui) {
    let w = current(ui);
    let index = w.project.active;
    let Some(doc) = w.project.draft().cloned() else {
        return;
    };
    run_file_action(move || {
        let result = doc.export(index).and_then(|text| {
            let mut next = Draft::parse(index, FILES[index].into(), &text)?;
            next.path = doc.path.clone();
            next.page = doc.page;
            let message = platform::save(ui, FILES[index], text.as_bytes())?;
            Ok((Arc::new(next), message))
        });
        edit(ui, |w| {
            let p = &mut w.project;
            if p.docs[index].as_ref().is_some_and(|d| Arc::ptr_eq(d, &doc)) {
                let message = result.map(|(saved, message)| {
                    p.docs[index] = Some(saved);
                    message
                });
                if p.active == index {
                    p.message = Some(message);
                }
            }
        });
    })
}

fn use_in_layout(ui: Ui) {
    edit(ui, |w| {
        let index = w.project.active;
        let Some(doc) = w.project.draft() else {
            return;
        };
        let result = doc.export(index).and_then(|text| match index {
            0 => w.plan.check(Some(Arc::new(Board::parse(&text)?))),
            1 => Plan::load_with_board(&text, w.plan.board.clone()),
            _ => Err("Choose the board or hardware layout first.".into()),
        });
        match result {
            Ok(next) => {
                w.commit(Ok(next), 0);
                w.project.open = false;
            }
            Err(e) => w.project.message = Some(Err(e)),
        }
    });
}

pub(super) fn header(ui: Ui) {
    let w = current(ui);
    let doc = w.project.draft();
    let available = doc.is_some();
    let back = doc.is_some_and(|d| !d.undo.is_empty());
    let forward = doc.is_some_and(|d| !d.redo.is_empty());
    page_header(
        vec![
            Crumb::new("Device", move || ui.with_mut(|s| s.navigate(Page::Device))),
            Crumb::new("Hardware layout", move || {
                ui.with_mut(|s| s.files.result[Kind::Board as usize] = None);
                edit(ui, |w| w.project.open = false);
            }),
            Crumb::new("Source files", || {}),
        ],
        move || {
            for (undo, enabled, icon, label) in [
                (true, back, DittoIcons::UNDO, "Undo source edit"),
                (false, forward, DittoIcons::REDO, "Redo source edit"),
            ] {
                icon_button(icon, label, move || history(ui, undo)).enabled(enabled);
            }
            button("Export YAML", move || save(ui))
                .kind(ButtonKind::Main)
                .icon(icons::SAVE)
                .enabled(available);
        },
    );
}

fn navigate(ui: Ui, path: Path, page: usize) {
    edit(ui, |w| {
        w.project.change(true, |d| {
            d.definitions = false;
            d.path = path;
            d.page = page;
        })
    });
}

fn control(ui: Ui, d: &Draft, path: Path, label: String, meta: &Yaml) {
    let Some(node) = at(&d.root, &path) else {
        return;
    };
    let text = d.edits.get(&path).cloned().unwrap_or_else(|| value(node));
    let set = move |v: String, gesture| {
        edit(ui, |w| {
            w.project.change(false, |d| d.set(path.clone(), v, gesture))
        })
    };
    if matches!(node, Yaml::Boolean(_)) {
        switch_row(label, text == "true", move |v: bool| {
            set(v.to_string(), None)
        });
    } else if let Some(choices) = meta["options"]
        .as_vec()
        .filter(|v| !v.is_empty() && v.len() <= 32)
    {
        let options = choices.iter().map(value).collect::<Vec<_>>();
        property_row(label, move || {
            let (options, text, set) = (options.clone(), text.clone(), set.clone());
            wrap(move || {
                for item in &options {
                    let set = set.clone();
                    let next = item.clone();
                    chip(item.replace('_', " "), text == *item, move |_| {
                        set(next.clone(), None)
                    });
                }
            });
        });
    } else if meta["type"].as_str() == Some("range")
        && let Ok(v) = text.parse::<u32>()
        && let (Some(min), Some(max), Some(step)) = (
            meta["min"].as_i64().unwrap_or(0).try_into().ok(),
            meta["max"].as_i64().unwrap_or(255).try_into().ok(),
            meta["step"].as_i64().unwrap_or(1).try_into().ok(),
        )
        && min < max
        && max <= 65535
        && step > 0
        && step <= max - min
        && v >= min
        && v <= max
    {
        amount(label, v, min, max, step, None, move |n, g| {
            set(n.to_string(), Some(g))
        });
    } else if node.is_null() {
        note(format!("{label} · Reserved"));
    } else {
        let whole = matches!(node, Yaml::Integer(_));
        let number = whole || matches!(node, Yaml::Real(_));
        let name = label.clone();
        property_row(label, move || {
            let set = set.clone();
            if text.contains('\n') {
                typed_area(&text, "Value", 3, move |v| set(v, None));
                return;
            }
            if number && let Ok(v) = text.parse::<f64>() {
                number_field(v, move |n: f64| set(n.to_string(), None), name.clone())
                    .modifier(weight(1.))
                    .on_enter(leave_field)
                    .decimals(if whole { 0 } else { 6 });
                return;
            }
            let Typed { types, keeps } = draft(&text, move |v| set(v, None));
            field(text.clone(), move |v: String| keeps(v), name.clone())
                .modifier(weight(1.))
                .on_enter(leave_field)
                .on_draft(move |v: Option<String>| types(v));
        });
    }
}

fn caption(key: &str) -> String {
    match key {
        "id" => "ID".into(),
        "usb" => "USB".into(),
        "vid" => "Vendor ID".into(),
        "pid" => "Product ID".into(),
        "leds" => "LEDs".into(),
        "led_colour" => "LED colour".into(),
        "led_brightness" => "LED brightness".into(),
        "fps" => "Frames per second".into(),
        "at" => "Position".into(),
        "pixel" => "Effect position".into(),
        "led" => "LED wiring".into(),
        "m" => "Matrix position".into(),
        "w" => "Key width".into(),
        _ => {
            let mut s = key.replace('_', " ");
            if let Some(first) = s.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            s
        }
    }
}

// Treat a descriptor condition as data. Unknown expressions remain available
// for editing. A device-provided string is never evaluated as program code.
fn visible(d: &Draft, parent: &Yaml, node: &Yaml) -> bool {
    let Some(condition) = node["show_if"].as_str() else {
        return true;
    };
    let Some(i) = property(parent, condition) else {
        return true;
    };
    let Some(j) = property(&parent[condition], "default") else {
        return true;
    };
    let mut path = d.path.clone();
    path.extend([i, j]);
    d.edits.get(&path).map_or_else(
        || parent[condition]["default"].as_bool().unwrap_or(true),
        |v| v != "false",
    )
}

fn colour(ui: Ui, d: &Draft, path: &Path, node: &Yaml, label: &str) {
    text(label).style(Ditto::types().heading);
    for (key, name) in [("h", "Hue"), ("s", "Saturation"), ("v", "Brightness")] {
        let Some(i) = property(node, key) else {
            continue;
        };
        let mut channel = path.to_vec();
        channel.push(i);
        let v = d
            .edits
            .get(&channel)
            .and_then(|n| n.parse::<u8>().ok())
            .or_else(|| node[key].as_i64().and_then(|n| u8::try_from(n).ok()));
        if let Some(v) = v {
            amount(name, u32::from(v), 0, 255, 1, None, move |n, g| {
                edit(ui, |w| {
                    w.project
                        .change(false, |d| d.set(channel.clone(), n.to_string(), Some(g)))
                })
            });
        }
    }
}

fn matrix_pins(ui: Ui, d: &Draft, axis: &str) -> Result<()> {
    let board = d.edited()?;
    let free = rp2_matrix::available_pins(&board)?;
    let path = d.path.clone();
    let node = at(&board, &path).ok_or("Unknown matrix connection.")?;
    let list = path[..2].to_vec();
    let chosen = path.get(2).copied();
    if let Some(pins) = at(&board, &list).and_then(Yaml::as_vec) {
        let labels: Vec<_> = pins
            .iter()
            .enumerate()
            .map(|(i, pin)| format!("{axis} {i} · {}", value(pin)))
            .collect();
        wrap(move || {
            for (i, label) in labels.iter().enumerate() {
                let mut next = list.clone();
                next.push(i);
                chip(label, chosen == Some(i), move |_| {
                    navigate(ui, next.clone(), 0)
                });
            }
        });
    }
    if let Some(index) = chosen {
        let pin = value(node);
        text(format!("{axis} {index} · {pin}")).style(Ditto::types().heading);
        if free.is_empty() {
            note("All pins are assigned.");
        } else {
            note("Available pins");
            wrap(move || {
                for n in &free {
                    let pin = format!("GP{n}");
                    let target = path.clone();
                    chip(pin.clone(), false, move |_| {
                        edit(ui, |w| {
                            w.project.change(true, |draft| {
                                draft.set(target.clone(), pin.clone(), None);
                                draft.path.truncate(2);
                            })
                        });
                    });
                }
            });
        }
    }
    Ok(())
}

fn entries(ui: Ui, d: &Draft) {
    let Some(parent) = at(&d.root, &d.path) else {
        return;
    };
    let n = contents(parent);
    let path = d.path.clone();
    if !path.is_empty() {
        let shown = if d.pin_axis().is_some() && path.len() == 3 {
            2
        } else {
            path.len()
        };
        let mut crumbs = vec![Crumb::new("All sections", move || {
            navigate(ui, Vec::new(), 0)
        })];
        for (i, name) in names(&d.root, &path[..shown]).into_iter().enumerate() {
            let to = path[..=i].to_vec();
            let page = path.get(i + 1).map_or(0, |next| next / PAGE);
            crumbs.push(Crumb::new(name, move || navigate(ui, to.clone(), page)));
        }
        breadcrumbs(crumbs).docked(true);
    }
    if let Some(axis) = d.pin_axis() {
        if let Err(reason) = matrix_pins(ui, d, axis) {
            note(reason);
        }
        return;
    }
    if n == 0 {
        note("No entries in this section.");
        return;
    }
    let page = d.page;
    if n > PAGE {
        let path = path.clone();
        wrap(move || {
            let prev = path.clone();
            let next = path.clone();
            button("Previous", move || {
                navigate(ui, prev.clone(), page.saturating_sub(1))
            })
            .enabled(page > 0);
            text(format!("{} / {}", page + 1, n.div_ceil(PAGE)));
            button("Next", move || navigate(ui, next.clone(), page + 1))
                .enabled((page + 1) * PAGE < n);
        });
    }
    let definitions = d.definitions;
    let custom = parent.as_hash().is_some_and(|items| {
        items.values().any(|v| {
            v["type"].as_str().is_some()
                && (property(v, "default").is_some() || v["live"].as_bool() == Some(true))
        })
    });
    if custom {
        button_group(
            vec![
                Choice::new(false, "Defaults"),
                Choice::new(true, "Definitions"),
            ],
            definitions,
            move |on: bool| edit(ui, |w| w.project.change(true, |d| d.definitions = on)),
        );
    }
    let mut sections = Vec::new();
    for i in page * PAGE..((page + 1) * PAGE).min(n) {
        let (key, node) = child(parent, i).unwrap();
        let mut path = d.path.clone();
        path.push(i);
        let name = caption(&key);
        let label = node["label"].as_str().unwrap_or(&name).to_owned();
        if node.as_hash().is_some() || node.as_vec().is_some() {
            if custom && !definitions {
                if node["live"].as_bool() == Some(true) {
                    note(format!("{label} · Live only"));
                    continue;
                }
                if !visible(d, parent, node) {
                    continue;
                }
                if let Some(index) = property(node, "default") {
                    let mut target = path.clone();
                    target.push(index);
                    let val = &node["default"];
                    if node["type"].as_str() == Some("colour") && val["h"].as_i64().is_some() {
                        compost_ui::key(i, || colour(ui, d, &target, val, &label));
                        continue;
                    } else if !matches!(val, Yaml::Hash(_) | Yaml::Array(_)) {
                        compost_ui::key(i, || control(ui, d, target, label, node));
                        continue;
                    }
                }
            }
            sections.push((label, path));
        } else {
            let meta = if key == "default" {
                parent
            } else {
                &Yaml::Null
            };
            compost_ui::key(i, || control(ui, d, path, name, meta));
        }
    }
    if !sections.is_empty() {
        text(if definitions {
            "Setting definitions"
        } else {
            "Sections"
        })
        .style(Ditto::types().heading);
        wrap(move || {
            for (name, target) in &sections {
                let target = target.clone();
                button(name.clone(), move || navigate(ui, target.clone(), 0));
            }
        });
    }
}

fn custom_groups(ui: Ui, doc: &Draft) {
    let root = &doc.root;
    let Some(custom) = property(root, "custom") else {
        return;
    };
    let Some(settings) = property(&root["custom"], "settings") else {
        return;
    };
    let groups = &root["custom"]["settings"];
    let mut links = Vec::new();
    for i in 0..contents(groups).min(64) {
        let (id, group) = child(groups, i).unwrap();
        if let Some(items) = property(group, "items") {
            links.push((
                group["label"].as_str().unwrap_or(&id).to_owned(),
                vec![custom, settings, i, items],
            ));
        }
    }
    if !links.is_empty() {
        text("Custom settings").style(Ditto::types().heading);
        wrap(move || {
            for (name, path) in &links {
                let target = path.clone();
                button(name.clone(), move || navigate(ui, target.clone(), 0));
            }
        });
    }
}

pub(super) fn show(ui: Ui, width: f64) {
    beside(
        width,
        TWO_COLUMNS,
        vec![
            (320., std::rc::Rc::new(move |w| files_card(ui, w))),
            (1010., std::rc::Rc::new(move |w| document(ui, w))),
        ],
    );
}
fn files_card(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        let p = &w.project;
        let index = p.active;
        let files = NAMES
            .into_iter()
            .take(source_count(&w))
            .enumerate()
            .map(|(i, name)| {
                ListItem::new(i, name)
                    .icon(DittoIcons::DESCRIPTION)
                    .value(FILES[i])
            })
            .collect();
        item_list(files, index, move |i: Option<usize>| {
            if let Some(i) = i {
                select(ui, i)
            }
        })
        .modifier(wide());
        let dirty = p.draft().is_some_and(|d| !d.edits.is_empty());
        wrap(move || {
            button("Open YAML", move || {
                edit(ui, |w| w.project.message = None);
                open_file(ui, Kind::Board)
            })
            .icon(DittoIcons::FOLDER_OPEN)
            .enabled(!dirty);
            button("Reload source", move || {
                edit(ui, |w| w.project.docs[index] = None);
                select(ui, index);
            })
            .enabled(!dirty);
            if index <= 1 {
                button("Use in layout preview", move || use_in_layout(ui));
            }
        });
    })
    .title("Files")
    .modifier(Modifier::new().width(Dp(width)));
}
fn document(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        let p = &w.project;
        let index = p.active;
        titled(
            p.draft()
                .map_or_else(|| NAMES[index].to_owned(), |d| d.source.clone()),
            || {},
        );
        if let Some(result) = p
            .message
            .clone()
            .or_else(|| ui.with(|s| s.files.result[Kind::Board as usize].clone()))
        {
            outcome(result);
        }
        if let Some(d) = p.draft() {
            if d.path.is_empty() {
                custom_groups(ui, d);
            }
            compost_ui::key(p.epoch as usize, || entries(ui, d));
        }
        let count = p.draft().map_or(0, |d| d.edits.len());
        if count != 0 {
            let label = if count == 1 {
                "Discard edit".to_owned()
            } else {
                format!("Discard {count} edits")
            };
            button(label, move || {
                edit(ui, |w| {
                    w.project.change(true, |d| {
                        d.edits.clear();
                        d.undo.clear();
                        d.redo.clear();
                    })
                });
            });
        }
        note("Edit a local copy. Export creates a new YAML file and removes comments and formatting. Changes take effect after rebuilding firmware.");
    }).modifier(Modifier::new().width(Dp(width)));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_sources_and_edits_stay_with_their_board() {
        let mut files = Files::default();
        for i in 1..BOARD_COUNT {
            switch_board(&mut files, i);
            let w = Arc::make_mut(files.layout.as_mut().unwrap());
            assert_eq!(source_count(w), 3);
            let b = &bundles()[i];
            for (index, source) in b.sources.iter().enumerate() {
                let mut d = Draft::parse(index, NAMES[index].to_owned(), source).unwrap();
                if index == 0 {
                    let name = path(&d.root, &["name"]);
                    d.set(name, format!("Board {i}"), None);
                }
                d.export(index).unwrap();
                w.project.docs[index] = Some(Arc::new(d));
            }
        }
        switch_board(&mut files, 0);
        assert_eq!(source_count(files.layout.as_ref().unwrap()), 5);
        for i in 1..BOARD_COUNT {
            switch_board(&mut files, i);
            let project = &files.layout.as_ref().unwrap().project;
            let board = project.docs[0].as_ref().unwrap();
            assert_eq!(
                board.edited().unwrap()["name"].as_str().unwrap(),
                format!("Board {i}")
            );
            assert!(project.docs[3..].iter().all(Option::is_none));
        }
    }
    fn path(root: &Yaml, keys: &[&str]) -> Path {
        let mut path = Vec::new();
        let mut node = root;
        for &key in keys {
            let i = if node.as_vec().is_some() {
                key.parse().unwrap()
            } else {
                property(node, key).unwrap()
            };
            node = child(node, i).unwrap().1;
            path.push(i);
        }
        path
    }

    #[test]
    fn rp_board_export_validates_uf2_and_pin_edits_together() {
        let board = include_str!("../../rp2/tests/compile/rp2350.yaml")
            .replace("...", "name: Fixture\nuf2:\n  family: rp2350-arm-secure\n  flash_bytes: 8192\n  application_start: 0x10000000\n  application_end: 0x10001000\n  rp2350_e10: 0x10001000\n...");
        let mut d = Draft::parse(0, "Board".into(), &board).unwrap();
        let before = rp2_matrix::flash::parse(&board).unwrap();
        let end = path(&d.root, &["uf2", "application_end"]);
        d.set(end, "0x10002000".into(), None);
        assert!(d.export(0).unwrap_err().contains("separate aligned"));
        d.history(true);
        let row = path(&d.root, &["matrix", "strobe", "0"]);
        d.set(row, "GP31".into(), None);
        let exported = d.export(0).unwrap();
        assert_eq!(rp2_matrix::flash::parse(&exported).unwrap(), before);
        assert!(rp2_matrix::inputs(&exported).unwrap().contains("[31, 32]"));
    }

    #[test]
    fn rp_matrix_pin_edits_match_compiler_limits_and_undo() {
        for (src, free, unavailable) in [
            (include_str!("../../rp2/tests/compile/rp2040.yaml"), 28, 30),
            (include_str!("../../rp2/tests/compile/rp2350.yaml"), 46, 48),
        ] {
            let src = src.replace(
                "...",
                "name: Fixture\nreserved_pins: [GP10]\nbuses: { spi: { tx: GP11 } }\n...",
            );
            let mut d = Draft::parse(0, "Board".into(), &src).unwrap();
            let row = path(&d.root, &["matrix", "strobe", "0"]);
            let col = path(&d.root, &["matrix", "read", "0"]);
            d.path = row.clone();
            assert_eq!(d.pin_axis(), Some("Row"));
            d.path = col[..2].to_vec();
            assert_eq!(d.pin_axis(), Some("Column"));
            let pins = rp2_matrix::available_pins(&d.root).unwrap();
            assert!(pins.contains(&free));
            for n in [10, 11, unavailable] {
                assert!(!pins.contains(&n));
                d.set(row.clone(), format!("GP{n}"), None);
                assert!(d.export(0).is_err());
                d.history(true);
            }
            let before = rp2_matrix::inputs(&src).unwrap();
            let old = value(at(&d.root, &row).unwrap());
            d.set(row.clone(), format!("GP{free}"), None);
            let new = d.export(0).unwrap();
            let after = rp2_matrix::inputs(&new).unwrap();
            assert_ne!(before, after);
            assert_eq!(
                after,
                rp2_matrix::inputs(&src.replacen(&format!("[{old},"), &format!("[GP{free},"), 1))
                    .unwrap()
            );
            let available = rp2_matrix::available_pins(&d.edited().unwrap()).unwrap();
            assert!(!available.contains(&free));
            assert!(available.contains(&old[2..].parse().unwrap()));
            d.history(true);
            assert_eq!(rp2_matrix::inputs(&d.export(0).unwrap()).unwrap(), before);
            d.history(false);
            assert_eq!(d.export(0).unwrap(), new);
            d.set(col, format!("GP{free}"), None);
            assert!(d.export(0).is_err());
        }
    }

    #[test]
    fn source_round_trips_all_descriptor_documents_and_preserves_types() {
        let device = crate::descriptor::Device::offline();
        for (i, keys, new) in [
            (0, &["usb", "vid"][..], "0x1234"),
            (1, &["underglow", "0", "at", "0"], "1.125"),
            (2, &["layers", "base", "keys", "0", "1"], "F3"),
            (
                3,
                &[
                    "custom",
                    "settings",
                    "usb",
                    "items",
                    "extra_port",
                    "default",
                ],
                "always_on",
            ),
            (
                4,
                &["custom", "settings", "game", "items", "led", "default"],
                "false",
            ),
        ] {
            let mut d = Draft::parse(i, NAMES[i].to_owned(), &device.sources[i]).unwrap();
            let p = path(&d.root, keys);
            let mut expected = (*d.root).clone();
            let target = at_mut(&mut expected, &p).unwrap();
            *target = typed(target, new).unwrap();
            d.set(p.clone(), new.into(), None);
            let out = d.export(i).unwrap();
            assert!(out.ends_with("\n...\n"));
            assert_eq!(data::parse(&out).unwrap(), expected);
            d.history(true);
            assert!(d.edits.is_empty());
            d.history(false);
            assert_eq!(d.export(i).unwrap(), out);
        }
    }

    #[test]
    fn source_refuses_lossy_or_ambiguous_documents() {
        for s in [
            "settings: {schema: 1}\n",
            "settings: {schema: 1, schema: 2}\n...",
            "settings: {schema: 1}\n...\n---\nx: 1\n...",
            "settings: {schema: 0}\n...",
        ] {
            assert!(Draft::parse(4, String::new(), s).is_err());
        }
        let mut d = Draft::parse(0, "test".into(), isycat::descriptor(0).unwrap()).unwrap();
        let p = path(&d.root, &["matrix", "strobe", "0"]);
        d.set(p.clone(), "PB05".into(), None);
        assert!(d.export(0).is_err());
        d.history(true);
        assert!(d.export(0).is_ok());
    }
    #[test]
    fn source_keeps_custom_descriptor_labels_and_unknown_fields() {
        let mut docs = std::array::from_fn(|i| isycat::descriptor(i as u8).unwrap().to_string());
        docs[4]=docs[4].replace("    game:\n", "    wheel:\n      label: Scroll wheel\n      items:\n        steps: {type: range, label: Scroll steps, min: 1, max: 10, step: 1, default: 3, hint: keep}\n    game:\n");
        let device = crate::descriptor::Device::parse(&docs).unwrap();
        let mut d = Draft::parse(4, "Personal".into(), &device.sources[4]).unwrap();
        let p = path(
            &d.root,
            &["custom", "settings", "wheel", "items", "steps", "default"],
        );
        let g = Arc::new(());
        d.set(p.clone(), "5".into(), Some(g.clone()));
        d.set(p, "7".into(), Some(g));
        assert_eq!(d.undo.len(), 1);
        let out = data::parse(&d.export(4).unwrap()).unwrap();
        let item = &out["custom"]["settings"]["wheel"]["items"]["steps"];
        assert_eq!(item["hint"].as_str(), Some("keep"));
        assert_eq!(item["label"].as_str(), Some("Scroll steps"));
        assert_eq!(item["default"].as_i64(), Some(7));
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod rendering {
    use super::*;
    #[compost]
    fn pin_preview() {
        let ui = remember(|| {
            let mut s = Editor::default();
            let mut workspace = template();
            let p = &mut Arc::make_mut(&mut workspace).project;
            p.open = true;
            let board = include_str!("../../rp2/tests/compile/rp2350.yaml")
                .replace("...", "name: Fixture\nreserved_pins: [GP1]\n...");
            p.docs[0] = Some(Arc::new(Draft::parse(0, "Board".into(), &board).unwrap()));
            s.files.layout = Some(workspace);
            s
        });
        render(ui);
    }

    #[compost]
    fn preview() {
        let ui = remember(Editor::default);
        render(ui);
    }

    fn render(ui: Ui) {
        ditto_theme(move || {
            column()
                .modifier(Modifier::new().width(Dp(540.)))
                .item_spacing(Dp(14.))
                .children(move || {
                    super::super::header(ui, 1000.);
                    if current(ui).project.open {
                        show(ui, 540.);
                    }
                });
        });
    }

    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn pick_rp_gpio() {
        use compost_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, headless::HeadlessConfig,
        };
        let mut renderer = EntryPoint::new(pin_preview)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 540,
                height: 1700,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(4);
        for action in [
            "Matrix",
            "Strobe",
            "Row 1 · GP32",
            "GP46",
            "Undo source edit",
            "Redo source edit",
        ] {
            if action == "GP46" {
                for unavailable in ["GP1", "GP6", "GP32", "GP47", "GP48"] {
                    assert!(
                        renderer
                            .inspect_components()
                            .matching_label(unavailable)
                            .next()
                            .is_none()
                    );
                }
            }
            let b = renderer
                .inspect_components()
                .matching_label(action)
                .filter_map(|n| n.bounds())
                .last()
                .unwrap_or_else(|| panic!("Missing {action}"));
            let point = PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.);
            renderer.pointer_move(MOUSE_POINTER_ID, point);
            renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.step_frame();
            renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.render_frames(5);
            if matches!(action, "GP46" | "Undo source edit" | "Redo source edit") {
                let expected = if action == "Undo source edit" {
                    "Row 1 · GP32"
                } else {
                    "Row 1 · GP46"
                };
                assert!(
                    renderer
                        .inspect_components()
                        .matching_label(expected)
                        .next()
                        .is_some()
                );
            }
        }
    }

    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn edit_personal_source_and_preview() {
        use compost_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
            headless::{HeadlessConfig, write_png_file},
        };
        let (width, height) = (540, 1500);
        let mut renderer = EntryPoint::new(preview)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width,
                height,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(4);
        for (action, expected) in [
            ("Edit source files", "board.yaml"),
            ("Personal features", "Game mode"),
            ("Game mode", "Light F1 in game mode"),
            ("Light F1 in game mode", "Discard edit"),
            ("Undo source edit", "Redo source edit"),
            ("< Hardware layout", "Edit source files"),
            ("Edit source files", "features.yaml"),
            ("Hardware layout", "hardware_layout.yaml"),
            ("Use in layout preview", "Edit source files"),
        ] {
            // The way back stands first on the page, over a file of that name.
            let back = action.strip_prefix("< ");
            let tree = renderer.inspect_components();
            let mut found = tree
                .matching_label(back.unwrap_or(action))
                .filter_map(|n| n.bounds());
            let b = if back.is_some() {
                found.next()
            } else {
                found.last()
            }
            .unwrap_or_else(|| panic!("Missing {action}"));
            let x = if action == "Light F1 in game mode" {
                width as f32 - 44.
            } else {
                b.x + b.width / 2.
            };
            let point = PxPosition::from_f32_xy(x, b.y + b.height / 2.);
            renderer.pointer_move(MOUSE_POINTER_ID, point);
            renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.step_frame();
            renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.render_frames(5);
            if action == "Game mode" || action == "Edit source files" {
                write_png_file(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../target")
                        .join(format!("source-{action}.png")),
                    width,
                    height,
                    &renderer.read_pixels().unwrap(),
                )
                .unwrap();
            }
            assert!(
                renderer
                    .inspect_components()
                    .matching_label(expected)
                    .next()
                    .is_some(),
                "After {action}, expected {expected}"
            );
        }
    }
}
