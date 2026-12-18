//! Layout files are separate from the HID editor and its undo stack.
use super::*;
use compost_components::{
    md3::{text::TextAlign, theme::TextStyle},
    modifier::ModifierExt as _,
};
use compost_foundation::{alignment::Alignment as ContentAlignment, modifier::ClickableArgs};
#[path = "layout_data.rs"]
mod data;
#[path = "source_editor.rs"]
mod source;
use data::{Board, Fields, Plan};
use std::sync::OnceLock;

#[derive(Clone)]
pub(super) struct Workspace {
    project: source::Project,
    plan: Arc<Plan>,
    undo: Vec<Arc<Plan>>,
    redo: Vec<Arc<Plan>>,
    index: Option<usize>,
    fields: Fields,
    epoch: u32,
    matrix: bool,
    swap: bool,
    message: Option<Result<String>>,
}
fn template() -> Arc<Workspace> {
    static LOCAL: OnceLock<Arc<Workspace>> = OnceLock::new();
    LOCAL
        .get_or_init(|| {
            let board = Board::parse(isycat::descriptor(0).unwrap()).expect("bundled board");
            let plan = Plan::load_with_board(isycat::descriptor(1).unwrap(), Some(Arc::new(board)))
                .expect("bundled hardware layout");
            Arc::new(Workspace::new(plan))
        })
        .clone()
}
impl Workspace {
    fn new(plan: Plan) -> Self {
        Self {
            project: source::Project::default(),
            fields: plan.keys[0].fields.clone(),
            plan: Arc::new(plan),
            undo: Vec::new(),
            redo: Vec::new(),
            index: Some(0),
            epoch: 0,
            matrix: false,
            swap: false,
            message: None,
        }
    }
    pub(super) fn dirty(&self) -> bool {
        self.index
            .is_none_or(|i| self.fields != self.plan.keys[i].fields)
    }
    fn select(&mut self, index: usize) {
        self.index = Some(index);
        self.fields = self.plan.keys[index].fields.clone();
        self.epoch = self.epoch.wrapping_add(1);
        self.swap = false;
        self.message = None;
    }
    fn choose(&mut self, index: usize) {
        if index >= self.plan.keys.len() {
            return;
        }
        if self.dirty() {
            self.message = Some(Err("Stage or discard the current key first.".into()));
            return;
        }
        if self.swap && self.index != Some(index) {
            let changed = self.plan.swap(self.index.unwrap(), index);
            self.commit(changed, index);
        } else {
            self.select(index)
        }
    }
    fn commit(&mut self, result: Result<Plan>, index: usize) {
        match result {
            Ok(next) => {
                if self.undo.len() == 32 {
                    self.undo.remove(0);
                }
                self.undo
                    .push(std::mem::replace(&mut self.plan, Arc::new(next)));
                self.redo.clear();
                self.select(index.min(self.plan.keys.len() - 1));
                self.message = Some(Ok("Layout updated locally.".into()));
            }
            Err(error) => self.message = Some(Err(error)),
        }
    }
    fn history(&mut self, undo: bool) {
        if self.dirty() {
            return;
        }
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(previous) = from.pop() {
            to.push(std::mem::replace(&mut self.plan, previous));
            self.select(self.index.unwrap_or(0).min(self.plan.keys.len() - 1));
        }
    }
    fn add(&mut self) {
        if self.dirty() {
            return;
        }
        let p = &self.plan;
        let cols = p.cols;
        let Some((r, c)) = (0..p.board.as_ref().map_or(64, |b| b.rows.len()))
            .flat_map(|r| (0..cols).map(move |c| (r, c)))
            .find(|&(row, col)| p.keys.iter().all(|k| (k.row, k.col) != (row, col)))
        else {
            self.message = Some(Err("All matrix positions are occupied.".into()));
            return;
        };
        self.fields = Fields::default();
        self.fields[..6].clone_from_slice(&[
            "".into(),
            r.to_string(),
            c.to_string(),
            p.left.to_string(),
            p.bottom.to_string(),
            "1".into(),
        ]);
        self.index = None;
        self.swap = false;
        self.message = None;
        self.epoch = self.epoch.wrapping_add(1);
    }
    fn stage(&mut self) {
        let index = self.index.unwrap_or(self.plan.keys.len());
        self.commit(self.plan.edit(self.index, &self.fields), index)
    }
}
fn edit(ui: Ui, f: impl FnOnce(&mut Workspace)) {
    ui.with_mut(|s| {
        let files = &mut s.files;
        let w = Arc::make_mut(files.layout.get_or_insert_with(template));
        let before = w.plan.clone();
        f(w);
        if !Arc::ptr_eq(&before, &w.plan) {
            files.result[Kind::Layout as usize] = None;
            files.result[Kind::Board as usize] = None;
        }
    })
}
fn current(ui: Ui) -> Arc<Workspace> {
    ui.with(|s| s.files.layout.clone().unwrap_or_else(template))
}
pub(super) fn load(ui: Ui, kind: Kind, name: &str, data: &[u8]) -> Result<String> {
    let input = std::str::from_utf8(data).map_err(|_| "Expected UTF-8 YAML.")?;
    let previous = current(ui);
    if kind == Kind::Board && previous.project.open {
        return source::load(ui, name, input);
    }
    let next = if kind == Kind::Board {
        previous.plan.check(Some(Arc::new(Board::parse(input)?)))?
    } else {
        Plan::load(input)?
    };
    next.export()?;
    let mut result=Err("The layout changed while opening this file. Stage or discard any key edits, then reopen it.".into());
    edit(ui, |w| {
        if !w.dirty() && Arc::ptr_eq(&previous.plan, &w.plan) {
            let index = if kind == Kind::Board {
                w.index.unwrap_or(0)
            } else {
                0
            };
            w.commit(Ok(next), index);
            w.message = None;
            result = Ok(format!("{name} · {} keys checked", w.plan.keys.len()));
        }
    });
    result
}
fn export(ui: Ui) {
    let state = current(ui);
    if state.dirty() {
        return;
    }
    run_file_action(move || {
        let result = state
            .plan
            .export()
            .and_then(|text| platform::save(ui, "hardware_layout.yaml", text.as_bytes()));
        edit(ui, |w| {
            if Arc::ptr_eq(&w.plan, &state.plan) {
                w.message = Some(result)
            }
        });
    });
}
pub fn history(ui: Ui, undo: bool) {
    if current(ui).project.open {
        source::history(ui, undo)
    } else {
        edit(ui, |s| s.history(undo))
    }
}
pub fn header(ui: Ui) {
    let w = current(ui);
    if w.project.open {
        source::header(ui);
        return;
    }
    let dirty = w.dirty();
    let (back, forward) = (!w.undo.is_empty(), !w.redo.is_empty());
    wrap(move || {
        symbol(round::GRID_VIEW_SVG, ACCENT, 28.);
        title("Hardware layout", 20., INK);
        badge("Offline", ACCENT_BG, ACCENT);
        for (undo, enabled, icon, label) in [
            (true, back, round::UNDO_SVG, "Undo layout"),
            (false, forward, round::REDO_SVG, "Redo layout"),
        ] {
            icon_button(icon, label, enabled && !dirty, move || {
                edit(ui, |s| s.history(undo))
            });
        }
        button("Export layout YAML", true, !dirty, move || export(ui));
        button("Edit source files", false, !dirty, move || source::open(ui));
    });
}
fn preview(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let w = current(ui);
        let plan = w.plan.clone();
        let matrix = w.matrix;
        let selected = w.index;
        let dirty = w.dirty();
        let swapping = w.swap;
        let board = plan
            .board
            .as_ref()
            .map_or_else(|| "Layout only".to_string(), |b| b.name.clone());
        let description = format!(
            "{} keys   ·   {} × {} matrix   ·   {} underglow LEDs",
            plan.keys.len(),
            plan.rows,
            plan.cols,
            plan.edge
        );
        wrap(move || {
            title(board.clone(), 18., INK);
            badge(description.clone(), CHIP, TEAL);
            for (show, label) in [(false, "Physical"), (true, "Matrix")] {
                chip(label, show == matrix, move || edit(ui, |w| w.matrix = show));
            }
        });
        let (dx, dy) = if matrix {
            (plan.cols as f64, plan.rows as f64)
        } else {
            (plan.right - plan.left, plan.bottom - plan.top)
        };
        let unit = ((width - 40.) / dx).min(320. / dy).clamp(1., 80.);
        let stride = if matrix {
            ((width - 40.) / dx).min(120.)
        } else {
            unit
        };
        let gap = (unit * 0.09).clamp(0.5, 4.);
        let left = (width - 40. - dx * stride).max(0.) / 2.;
        let font = (unit * 0.41).clamp(8., 14.);
        let height = (unit - gap).max(1.);
        let shape = rounded((unit / 5.).min(9.));
        let style = TextStyle {
            font_size: Dp(font),
            line_height: Some(Dp((font * 1.2).round())),
            font_weight: 400,
            font_family: Some("Roboto"),
            letter_spacing: Dp(0.),
        };
        let removable = !dirty && !swapping && plan.keys.len() > 1;
        boxed()
            .modifier(size(width - 40., dy * unit))
            .alignment(Alignment::TopStart)
            .children(move || {
                for (i, k) in plan.keys.iter().enumerate() {
                    let (x, y, wide) = if matrix {
                        (k.col as f64, k.row as f64, 1.)
                    } else {
                        (k.x - plan.left, k.y - plan.top, k.w)
                    };
                    let active = selected == Some(i);
                    let bg = if active {
                        ACCENT
                    } else if swapping {
                        0x1e4652
                    } else if k.fields[8].is_empty() {
                        HIGH
                    } else {
                        ACCENT_BG
                    };
                    let key_width = (wide * stride - gap).max(1.);
                    // Put drawing, interaction and semantics on the label itself.
                    // This also keeps dense matrix hit boxes within their cells.
                    let cell = Modifier::new()
                        .offset(Dp((left + x * stride).round()), Dp((y * unit).round()))
                        .size(Dp(key_width), Dp(height))
                        .background_with_shape(color(bg), shape)
                        .clickable(ClickableArgs {
                            label: Some(format!(
                                "Layout key {} row {} column {}",
                                k.id, k.row, k.col
                            )),
                            on_click: (move || edit(ui, |w| w.choose(i))).into(),
                            ..Default::default()
                        });
                    if unit < 11. {
                        spacer().modifier(cell);
                    } else {
                        let limit = (key_width * 1.52 / font) as usize;
                        let end =
                            k.id.char_indices()
                                .nth(limit)
                                .map_or(k.id.len(), |(i, _)| i);
                        text(&k.id[..end])
                            .modifier(cell.wrap_content_height(ContentAlignment::Center, false))
                            .style(style)
                            .text_align(TextAlign::Center)
                            .color(color(if active { DARK } else { INK }))
                            .single_line(true);
                    }
                }
            });
        wrap(move || {
            button("Add key", false, !dirty && !swapping, move || {
                edit(ui, Workspace::add)
            });
            button(
                if swapping {
                    "Cancel swap"
                } else {
                    "Swap matrix positions"
                },
                swapping,
                !dirty,
                move || edit(ui, |w| w.swap = !w.swap),
            );
            button("Remove key", false, removable, move || {
                edit(ui, |w| {
                    if let Some(i) = w.index {
                        w.commit(w.plan.remove(i), i)
                    }
                })
            });
        });
        if swapping {
            note(
                "Select a second key to exchange row and column addresses. Physical positions stay fixed.",
                TEAL,
            );
        } else {
            note(
                "Select a key to edit it. One key unit is 19.05 mm. Matrix positions start at zero.",
                MUTED,
            );
        }
    })
}
fn inputs(ui: Ui, indices: &'static [usize]) {
    let workspace = current(ui);
    row()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(Dp(8.))
        .children(move || {
            for &i in indices {
                let w = workspace.clone();
                column()
                    .modifier(Modifier::new().weight(1.))
                    .item_spacing(Dp(5.))
                    .children(move || {
                        let label = w.plan.label(i);
                        title(label, 13., MUTED);
                        field(label, w.fields[i].clone(), move |text| {
                            edit(ui, |s| {
                                s.fields[i] = text;
                                s.message = None;
                            })
                        })
                    });
            }
        });
}
fn inspector(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let w = current(ui);
        let label = w.index.map_or_else(
            || "New key".into(),
            |i| format!("Edit {}", w.plan.keys[i].id),
        );
        title(label, 18., INK);
        if let (Some(b), Some(i)) = (&w.plan.board, w.index) {
            let k = &w.plan.keys[i];
            note(
                format!("Strobe {}   ·   Read {}", b.rows[k.row], b.cols[k.col]),
                TEAL,
            );
        }
        if let Some(msg) = &w.message {
            match msg {
                Ok(s) => note(s, TEAL),
                Err(e) => note(e, WARN),
            }
        }
        if w.swap {
            return;
        }
        compost_ui::key(w.epoch, || {
            inputs(ui, &[0, 1, 2]);
            inputs(ui, &[3, 4, 5]);
            let dirty = w.dirty();
            wrap(move || {
                button("Stage key", true, dirty, move || edit(ui, Workspace::stage));
                button("Discard", false, dirty, move || {
                    edit(ui, |s| s.select(s.index.unwrap_or(0)))
                });
            });
            title("Key lighting", 16., INK);
            inputs(ui, &[6, 7]);
            if w.plan.matrix_leds {
                note("The LED follows the key’s matrix position.", MUTED);
            } else {
                inputs(ui, &[8, 9]);
                inputs(ui, &[10, 11, 12]);
            }
        });
    });
}
fn sources(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        let w = current(ui);
        title("Layout files", 18., INK);
        note(
            "Work on hardware_layout.yaml separately from keyboard settings. Nothing here changes the connected keyboard or bundled firmware.",
            TEAL,
        );
        file_controls(ui, Kind::Layout);
        note(
            "Open the layout first. Then load board.yaml to check matrix pins, bounds and declared LED drivers.",
            MUTED,
        );
        file_controls(ui, Kind::Board);
        if w.plan.board.is_none() {
            note(
                "Matrix size inferred from the keys. Pin bounds are unchecked.",
                WARN,
            );
        } else {
            note(
                "Matrix assignments checked against the board definition.",
                TEAL,
            );
            button("Detach board checks", false, !w.dirty(), move || {
                edit(ui, |s| s.commit(s.plan.check(None), s.index.unwrap_or(0)))
            });
        }
        note(
            "Export writes a new layout file. YAML comments and formatting are lost. Underglow and other fields are retained. Update matching keymaps before rebuilding your board crate.",
            MUTED,
        );
        if w.dirty() {
            note(
                "Stage or discard the current key to open or export files.",
                WARN,
            );
        }
    });
}
pub fn show(ui: Ui, width: f64) {
    if current(ui).project.open {
        source::show(ui, width);
        return;
    }
    preview(ui, width);
    if width > 860. {
        let w = (width - 14.) / 2.;
        row().item_spacing(Dp(14.)).children(move || {
            inspector(ui, w);
            sources(ui, w);
        });
    } else {
        inspector(ui, width);
        sources(ui, width);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PAIR: &str = "---\nunits: key\nkeys:\n  a: {m: [0, 0], at: [0, 0], extra: 7}\n  b: {m: [0, 1], at: [1, 0]}\n...\n";

    #[test]
    fn additional_board_layouts_keep_driver_wiring_and_unlit_knobs() {
        for (board, source, count, matrix) in [
            (
                include_str!("../../gmmk-pro-rev1/board.yaml"),
                include_str!("../../gmmk-pro-rev1/hardware_layout.yaml"),
                83,
                false,
            ),
            (
                include_str!("../../ak820-pro/board.yaml"),
                include_str!("../../ak820-pro/hardware_layout.yaml"),
                82,
                true,
            ),
        ] {
            let parsed = Arc::new(Board::parse(board).unwrap());
            let plan = Plan::load(source)
                .unwrap()
                .check(Some(parsed.clone()))
                .unwrap();
            assert_eq!(plan.keys.len(), count);
            assert_eq!(plan.matrix_leds, matrix);
            let knob = plan.keys.iter().position(|k| k.id == "knob").unwrap();
            let edited = plan.edit(Some(knob), &plan.keys[knob].fields).unwrap();
            let roundtrip = data::parse(&edited.export().unwrap()).unwrap();
            assert_eq!(
                roundtrip["keys"]["knob"]["led"],
                data::parse(source).unwrap()["keys"]["knob"]["led"]
            );
            let swapped = edited.swap(0, 1).unwrap();
            let yaml = swapped.export().unwrap();
            let check = Plan::load_with_board(&yaml, Some(parsed)).unwrap();
            if matrix {
                assert!(edited.swap(0, knob).is_err());
                assert_eq!(check.keys[0].fields[8..10], plan.keys[1].fields[8..10]);
                assert!(Plan::load(&source.replacen("led: [0, 0]", "led: [0, 1]", 1)).is_err());
            } else {
                assert_eq!(check.label(9), "SW");
                assert_eq!(check.label(12), "CS blue");
                assert_eq!(check.keys[0].fields[8..], plan.keys[0].fields[8..]);
                for (i, value) in [(9, "13"), (10, "19")] {
                    let mut fields = plan.keys[0].fields.clone();
                    fields[i] = value.into();
                    assert!(
                        plan.edit(Some(0), &fields)
                            .unwrap_err()
                            .contains("AW20216S")
                    );
                }
            }
        }
    }

    #[test]
    fn ctrl_round_trip_and_wiring_checks() {
        let w = template();
        let p = &w.plan;
        let yaml = p.export().unwrap();
        assert!(yaml.ends_with("\n...\n"));
        let restored = Plan::load(&yaml).unwrap().check(p.board.clone()).unwrap();
        assert_eq!(
            (
                restored.keys.len(),
                restored.edge,
                restored.rows,
                restored.cols
            ),
            (87, 32, 11, 8)
        );
        for (i, value, reason) in [
            (0, "f1", "already in use"),
            (1, "11", "outside"),
            (2, "1", "share matrix"),
            (3, "2", "overlaps"),
            (4, "NaN", "finite"),
            (5, "0.1", "Width"),
            (6, "225", "224"),
            (7, "65", "64"),
            (8, "unknown", "Unknown LED"),
            (9, "17", "IS31"),
            (10, "13", "IS31"),
            (11, "2", "Duplicate LED"),
        ] {
            let mut fields = w.fields.clone();
            fields[i] = value.into();
            let reason_actual = p.edit(Some(0), &fields).unwrap_err();
            assert!(
                reason_actual.contains(reason),
                "{i} expected {reason}, got {reason_actual}"
            );
        }
        let mut fields = w.fields.clone();
        fields[8..].clone_from_slice(&p.keys[1].fields[8..]);
        assert!(
            p.edit(Some(0), &fields)
                .unwrap_err()
                .contains("Duplicate LED")
        );
    }
    #[test]
    fn generic_layout_staging_and_history() {
        let mut w = Workspace::new(Plan::load(PAIR).unwrap());
        w.fields[0] = "alpha".into();
        w.fields[5] = "0.75".into();
        w.choose(1);
        assert!(w.dirty() && w.index == Some(0));
        w.stage();
        assert!(!w.dirty());
        w.swap = true;
        w.choose(1);
        let yaml = w.plan.export().unwrap();
        assert!(yaml.contains("extra: 7"));
        let parsed = Plan::load(&yaml).unwrap();
        assert_eq!(
            (&parsed.keys[0].id[..], parsed.keys[0].col, parsed.keys[0].w),
            ("alpha", 1, 0.75)
        );
        w.add();
        w.fields[0] = "extra".into();
        w.stage();
        assert_eq!(w.plan.keys.len(), 3);
        w.commit(w.plan.remove(0), 0);
        assert_eq!(w.plan.keys[0].id, "b");
        w.history(true);
        assert_eq!(w.plan.keys.len(), 3);
        w.history(true);
        assert_eq!(w.plan.keys.len(), 2);
        w.history(true);
        assert_eq!(w.plan.keys[0].col, 0);
        w.history(false);
        assert_eq!(w.plan.export().unwrap(), yaml);
    }
    #[test]
    fn rejects_lossy_and_invalid_imports() {
        assert!(
            Plan::load(&PAIR.replace("  b:", "  a:"))
                .unwrap_err()
                .contains("Duplicate")
        );
        assert!(Plan::load(&PAIR.replace("extra: 7", "extra: 7, extra: 8")).is_err());
        assert!(Plan::load(&PAIR.replace("[1, 0]", "[.nan, 0]")).is_err());
        assert!(Plan::load(&PAIR.replace("...", "")).is_err());
        assert!(Board::parse("name: Board\nmatrix: {strobe: [P1], read: [P1]}\n...\n").is_err());
    }
}
