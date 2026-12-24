//! The number field: drag it, press it to type or work something out, or step
//! it with the arrows.
use super::*;
use compost_components::{
    canvas::{DrawScope, draw_behind},
    md3::text_field::text_field,
};
use compost_ui::modifier::CursorModifierExt as _;
use compost_ui::{
    CursorEventContent as Event, FocusRequester, KeyboardInput, KeyboardInputModifierNode,
    PointerInput, PointerInputModifierNode, PressKeyEventType,
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
        window::CursorIcon,
    },
};

type Set = Arc<dyn Fn(u32, Arc<()>) + Send + Sync>;
const TYPING_PAUSE: std::time::Duration = std::time::Duration::from_millis(300);
/// How far a press may wander before it is a drag.
const SLOP: f64 = 3.;

#[derive(Clone)]
struct Pull {
    pointer: compost_ui::PointerId,
    x: f32,
    from: u32,
    fine: bool,
    gesture: Option<Arc<()>>,
}
struct Scrub {
    value: u32,
    bounds: [u32; 3],
    /// A strip goes to where it is pressed. A field moves by the distance.
    jump: bool,
    set: Set,
    pressed: Arc<dyn Fn() + Send + Sync>,
    pull: State<Option<Pull>>,
    focus: FocusRequester,
}
fn snap(value: f64, [min, max, step]: [u32; 3]) -> u32 {
    let (low, high, step) = (f64::from(min), f64::from(max), f64::from(step.max(1)));
    if value >= high {
        return max;
    }
    ((low + ((value - low) / step).round() * step).clamp(low, high)) as u32
}
/// The value after an arrow key. Shift takes ten steps, Alt a tenth.
fn stepped(value: u32, up: bool, shift: bool, alt: bool, [min, max, step]: [u32; 3]) -> u32 {
    let by = if shift {
        step * 10
    } else if alt {
        (step / 10).max(1)
    } else {
        step
    };
    if up {
        value.saturating_add(by).clamp(min, max)
    } else {
        value.saturating_sub(by).clamp(min, max)
    }
}
fn arrow(key: &Key, sideways: bool) -> Option<bool> {
    match key {
        Key::Named(NamedKey::ArrowUp) => Some(true),
        Key::Named(NamedKey::ArrowDown) => Some(false),
        Key::Named(NamedKey::ArrowRight) if sideways => Some(true),
        Key::Named(NamedKey::ArrowLeft) if sideways => Some(false),
        _ => None,
    }
}
impl PointerInputModifierNode for Scrub {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        let width = input.computed_data.width.to_f32().max(1.);
        let [min, max, _] = self.bounds;
        let span = f64::from(max - min);
        for event in input.pointer_changes {
            let Some(pos) = event.position() else {
                if matches!(event.content, Event::Cancelled(_)) {
                    self.pull.set(None);
                }
                continue;
            };
            match event.content {
                Event::Pressed(PressKeyEventType::Left) => {
                    let mut pull = Pull {
                        pointer: event.pointer_id,
                        x: pos.x,
                        from: self.value,
                        fine: false,
                        gesture: None,
                    };
                    self.focus.request_focus();
                    if self.jump
                        && let Some(local) = input.cursor_position_rel
                    {
                        let at = f64::from((local.x / width).clamp(0., 1.));
                        let gesture = Arc::new(());
                        pull.from = snap(f64::from(min) + at * span, self.bounds);
                        (self.set)(pull.from, gesture.clone());
                        pull.gesture = Some(gesture);
                    }
                    self.pull.set(Some(pull));
                    event.consume();
                }
                Event::Moved(_) => {
                    let Some(mut pull) = self.pull.get() else {
                        continue;
                    };
                    if pull.pointer != event.pointer_id {
                        continue;
                    }
                    let fine = input.key_modifiers.shift_key();
                    if pull.gesture.is_none() {
                        if (pos.x - pull.x).abs() < Dp(SLOP).to_pixels_f32() {
                            continue;
                        }
                        pull.gesture = Some(Arc::new(()));
                        pull.fine = fine;
                    } else if pull.fine != fine {
                        // Start again from here, so the value doesn't leap.
                        pull.x = pos.x;
                        pull.from = self.value;
                        pull.fine = fine;
                    }
                    let scale = if fine { 0.1 } else { 1. };
                    let value =
                        f64::from(pull.from) + f64::from((pos.x - pull.x) / width) * span * scale;
                    let next = snap(value, self.bounds);
                    if next != self.value
                        && let Some(gesture) = pull.gesture.clone()
                    {
                        (self.set)(next, gesture);
                    }
                    self.pull.set(Some(pull));
                    event.consume();
                }
                Event::Released(_) | Event::Cancelled(_) => {
                    let Some(pull) = self.pull.get() else {
                        continue;
                    };
                    self.pull.set(None);
                    if pull.gesture.is_none() && matches!(event.content, Event::Released(_)) {
                        (self.pressed)();
                    }
                    event.consume();
                }
                _ => {}
            }
        }
    }
}
struct Keys {
    value: u32,
    bounds: [u32; 3],
    set: Set,
    sideways: bool,
    pull: Option<State<Option<Pull>>>,
    enter: Arc<dyn Fn() + Send + Sync>,
    escape: Option<Arc<dyn Fn() + Send + Sync>>,
}
impl KeyboardInputModifierNode for Keys {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let mods = input.key_modifiers;
        if mods.control_key() || mods.super_key() {
            return;
        }
        input.keyboard_events.retain(|event| {
            let pressed = event.state == ElementState::Pressed;
            if let Some(up) = arrow(&event.logical_key, self.sideways) {
                if pressed {
                    let next = stepped(
                        self.value,
                        up,
                        mods.shift_key(),
                        mods.alt_key(),
                        self.bounds,
                    );
                    if next != self.value {
                        (self.set)(next, Arc::new(()));
                    }
                }
                return false;
            }
            match event.logical_key {
                Key::Named(NamedKey::Enter) if self.sideways => {
                    if pressed {
                        (self.enter)();
                    }
                    false
                }
                Key::Named(NamedKey::Escape) => {
                    if let Some(pull) = self.pull.and_then(|p| p.get()) {
                        if let Some(gesture) = pull.gesture {
                            (self.set)(pull.from, gesture);
                        }
                        if let Some(state) = self.pull {
                            state.set(None);
                        }
                        return false;
                    }
                    let Some(escape) = &self.escape else {
                        return true;
                    };
                    if pressed {
                        escape();
                    }
                    false
                }
                _ => true,
            }
        });
    }
}
/// Adds dragging and stepping to a control that shows a value in a range.
pub(super) fn scrub(
    m: Modifier,
    name: String,
    value: u32,
    bounds: [u32; 3],
    jump: bool,
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
    pressed: impl Fn() + Send + Sync + 'static,
) -> Modifier {
    use compost_foundation::modifier::SemanticsArgs;
    let focus = remember(FocusRequester::new).get();
    let pull = remember(|| None::<Pull>);
    let set: Set = Arc::new(set);
    let pressed: Arc<dyn Fn() + Send + Sync> = Arc::new(pressed);
    m.semantics(SemanticsArgs {
        role: Some(compost_ui::accesskit::Role::Slider),
        label: Some(name),
        numeric_value: Some(value.into()),
        numeric_range: Some((bounds[0].into(), bounds[1].into())),
        numeric_value_step: Some(bounds[2].into()),
        focusable: true,
        ..Default::default()
    })
    .hover_cursor_icon(CursorIcon::EwResize)
    .focus_requester(focus)
    .focusable()
    .push_keyboard_input(Keys {
        value,
        bounds,
        set: set.clone(),
        sideways: true,
        pull: Some(pull),
        enter: pressed.clone(),
        escape: None,
    })
    .push_pointer_input(Scrub {
        value,
        bounds,
        jump,
        set,
        pressed,
        pull,
        focus,
    })
}

