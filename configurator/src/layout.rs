//! Layout files are separate from the HID editor and its undo stack.
use super::*;
use compost_foundation::modifier::InteractionState;
#[path = "layout_data.rs"]
mod data;
#[path = "source_editor.rs"]
mod source;
use data::{Board, Fields, Plan};
use std::sync::OnceLock;

#[derive(Clone)]
pub(super) struct Workspace {
    preset: usize,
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
pub(super) const BOARD_COUNT: usize = 6;

struct Bundle {
    board: Arc<Board>,
    sources: [&'static str; 3],
}
impl Bundle {
    fn new(board: &'static str, layout: &'static str, keymap: &'static str) -> Self {
        Self {
            board: Arc::new(Board::parse(board).expect("bundled board")),
            sources: [board, layout, keymap],
        }
    }
}
fn bundles() -> &'static [Bundle; BOARD_COUNT] {
    static BOARDS: OnceLock<[Bundle; BOARD_COUNT]> = OnceLock::new();
    BOARDS.get_or_init(|| {
        let ansi = |board| {
            Bundle::new(
                board,
                include_str!("../../gmmk-pro/hardware_layout.yaml"),
                include_str!("../../gmmk-pro/keymap.yaml"),
            )
        };
        let iso = |board| {
            Bundle::new(
                board,
                include_str!("../../gmmk-pro/iso/hardware_layout.yaml"),
                include_str!("../../gmmk-pro/iso/keymap.yaml"),
            )
        };
        [
            Bundle::new(
                isycat::descriptor(0).unwrap(),
                isycat::descriptor(1).unwrap(),
                isycat::descriptor(2).unwrap(),
            ),
            ansi(include_str!("../../gmmk-pro-rev1/board.yaml")),
            iso(include_str!("../../gmmk-pro-rev1/iso/board.yaml")),
            ansi(include_str!("../../gmmk-pro-rev2/board.yaml")),
            iso(include_str!("../../gmmk-pro-rev2/iso/board.yaml")),
            Bundle::new(
                include_str!("../../ak820-pro/board.yaml"),
                include_str!("../../ak820-pro/hardware_layout.yaml"),
                include_str!("../../ak820-pro/keymap.yaml"),
            ),
        ]
    })
}
fn bundled(index: usize) -> Arc<Workspace> {
    let b = &bundles()[index];
    let plan = Plan::load_with_board(b.sources[1], Some(b.board.clone())).expect("bundled layout");
    Arc::new(Workspace {
        preset: index,
        ..Workspace::new(plan)
    })
}

fn switch_board(files: &mut Files, index: usize) {
    let previous = files.layout.as_ref().map_or(0, |w| w.preset);
    if index == previous || index >= BOARD_COUNT {
        return;
    }
    files.layouts[previous] = files.layout.take();
    files.layout = Some(
        files.layouts[index]
            .take()
            .unwrap_or_else(|| bundled(index)),
    );
    files.result[Kind::Layout as usize] = None;
    files.result[Kind::Board as usize] = None;
}

fn template() -> Arc<Workspace> {
    static LOCAL: OnceLock<Arc<Workspace>> = OnceLock::new();
    LOCAL.get_or_init(|| bundled(0)).clone()
}
impl Workspace {
    fn new(plan: Plan) -> Self {
        Self {
            preset: 0,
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
    fn dirty(&self) -> bool {
        self.index
            .is_none_or(|i| self.fields != self.plan.keys[i].fields)
    }
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn edited(&self) -> bool {
        self.dirty() || !self.undo.is_empty() || self.project.edited()
    }
    fn inspector_id(&self) -> (usize, u32) {
        (self.preset, self.epoch)
    }
    fn set_field(&mut self, inspector: (usize, u32), field: usize, value: String) {
        // A field can finish losing focus after the click selected another key.
        // Its live draft was already staged by choose().
        if self.inspector_id() == inspector && self.fields[field] != value {
            self.fields[field] = value;
            self.message = None;
        }
    }
    fn select(&mut self, index: usize) {
        self.index = Some(index);
        self.fields = self.plan.keys[index].fields.clone();
        self.epoch = self.epoch.wrapping_add(1);
        self.swap = false;
        self.message = None;
    }
    fn choose(&mut self, index: usize) {
        if index >= self.plan.keys.len() || (self.index == Some(index) && !self.swap) {
            return;
        }
        if !self.stage() {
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
        self.fields[13] = "1".into();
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
    /// Validate before leaving this key. A failed edit keeps both the fields
    /// and the selection, with the validation error in the inspector.
    fn stage(&mut self) -> bool {
        if !self.dirty() {
            return true;
        }
        let index = self.index.unwrap_or(self.plan.keys.len());
        self.commit(self.plan.edit(self.index, &self.fields), index);
        !self.dirty()
    }
}
// A picker or export can finish after the editor window closes.
fn edit<T: Default>(ui: Ui, f: impl FnOnce(&mut Workspace) -> T) -> T {
    ui.try_with_mut(|s| {
        let files = &mut s.files;
        let w = Arc::make_mut(files.layout.get_or_insert_with(template));
        let before = w.plan.clone();
        let result = f(w);
        if !Arc::ptr_eq(&before, &w.plan) {
            files.result[Kind::Layout as usize] = None;
            files.result[Kind::Board as usize] = None;
        }
        result
    })
    .unwrap_or_default()
}
fn current(ui: Ui) -> Arc<Workspace> {
    ui.with(|s| s.files.layout.clone().unwrap_or_else(template))
}
pub(super) fn staged(ui: Ui) -> Option<Arc<Workspace>> {
    edit(ui, Workspace::stage).then(|| current(ui))
}
pub(super) fn load(
    ui: Ui,
    previous: &Workspace,
    kind: Kind,
    name: &str,
    data: &[u8],
) -> Result<String> {
    let input = std::str::from_utf8(data).map_err(|_| "Expected UTF-8 YAML.")?;
    if kind == Kind::Board && previous.project.open {
        return source::load(ui, previous, name, input);
    }
    let next = if kind == Kind::Board {
        previous.plan.check(Some(Arc::new(Board::parse(input)?)))?
    } else {
        Plan::load(input)?
    };
    next.export()?;
    let mut result = Err("Layout changed while opening the file. Your edits were kept.".into());
    edit(ui, |w| {
        if !w.project.open && !w.dirty() && Arc::ptr_eq(&previous.plan, &w.plan) {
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
    let Some(state) = staged(ui) else {
        return;
    };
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
                actions(ui);
            }
        },
    );
    if width < NARROW_HEADER {
        wrap(move || actions(ui));
    }
}
fn actions(ui: Ui) {
    button("Edit source files", move || {
        if edit(ui, Workspace::stage) {
            source::open(ui);
        }
    })
    .icon(DittoIcons::CODE);
    button("Export layout YAML", move || export(ui))
        .kind(ButtonKind::Main)
        .icon(icons::SAVE);
}
fn preview(ui: Ui, width: f64) {
    card(move || {
        let w = current(ui);
        let plan = w.plan.clone();
        let matrix = w.matrix;
        let dirty = w.dirty();
        let swapping = w.swap;
        let preset = w.preset;
        let select = move || {
            select_field(
                bundles().iter().enumerate().map(|(i, b)| Pickable::new(i, b.board.name.clone())).collect(),
                preset,
                move |index: usize| ui.with_mut(|s| switch_board(&mut s.files, index)),
                "Offline board",
            ).modifier(Modifier::new().width(Dp(inside(width).clamp(1., 260.))));
        };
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
        if width >= TWO_COLUMNS {
            row()
                .modifier(wide())
                .item_spacing(Dp(GAP))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    select();
                    text(description.clone()).modifier(weight(1.)).style(Ditto::types().caption).color(quiet());
                    views();
                });
        } else {
            wrap(move || { select(); views(); });
            note(description);
        }
        if let Some(board) = &plan.board && board.name != bundles()[preset].board.name {
            note(format!("Checking against {}", board.name));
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
                let place = |rect: data::Rect| {
                    let (x, y) = (rect.x - w.plan.left, rect.y - w.plan.top);
                    Modifier::new()
                        .offset(Dp((left + x * unit).round()), Dp((y * unit).round()))
                        .size(
                            Dp((rect.w * unit - gap).max(1.)),
                            Dp((rect.h * unit - gap).max(1.)),
                        )
                };
                key(
                    ui,
                    &w,
                    i,
                    place(k.primary),
                    k.secondary.map(place),
                    (height / 6.).min(RADIUS),
                    unit >= LETTERED,
                );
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
                key(ui, &w, i, m, None, GAP_S, cell >= LETTERED);
            }
        });
}
fn key(
    ui: Ui,
    w: &Workspace,
    i: usize,
    m: Modifier,
    second: Option<Modifier>,
    radius: f64,
    lettered: bool,
) {
    let k = &w.plan.keys[i];
    let active = w.index == Some(i);
    let colors = Ditto::colors();
    let (ground, ink) = if active {
        (colors.primary, colors.on_primary)
    } else if w.swap {
        (colors.tertiary_container, colors.on_tertiary_container)
    } else if k.fields[8].is_empty() {
        // No light of its own.
        (colors.well, colors.on_surface)
    } else {
        (colors.raised, colors.on_surface)
    };
    let interaction = remember(InteractionState::new);
    if let Some(m) = second {
        boxed()
            .modifier(press(
                grounded(m, ground, interaction, radius),
                format!("Layout key {} extension", k.id),
                true,
                interaction,
                move || edit(ui, |w| w.choose(i)),
            ))
            .children(|| {});
    }
    let m = grounded(m, ground, interaction, radius);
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
                    .color(ink)
                    .lines(1);
            }
        });
}
/// What each number of a key counts.
fn is_dimension(index: usize) -> bool {
    matches!(index, 3..=5 | 13..=17)
}
fn unit_of(index: usize) -> Option<Measure> {
    is_dimension(index).then(|| Measure::new("u", ditto::Kind::Length, 0.01905))
}
fn inputs(ui: Ui, indices: &'static [usize]) {
    let w = current(ui);
    let inspector = w.inspector_id();
    for &i in indices {
        // The unit stands in the field itself.
        let label = w.plan.label(i).trim_end_matches(" (u)");
        let text = w.fields[i].clone();
        let set = move |text: String| edit(ui, |s| s.set_field(inspector, i, text));
        property_row(label, move || {
            if matches!(i, 0 | 8) {
                let Typed { types, keeps } = draft(&text, set);
                field(text.clone(), move |v: String| keeps(v), label)
                    .modifier(weight(1.))
                    .on_enter(leave_field)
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
            .on_enter(leave_field)
            .unit_optional(unit_of(i))
            .decimals(if is_dimension(i) { 4 } else { 0 })
            .step(if is_dimension(i) { 0.25 } else { 1. })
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
        compost_ui::key(w.inspector_id(), || {
            inputs(ui, &[0, 3, 4]);
            inputs(ui, &[1, 2]);
            inputs(ui, &[5, 13]);
            let shape = remember(|| w.fields[14..].iter().any(|s| !s.is_empty()));
            if shape.get() {
                inputs(ui, &[14, 15]);
                inputs(ui, &[16, 17]);
                button("Remove second rectangle", move || {
                    edit(ui, |w| w.fields[14..].fill(String::new()));
                    shape.set(false);
                });
            } else {
                button("Add second rectangle", move || shape.set(true)).icon(DittoIcons::ADD);
            }
            let dirty = w.dirty();
            wrap(move || {
                button("Stage key", move || {
                    edit(ui, Workspace::stage);
                })
                .kind(ButtonKind::Main)
                .enabled(dirty);
                button("Discard", move || {
                    edit(ui, |s| s.select(s.index.unwrap_or(0)))
                })
                .enabled(dirty);
            });
            let matrix_leds = w.plan.matrix_leds;
            titled("Key lighting", || {});
            inputs(ui, &[6, 7]);
            if matrix_leds {
                note("The LED follows the key’s matrix position.");
            } else {
                inputs(ui, &[8, 9]);
                inputs(ui, &[10, 11, 12]);
            }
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
    fn preview_switching_keeps_each_draft_and_undo_history() {
        let mut files = Files::default();
        for (i, count) in [87, 83, 84, 83, 84, 82].into_iter().enumerate() {
            switch_board(&mut files, i);
            let w = Arc::make_mut(files.layout.get_or_insert_with(template));
            assert_eq!(w.preset, i);
            assert_eq!(w.plan.keys.len(), count);
            assert_eq!(w.plan.board.as_ref().unwrap().name, bundles()[i].board.name);
            let first = format!("first_{i}");
            w.fields[0] = first.clone();
            w.stage();
            assert_eq!(w.plan.keys[0].id, first);
            w.fields[0] = format!("draft_{i}");
        }
        for i in 0..BOARD_COUNT {
            switch_board(&mut files, i);
            let w = Arc::make_mut(files.layout.as_mut().unwrap());
            assert_eq!(w.fields[0], format!("draft_{i}"));
            assert_eq!(w.plan.keys[0].id, format!("first_{i}"));
            w.select(0);
            w.history(true);
            assert_eq!(w.plan.keys[0].id, bundled(i).plan.keys[0].id);
            assert!(w.undo.is_empty());
        }
    }

    #[test]
    fn iso_enter_is_one_switch_with_two_rectangles() {
        for i in [2, 4] {
            let w = bundled(i);
            let plan = &w.plan;
            let enter = plan.keys.iter().position(|k| k.id == "enter").unwrap();
            let k = &plan.keys[enter];
            assert_eq!(k.primary.h, 2.);
            let top = k.secondary.unwrap();
            assert_eq!((top.x, top.y, top.w, top.h), (13.5, 2.25, 1.5, 1.));
            let mut fields = k.fields.clone();
            fields[14] = "-0.5".into();
            assert!(
                plan.edit(Some(enter), &fields)
                    .unwrap_err()
                    .contains("overlaps")
            );
            fields[14] = "-0.125".into();
            fields[16] = "1.375".into();
            let next = plan.edit(Some(enter), &fields).unwrap();
            let loaded =
                Plan::load_with_board(&next.export().unwrap(), plan.board.clone()).unwrap();
            assert_eq!(loaded.keys[enter].fields, fields);
            assert_eq!(loaded.keys[enter].secondary.unwrap().x, 13.625);
            for idx in [13, 16, 17] {
                let mut invalid = fields.clone();
                invalid[idx] = "0".into();
                assert!(plan.edit(Some(enter), &invalid).is_err());
            }
        }
    }

    #[test]
    fn additional_board_layouts_keep_driver_wiring_and_unlit_knobs() {
        for (board, source, count, matrix) in [
            (
                include_str!("../../gmmk-pro-rev1/board.yaml"),
                include_str!("../../gmmk-pro/hardware_layout.yaml"),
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
    fn late_focus_loss_cannot_overwrite_the_next_key_or_clear_an_error() {
        let mut w = Workspace::new(Plan::load(PAIR).unwrap());
        let first = w.inspector_id();
        w.set_field(first, 0, "b".into());
        w.choose(1);
        w.set_field(first, 0, "b".into());
        assert!(matches!(w.message, Some(Err(_))));
        w.set_field(first, 0, "alpha".into());
        w.choose(1);
        w.set_field(first, 0, "alpha".into());
        w.set_field(first, 5, "0.75".into());
        assert_eq!(w.fields[0], "b");
        assert!(!w.dirty());
        w.history(true);
        assert_eq!(w.plan.keys[0].id, "a");
    }
    #[test]
    fn generic_layout_staging_and_history() {
        let mut w = Workspace::new(Plan::load(PAIR).unwrap());
        w.fields[0] = "alpha".into();
        w.fields[5] = "0.75".into();
        w.choose(1);
        assert!(!w.dirty() && w.index == Some(1));
        assert_eq!(w.undo.len(), 1);
        w.history(true);
        assert_eq!(w.plan.keys[0].id, "a");
        w.history(false);
        w.swap = true;
        w.choose(0);
        let yaml = w.plan.export().unwrap();
        assert!(yaml.contains("extra: 7"));
        let parsed = Plan::load(&yaml).unwrap();
        assert_eq!(
            (
                &parsed.keys[0].id[..],
                parsed.keys[0].col,
                parsed.keys[0].primary.w
            ),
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
    fn new_keys_and_invalid_values_when_choosing() {
        let mut w = Workspace::new(Plan::load(PAIR).unwrap());
        w.add();
        w.fields[0] = "a".into();
        w.choose(1);
        assert_eq!(w.index, None);
        assert!(w.undo.is_empty());
        assert_eq!(w.fields[0], "a");
        assert!(matches!(w.message, Some(Err(ref msg)) if msg.contains("already in use")));
        w.fields[0] = "third".into();
        w.choose(1);
        assert_eq!(w.index, Some(1));
        assert_eq!(w.plan.keys[2].id, "third");
        w.history(true);
        assert_eq!(w.plan.keys.len(), 2);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn file_actions_stage_before_the_picker_and_reject_stale_reads() {
        let view = compost_ui::testing::UiTest::new();
        let mut editor = Editor::default();
        editor.files.layout = Some(Arc::new(Workspace::new(Plan::load(PAIR).unwrap())));
        let ui = view.state(editor);
        view.run(|| {
            edit(ui, |w| w.fields[0] = "b".into());
            assert!(staged(ui).is_none());
            assert!(current(ui).undo.is_empty());
            edit(ui, |w| w.fields[0] = "alpha".into());
            let first = staged(ui).unwrap();
            let exported = first.plan.export().unwrap();
            assert_eq!(Plan::load(&exported).unwrap().keys[0].id, "alpha");
            assert_eq!(first.undo.len(), 1);
            edit(ui, |w| w.fields[0] = "beta".into());
            let second = staged(ui).unwrap();
            let load_pair = |w: &Workspace| load(ui, w, Kind::Layout, "pair.yaml", PAIR.as_bytes());
            assert!(load_pair(&first).is_err());
            assert_eq!(current(ui).plan.keys[0].id, "beta");
            load_pair(&second).unwrap();
            assert_eq!(current(ui).plan.keys[0].id, "a");
            history(ui, true);
            assert_eq!(current(ui).plan.keys[0].id, "beta");
            history(ui, true);
            assert_eq!(current(ui).plan.keys[0].id, "alpha");
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn clicking_a_key_stages_focused_fields_and_undo_restores_the_edit() {
        use compost_ui::{
            PxPosition,
            testing::UiTest,
            winit::keyboard::{ModifiersState, NamedKey},
        };
        let view = UiTest::new().viewport(1440, 1200).scale_factor(1.);
        let mut e = Editor::default();
        e.navigate(Page::Layout);
        e.files.layout = Some(Arc::new(Workspace::new(Plan::load(PAIR).unwrap())));
        e.files.last[Kind::Layout as usize] = Some(env!("CARGO_MANIFEST_DIR").into());
        let ui = view.state(e);
        let mut view = view.content(move || crate::window_checks::fixture(ui));
        view.frames(8);
        let click = |v: &mut UiTest, label: &str| {
            let tree = v.accessibility_snapshot().unwrap();
            let b = tree
                .nodes
                .iter()
                .filter(|(_, n)| n.label() == Some(label))
                .filter_map(|(_, n)| n.bounds())
                .max_by_key(|r| r.width() as u32)
                .unwrap_or_else(|| panic!("missing {label}"));
            v.click_at(PxPosition::from_f32_xy(
                b.x0.midpoint(b.x1) as f32,
                b.y0.midpoint(b.y1) as f32,
            ));
            v.frames(6);
        };
        let write = |v: &mut UiTest, field: &str, value: &str| {
            click(v, field);
            if field == "Key ID" {
                v.press_key(NamedKey::Home);
                v.set_key_modifiers(ModifiersState::SHIFT);
                v.press_key(NamedKey::End);
                v.set_key_modifiers(ModifiersState::empty());
            }
            v.inject_text(value);
            v.frames(4);
        };
        let state = |v: &UiTest| v.run(|| current(ui));
        let second = "Layout key b row 0 column 1";
        write(&mut view, "Width", "0.75");
        click(&mut view, second);
        assert_eq!(state(&view).index, Some(1));
        assert_eq!(state(&view).plan.keys[0].primary.w, 0.75);
        click(&mut view, "Undo layout");
        assert_eq!(state(&view).plan.keys[0].primary.w, 1.);
        assert!(state(&view).undo.is_empty());
        click(&mut view, "Layout key a row 0 column 0");
        write(&mut view, "Width", "2");
        click(&mut view, second);
        assert_eq!(state(&view).index, Some(0));
        assert_eq!(state(&view).fields[5], "2");
        assert!(matches!(state(&view).message, Some(Err(ref msg)) if msg.contains("overlaps")));
        click(&mut view, "Discard");
        write(&mut view, "Key ID", "b");
        assert_eq!(state(&view).fields[0], "b");
        click(&mut view, second);
        let invalid = state(&view);
        assert_eq!(invalid.index, Some(0));
        assert_eq!(invalid.fields[0], "b");
        assert!(invalid.undo.is_empty());
        assert!(matches!(invalid.message, Some(Err(ref msg)) if msg.contains("already in use")));
        for action in [
            "Open hardware layout",
            "Check against board.yaml",
            "Export layout YAML",
            "Edit source files",
        ] {
            click(&mut view, action);
            assert!(!view.run(|| ui.with(|s| s.files.choosing_file())));
            assert!(!state(&view).project.open);
            assert_eq!(state(&view).fields[0], "b");
        }
        click(&mut view, "Discard");
        assert!(!state(&view).dirty());
        write(&mut view, "Key ID", "alpha");
        click(&mut view, second);
        assert_eq!(state(&view).index, Some(1));
        assert_eq!(state(&view).plan.keys[0].id, "alpha");
        assert_eq!(state(&view).fields[0], "b");
        assert!(!state(&view).dirty());
        write(&mut view, "Key ID", "beta");
        click(&mut view, "Open hardware layout");
        for _ in 0..100 {
            if view.run(|| ui.with(|s| s.files.choosing_file())) {
                break;
            }
            view.frames(2);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        view.frames(10);
        assert!(view.run(|| ui.with(|s| s.files.choosing_file())));
        assert_eq!(state(&view).plan.keys[1].id, "beta");
        click(&mut view, "Cancel");
        assert!(!view.run(|| ui.with(|s| s.files.choosing_file())));
        assert_eq!(state(&view).plan.keys[1].id, "beta");
        click(&mut view, "Undo layout");
        assert_eq!(state(&view).plan.keys[1].id, "b");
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

#[cfg(all(test, not(target_family = "wasm")))]
mod rendering {
    use super::*;

    #[compost]
    fn editor() {
        let ui = remember(Editor::default);
        ditto_theme(move || {
            column().modifier(wide()).children(move || {
                preview(ui, 1040.);
                inspector(ui, 1040.);
            });
        });
    }

    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn select_iso_enter_extension() {
        use compost_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, headless::HeadlessConfig,
        };
        let mut renderer = EntryPoint::new(editor)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 1040,
                height: 1300,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(4);
        for action in [
            "Offline board",
            "GMMK Pro rev2 ISO",
            "Layout key enter extension",
        ] {
            let tree = renderer.inspect_components();
            let bounds = |name: &str| {
                tree.matching_label(name)
                    .filter_map(|n| n.bounds())
                    .last()
                    .unwrap_or_else(|| panic!("Missing {name}"))
            };
            let b = bounds(action);
            let x = if action.ends_with("extension") {
                let enter = bounds("Layout key enter row 10 column 4");
                assert!(b.x < enter.x && enter.height > b.height * 1.9);
                (b.x + enter.x) * 0.5
            } else {
                b.x + b.width * 0.5
            };
            let at = PxPosition::from_f32_xy(x, b.y + b.height * 0.5);
            renderer.pointer_move(MOUSE_POINTER_ID, at);
            renderer.pointer_press(MOUSE_POINTER_ID, at, PressKeyEventType::Left);
            renderer.step_frame();
            renderer.pointer_release(MOUSE_POINTER_ID, at, PressKeyEventType::Left);
            renderer.render_frames(8);
        }
        assert!(
            renderer
                .inspect_components()
                .matching_label("Remove second rectangle")
                .next()
                .is_some()
        );
    }
}
