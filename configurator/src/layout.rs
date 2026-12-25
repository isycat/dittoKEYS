//! Layout files are separate from the HID editor and its undo stack.
use super::*;
use compost_components::modifier::ModifierExt as _;
use compost_foundation::modifier::InteractionState;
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
/// The page's own row over its cards, where other pages have the keyboard.
pub fn header(ui: Ui, width: f64) {
    let w = current(ui);
    if w.project.open {
        source::header(ui);
        return;
    }
    let dirty = w.dirty();
    let (back, forward) = (!w.undo.is_empty(), !w.redo.is_empty());
    page_header(
        vec![
            Crumb::new("Device", move || ui.with_mut(|s| s.navigate(Page::Device))),
            Crumb::new("Hardware layout", || {}),
        ],
        move || {
            badge("Offline");
            for (undo, enabled, icon, label) in [
                (true, back, DittoIcons::UNDO, "Undo layout"),
                (false, forward, DittoIcons::REDO, "Redo layout"),
            ] {
                icon_button(icon, label, move || edit(ui, |s| s.history(undo)))
                    .enabled(enabled && !dirty);
            }
            if width >= NARROW_HEADER {
                actions(ui, dirty);
            }
        },
    );
    if width < NARROW_HEADER {
        wrap(move || actions(ui, dirty));
    }
}
fn actions(ui: Ui, dirty: bool) {
    button("Edit source files", move || source::open(ui))
        .icon(DittoIcons::CODE)
        .enabled(!dirty);
    button("Export layout YAML", move || export(ui))
        .kind(ButtonKind::Main)
        .icon(icons::SAVE)
        .enabled(!dirty);
}
fn preview(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        let plan = w.plan.clone();
        let matrix = w.matrix;
        let dirty = w.dirty();
        let swapping = w.swap;
        let name = plan
            .board
            .as_ref()
            .map_or_else(|| "Layout only".to_string(), |b| b.name.clone());
        let description = format!(
            "{} keys · {} × {} matrix · {} underglow LEDs",
            plan.keys.len(),
            plan.rows,
            plan.cols,
            plan.edge
        );
        let views = move || {
            segmented_choice(
                vec![Choice::new(false, "Physical"), Choice::new(true, "Matrix")],
                matrix,
                move |matrix: bool| edit(ui, |w| w.matrix = matrix),
            );
        };
        if width >= NARROW_HEADER {
            titled(name, move || {
                text(description.clone()).style(Ditto::types().caption).color(quiet());
                views();
            });
        } else {
            titled(name, views);
            note(description);
        }
        if matrix {
            grid(ui, &w, inside(width));
        } else {
            drawing(ui, &w, inside(width));
        }
        let removable = !dirty && !swapping && plan.keys.len() > 1;
        let tools = move || {
            button("Add key", move || edit(ui, Workspace::add)).icon(DittoIcons::ADD).enabled(!dirty && !swapping);
            button(if swapping {
                    "Cancel swap"
                } else {
                    "Swap matrix positions"
                }, move || edit(ui, |w| w.swap = !w.swap)).icon(if swapping {
                    DittoIcons::CLOSE
                } else {
                    DittoIcons::SWAP_HORIZ
                }).enabled(!dirty);
            button("Remove key", move || {
                    edit(ui, |w| {
                        if let Some(i) = w.index {
                            w.commit(w.plan.remove(i), i)
                        }
                    })
                }).icon(DittoIcons::DELETE).enabled(removable);
        };
        let hint = "Select a second key to exchange row and column addresses. Physical positions stay fixed.";
        if swapping && width >= TWO_COLUMNS {
            row()
                .modifier(wide())
                .item_spacing(Dp(GAP))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    tools();
                    stretch();
                    text(hint).style(Ditto::types().small).color(Ditto::colors().tertiary);
                });
        } else {
            wrap(tools);
        }
        if swapping {
            if width < TWO_COLUMNS {
                note(hint);
            }
        } else {
            note("Select a key to edit it. One key unit is 19.05 mm. Matrix positions start at zero.");
        }
    }).modifier(Modifier::new().width(Dp(width)));
}
/// The keys where they stand on the board.
fn drawing(ui: Ui, w: &Arc<Workspace>, room: f64) {
    let w = w.clone();
    let plan = &w.plan;
    let (dx, dy) = (plan.right - plan.left, plan.bottom - plan.top);
    let unit = (room / dx).clamp(1., LAYOUT_PITCH);
    let gap = (unit * 0.09).clamp(0.5, controls::board::SPACE);
    let left = (room - dx * unit).max(0.) / 2.;
    let height = (unit - gap).max(1.);
    boxed()
        .modifier(size(room, dy * unit))
        .alignment(Alignment::TopStart)
        .children(move || {
            for (i, k) in w.plan.keys.iter().enumerate() {
                let (x, y) = (k.x - w.plan.left, k.y - w.plan.top);
                let m = Modifier::new()
                    .offset(Dp((left + x * unit).round()), Dp((y * unit).round()))
                    .size(Dp((k.w * unit - gap).max(1.)), Dp(height));
                key(ui, &w, i, m, (height / 6.).min(RADIUS), unit >= LETTERED);
            }
        });
}
/// The keys at their row and column.
fn grid(ui: Ui, w: &Arc<Workspace>, room: f64) {
    const HEAD: f64 = MATRIX[0];
    const ROW: f64 = MATRIX[1];
    let w = w.clone();
    let cell = ((room - HEAD) / w.plan.cols as f64 - GAP_XS).max(1.);
    // Too many columns to name each with a word.
    let short = cell < HEAD;
    let head = if short { ROW } else { HEAD };
    let cell = if short {
        ((room - head) / w.plan.cols as f64 - GAP_XS).max(1.)
    } else {
        cell
    };
    let heading = move |name: &str, i: usize| {
        if short {
            i.to_string()
        } else {
            format!("{name} {i}")
        }
    };
    let place = move |row: usize, col: usize| {
        (
            head + GAP_XS + col as f64 * (cell + GAP_XS),
            (row + 1) as f64 * (ROW + GAP_XS) - GAP_XS,
        )
    };
    boxed()
        .modifier(size(room, place(w.plan.rows, 0).1))
        .alignment(Alignment::TopStart)
        .children(move || {
            for col in 0..w.plan.cols {
                let m = Modifier::new()
                    .offset(Dp(place(0, col).0), Dp(0.))
                    .size(Dp(cell), Dp(ROW));
                boxed()
                    .modifier(m)
                    .alignment(Alignment::Center)
                    .children(move || {
                        text(heading("Col", col))
                            .style(Ditto::types().caption)
                            .color(quiet())
                    });
            }
            for row in 0..w.plan.rows {
                let m = Modifier::new()
                    .offset(Dp(0.), Dp(place(row, 0).1))
                    .size(Dp(head), Dp(ROW));
                boxed()
                    .modifier(m)
                    .alignment(Alignment::CenterStart)
                    .children(move || {
                        text(heading("Row", row))
                            .style(Ditto::types().caption)
                            .color(quiet())
                    });
            }
            for (i, k) in w.plan.keys.iter().enumerate() {
                let (x, y) = place(k.row, k.col);
                let m = Modifier::new().offset(Dp(x), Dp(y)).size(Dp(cell), Dp(ROW));
                key(ui, &w, i, m, GAP_S, cell >= LETTERED);
            }
        });
}
fn key(ui: Ui, w: &Workspace, i: usize, m: Modifier, radius: f64, lettered: bool) {
    let k = &w.plan.keys[i];
    let active = w.index == Some(i);
    let (ground, ink) = if active {
        (ACCENT, DARK)
    } else if w.swap {
        (TEAL_BG, ON_TEAL_BG)
    } else if k.fields[8].is_empty() {
        // No light of its own.
        (WELL, INK)
    } else {
        (PIECE, INK)
    };
    let interaction = remember(InteractionState::new);
    let m = m.background_with_shape(state_ground(Some(ground), interaction), rounded(radius));
    let name = k.id.clone();
    boxed()
        .modifier(press(
            m,
            format!("Layout key {} row {} column {}", k.id, k.row, k.col),
            true,
            interaction,
            move || edit(ui, |w| w.choose(i)),
        ))
        .alignment(Alignment::Center)
        .children(move || {
            if lettered {
                text(name.clone())
                    .style(Ditto::types().label)
                    .color(color(ink));
            }
        });
}
/// What each number of a key counts.
fn unit_of(index: usize) -> Option<Measure> {
    (3..=5)
        .contains(&index)
        .then(|| Measure::new("u", ditto::Kind::Other, 1.))
}
fn inputs(ui: Ui, indices: &'static [usize]) {
    let w = current(ui);
    for &i in indices {
        // The unit stands in the field itself.
        let label = w.plan.label(i).trim_end_matches(" (u)");
        let text = w.fields[i].clone();
        let set = move |text: String| {
            edit(ui, |s| {
                s.fields[i] = text;
                s.message = None;
            })
        };
        property_row(label, move || {
            if matches!(i, 0 | 8) {
                let Typed { types, keeps } = draft(&text, set);
                field(text.clone(), move |v: String| keeps(v), label)
                    .modifier(weight(1.))
                    .on_draft(move |v: Option<String>| types(v));
                return;
            }
            // Only the key's place and size may be parts of a whole.
            number_field(
                text.trim().parse().map_or(Shared::Mixed, Shared::Same),
                move |v: f64| set(v.to_string()),
                label,
            )
            .modifier(weight(1.))
            .placeholder("None")
            .unit_optional(unit_of(i))
            .decimals(if (3..=5).contains(&i) { 4 } else { 0 })
            .step(if (3..=5).contains(&i) { 0.25 } else { 1. })
            .on_live(move |v: f64| set(v.to_string()))
            .on_blank(move || set(String::new()));
        });
    }
}
fn inspector(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        titled(
            w.index.map_or_else(
                || "New key".into(),
                |i| format!("Edit {}", w.plan.keys[i].id),
            ),
            || {},
        );
        if let (Some(b), Some(i)) = (&w.plan.board, w.index) {
            let k = &w.plan.keys[i];
            note(format!("Strobe {} · Read {}", b.rows[k.row], b.cols[k.col]));
        }
        if let Some(message) = &w.message {
            outcome(message.clone());
        }
        if w.swap {
            return;
        }
        compost_ui::key(w.epoch, || {
            inputs(ui, &[0, 3, 4]);
            inputs(ui, &[1, 2, 5]);
            let dirty = w.dirty();
            wrap(move || {
                button("Stage key", move || edit(ui, Workspace::stage))
                    .kind(ButtonKind::Main)
                    .enabled(dirty);
                button("Discard", move || {
                    edit(ui, |s| s.select(s.index.unwrap_or(0)))
                })
                .enabled(dirty);
            });
            let matrix_leds = w.plan.matrix_leds;
            section("Key lighting", move || {
                inputs(ui, &[6, 7]);
                if matrix_leds {
                    note("The LED follows the key’s matrix position.");
                } else {
                    inputs(ui, &[8, 9]);
                    inputs(ui, &[10, 11, 12]);
                }
            });
        });
    })
    .modifier(Modifier::new().width(Dp(width)));
}
fn sources(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        note("Work on hardware_layout.yaml separately from keyboard settings. Nothing here changes the connected keyboard or bundled firmware.");
        file_controls(ui, Kind::Layout);
        note("Open the layout first. Then load board.yaml to check matrix pins, bounds and declared LED drivers.");
        file_controls(ui, Kind::Board);
        if w.plan.board.is_none() {
            warn("Matrix size inferred from the keys. Pin bounds are unchecked.");
        } else {
            note("Matrix assignments checked against the board definition.");
            button("Detach board checks", move || {
                edit(ui, |s| s.commit(s.plan.check(None), s.index.unwrap_or(0)))
            }).enabled(!w.dirty());
        }
        note("Export writes a new layout file. YAML comments and formatting are lost. Underglow and other fields are retained. Update matching keymaps before rebuilding your board crate.");
        if w.dirty() {
            warn("Stage or discard the current key to open or export files.");
        }
    }).title("Layout files").modifier(Modifier::new().width(Dp(width)));
}
pub fn show(ui: Ui, width: f64) {
    if current(ui).project.open {
        source::show(ui, width);
        return;
    }
    preview(ui, width);
    beside(
        width,
        TWO_COLUMNS,
        vec![
            (1., std::rc::Rc::new(move |w| inspector(ui, w))),
            (1., std::rc::Rc::new(move |w| sources(ui, w))),
        ],
    );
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