/// A field that fills like a slider over its range.
pub fn number(
    m: Modifier,
    name: String,
    value: u32,
    bounds: [u32; 3],
    unit: &'static str,
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
) {
    build(m, name, value, bounds, unit, true, set)
}
/// The same field without its fill, beside a strip that already shows it.
pub(super) fn plain(
    m: Modifier,
    name: String,
    value: u32,
    bounds: [u32; 3],
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
) {
    build(m, name, value, bounds, "", false, set)
}
fn build(
    m: Modifier,
    name: String,
    value: u32,
    bounds: [u32; 3],
    unit: &'static str,
    filled: bool,
    set: impl Fn(u32, Arc<()>) + Send + Sync + 'static,
) {
    let set: Set = Arc::new(set);
    boxed().modifier(m.height(Dp(FIELD))).children(move || {
        let typing = remember(|| false);
        if typing.get() {
            typed(name.clone(), value, bounds, unit, set.clone(), typing);
            return;
        }
        let [min, max, _] = bounds;
        let at = (value.clamp(min, max) - min) as f32 / (max - min).max(1) as f32;
        let hover = remember(InteractionState::new);
        let edge = if hover.with(|s| s.is_hovered()) {
            color(OUTLINE)
        } else {
            Color::TRANSPARENT
        };
        let slide = set.clone();
        let ground = scrub(
            wide()
                .height(Dp(FIELD))
                .hoverable(hover, true)
                .background_with_shape(color(WELL), rounded(RADIUS))
                .border_with_shape(Dp(HAIR), edge, rounded(RADIUS)),
            name.clone(),
            value,
            bounds,
            false,
            move |v, g| slide(v, g),
            move || typing.set(true),
        );
        let ground = draw_behind(ground, move |scope: DrawScope| {
            let px = |v: f64| Dp(v).to_pixels_f32();
            let inset = px(2.);
            let width = (scope.width - 2. * inset) * at;
            if !filled || width <= 0. {
                return;
            }
            let height = scope.height - 2. * inset;
            let radius = px(RADIUS - 2.).min(width / 2.);
            scope.draw_round_rect(
                [inset, inset],
                [width, height],
                radius,
                faint(ACCENT_BG, 0.52),
            );
            if width >= px(GAP) {
                let foot = px(2.);
                scope.draw_rect(
                    [inset + radius / 2., inset + height - foot],
                    [width - radius / 2., foot],
                    color(ACCENT),
                );
            }
        });
        row()
            .modifier(ground.padding_symmetric(Dp(GAP), Dp(0.)))
            .item_spacing(Dp(if tight(unit) { 0. } else { 2. }))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                line(value.to_string(), BODY, INK);
                unit_of(unit);
            });
    });
}
fn tight(unit: &str) -> bool {
    matches!(unit.trim(), "%" | "°" | "×")
}
fn unit_of(unit: &'static str) {
    if !unit.trim().is_empty() {
        line(unit.trim(), Type(BODY.0 * 0.9, BODY.1, 400), MUTED);
    }
}
fn typed(
    name: String,
    value: u32,
    bounds: [u32; 3],
    unit: &'static str,
    set: Set,
    typing: State<bool>,
) {
    type Controller = compost_components::md3::text_input::TextInputController;
    let original = remember(|| value).get();
    let gesture = remember(|| Arc::new(())).get();
    let draft = remember(|| value.to_string());
    let wrong = remember(|| false);
    let entered = remember(|| false);
    let controller = remember(|| {
        let mut c = Controller::new(Dp(BODY.0), Some(Dp(BODY.1)));
        let text = value.to_string();
        c.set_text_with_selection(&text, 0, text.len());
        c
    });
    compost_ui::launch_once(async move {
        compost_ui::with_frame_time(|_| ()).await;
        controller.with(|c| c.request_focus());
    });
    let read = move |s: &str| {
        work_out(s, unit.trim())
            .map(|v| (v.round() as i64).clamp(bounds[0].into(), bounds[1].into()) as u32)
    };
    // The keyboard preview follows the typing after a short pause.
    let follow = set.clone();
    let follow_gesture = gesture.clone();
    compost_ui::launch(draft.get(), async move {
        use compost_ui::time::{frame_time, sleep_until};
        sleep_until(frame_time() + TYPING_PAUSE).await;
        if let Some(next) = read(&draft.get())
            && next != value
        {
            follow(next, follow_gesture);
        }
    });
    let commit: Arc<dyn Fn() + Send + Sync> = {
        let (set, gesture) = (set.clone(), gesture.clone());
        Arc::new(move || match read(&draft.get()) {
            Some(next) => {
                if next != value {
                    set(next, gesture.clone());
                }
                typing.set(false);
            }
            None => wrong.set(true),
        })
    };
    let restore: Arc<dyn Fn() + Send + Sync> = {
        let (set, gesture) = (set.clone(), gesture.clone());
        Arc::new(move || {
            if value != original {
                set(original, gesture.clone());
            }
            typing.set(false);
        })
    };
    let step = {
        let set = set.clone();
        move |next: u32, _: Arc<()>| {
            set(next, gesture.clone());
            draft.set(next.to_string());
            wrong.set(false);
            controller.with_mut(|c| {
                let text = next.to_string();
                c.set_text_with_selection(&text, 0, text.len());
            });
        }
    };
    let leave = (commit.clone(), restore.clone());
    let ring = color(if wrong.get() { ERROR } else { ACCENT });
    boxed()
        .modifier(
            wide()
                .on_focus_changed(move |focus: compost_ui::FocusState| {
                    if focus.has_focus() {
                        entered.set(true);
                    } else if entered.get() {
                        // Leaving commits. A sum that can't be read goes back.
                        if read(&draft.get()).is_some() {
                            (leave.0)()
                        } else {
                            (leave.1)()
                        }
                    }
                })
                .push_keyboard_preview_input(Keys {
                    value: read(&draft.get()).unwrap_or(value),
                    bounds,
                    set: Arc::new(step),
                    sideways: false,
                    pull: None,
                    enter: Arc::new(|| {}),
                    escape: Some(restore),
                }),
        )
        .children(move || {
            let commit = commit.clone();
            text_field()
                .modifier(wide().height(Dp(FIELD)))
                .controller(controller)
                .min_width(Dp(0.))
                .min_height(Dp(FIELD))
                .style(BODY.style())
                .padding(Dp(VALUE_PAD))
                .horizontal_padding(Dp(GAP))
                .show_indicator(false)
                .background_color(color(WELL))
                .focus_background_color(color(WELL))
                .focus_border_color(ring)
                .focus_border_width(Dp(EDGE))
                .text_color(color(INK))
                .shape(rounded(RADIUS))
                .accessibility_label(name.clone())
                .suffix(move || unit_of(unit))
                .on_change(move |s: String| {
                    draft.set(s.clone());
                    wrong.set(false);
                    s
                })
                .on_submit(move || commit());
        });
}

/// Work out a sum. Units of the same kind as the field's are converted.
pub fn work_out(input: &str, unit: &str) -> Option<f64> {
    let mut parser = Sum {
        rest: input.trim(),
        unit,
        depth: 0,
    };
    let value = parser.sum()?;
    (parser.rest.trim().is_empty() && value.is_finite()).then_some(value)
}
struct Sum<'a> {
    rest: &'a str,
    unit: &'a str,
    depth: u8,
}
impl Sum<'_> {
    fn take(&mut self, options: &[char]) -> Option<char> {
        self.rest = self.rest.trim_start();
        let c = self.rest.chars().next().filter(|c| options.contains(c))?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }
    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > 32 {
            return None;
        }
        let mut value = self.product()?;
        while let Some(op) = self.take(&['+', '-', '−', '–']) {
            let next = self.product()?;
            value += if op == '+' { next } else { -next };
        }
        self.depth -= 1;
        Some(value)
    }
    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        while let Some(op) = self.take(&['*', '×', '/', '÷']) {
            let next = self.signed()?;
            if matches!(op, '*' | '×') {
                value *= next
            } else {
                value /= next
            }
        }
        Some(value)
    }
    fn signed(&mut self) -> Option<f64> {
        let mut sign = 1.;
        while let Some(op) = self.take(&['+', '-', '−']) {
            if op != '+' {
                sign = -sign
            }
        }
        let base = self.value()?;
        let value = if self.take(&['^']).is_some() {
            self.depth += 1;
            if self.depth > 32 {
                return None;
            }
            let power = self.signed()?;
            self.depth -= 1;
            base.powf(power)
        } else {
            base
        };
        Some(sign * value)
    }
    fn word(&mut self) -> &str {
        self.rest = self.rest.trim_start();
        let end = self
            .rest
            .find(|c: char| !c.is_alphabetic() && c != '%' && c != '°')
            .unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        word
    }
    fn value(&mut self) -> Option<f64> {
        if self.take(&['(']).is_some() {
            let value = self.sum()?;
            self.take(&[')'])?;
            return Some(value);
        }
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_digit() && c != '.' && c != ',')
            .unwrap_or(self.rest.len());
        if end == 0 {
            let name = self.word().to_ascii_lowercase();
            if matches!(name.as_str(), "pi" | "π") {
                return Some(std::f64::consts::PI);
            }
            if !matches!(name.as_str(), "sqrt" | "min" | "max" | "abs" | "round") {
                return None;
            }
            self.take(&['('])?;
            let mut value = self.sum()?;
            // A comma is also a decimal mark, so a list may use semicolons.
            while matches!(name.as_str(), "min" | "max") && self.take(&[',', ';']).is_some() {
                let next = self.sum()?;
                value = if name == "min" {
                    value.min(next)
                } else {
                    value.max(next)
                };
            }
            self.take(&[')'])?;
            return Some(match name.as_str() {
                "sqrt" => value.sqrt(),
                "abs" => value.abs(),
                "round" => value.round(),
                _ => value,
            });
        }
        let (digits, rest) = self.rest.split_at(end);
        // In max(3, 5) the comma ends the number.
        let trimmed = digits.trim_end_matches(',');
        let kept = rest.len() + digits.len() - trimmed.len();
        self.rest = &self.rest[self.rest.len() - kept..];
        let value: f64 = trimmed.replace(',', ".").parse().ok()?;
        let before = self.rest;
        let unit = self.unit;
        let written = self.word().to_ascii_lowercase();
        if written.is_empty() {
            self.rest = before;
            return Some(value);
        }
        if written.eq_ignore_ascii_case(unit) {
            return Some(value);
        }
        let seconds = |u: &str| {
            Some(match u {
                "us" | "µs" => 1e-6,
                "ms" => 1e-3,
                "s" => 1.,
                "min" => 60.,
                _ => return None,
            })
        };
        Some(value * seconds(&written)? / seconds(unit)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_units_and_mistakes() {
        for (input, unit, expected) in [
            ("200", "ms", 200.),
            ("200 ms", "ms", 200.),
            ("0.2 s + 50", "ms", 250.),
            ("1,5*2", "", 3.),
            ("2^3 − 1", "", 7.),
            ("-2^2 + 10", "", 6.),
            ("(1 + 2) × 4 ÷ 3", "", 4.),
            ("max(3, 5, 4)", "", 5.),
            ("min(10; 2,5)", "", 2.5),
            ("sqrt(16) + pi - pi", "", 4.),
            ("30 fps", "fps", 30.),
        ] {
            let result = work_out(input, unit).unwrap_or_else(|| panic!("{input}"));
            assert!((result - expected).abs() < 1e-9, "{input} gave {result}");
        }
        for input in ["", "1 +", "(2", "2 kg", "1/0", "1 2", "foo(1)"] {
            assert_eq!(work_out(input, "ms"), None, "{input}");
        }
        assert_eq!(work_out(&"(".repeat(500), ""), None);
        assert_eq!(work_out(&"-".repeat(500), ""), None);
        assert_eq!(work_out(&format!("{}1", "2^".repeat(500)), ""), None);
    }
    #[test]
    fn steps_and_drags_keep_to_the_range() {
        let bounds = [10, 100, 5];
        assert_eq!(stepped(50, true, false, false, bounds), 55);
        assert_eq!(stepped(50, true, true, false, bounds), 100);
        assert_eq!(stepped(50, false, false, true, bounds), 49);
        assert_eq!(stepped(12, false, false, false, bounds), 10);
        assert_eq!(snap(51.9, bounds), 50);
        assert_eq!(snap(999., bounds), 100);
        assert_eq!(snap(-3., bounds), 10);
        // A range that is not a whole number of steps still reaches its end.
        assert_eq!(snap(103., [0, 103, 10]), 103);
    }
}
