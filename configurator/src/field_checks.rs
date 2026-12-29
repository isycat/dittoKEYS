//! Exercise the configurator with synthetic input and the real desktop view, offline.
use super::*;
use compost_ui::{
    MOUSE_POINTER_ID as MOUSE, PressKeyEventType as Button, PxPosition as P,
    testing::UiTest,
    winit::keyboard::{ModifiersState as Mods, NamedKey as Key},
};

fn open(page: Page) -> (UiTest<'static>, Ui) {
    let view = UiTest::new().viewport(1440, 1060).scale_factor(1.);
    let mut e = Editor::default();
    e.navigate(page);
    let ui = view.state(e);
    let mut view = view.content(move || window_checks::fixture(ui));
    view.frames(8);
    (view, ui)
}

fn at(v: &UiTest, label: &str) -> P {
    let t = v.accessibility_snapshot().unwrap();
    let b = t
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(label))
        .filter_map(|(_, n)| n.bounds())
        .max_by_key(|r| r.width() as u32)
        .unwrap_or_else(|| panic!("{label} missing"));
    P::from_f32_xy(b.x0.midpoint(b.x1) as f32, b.y0.midpoint(b.y1) as f32)
}

fn key(v: &mut UiTest, k: Key) {
    v.press_key(k);
    v.frames(4);
}

fn write(v: &mut UiTest, label: &str, text: &str) {
    v.click_at(at(v, label));
    v.frames(3);
    v.inject_text(text);
    v.frames(4);
}

fn focused(v: &UiTest) -> Option<(String, String)> {
    let t = v.accessibility_snapshot().unwrap();
    let (_, n) = t.nodes.iter().find(|(id, _)| *id == t.focus)?;
    Some((
        n.label()?.to_owned(),
        n.value().unwrap_or_default().to_owned(),
    ))
}

fn says(v: &UiTest, name: &str, value: &str) -> bool {
    v.accessibility_snapshot()
        .unwrap()
        .nodes
        .iter()
        .any(|(_, n)| n.label() == Some(name) && n.value() == Some(value))
}

fn debounce(v: &UiTest, s: Ui) -> u32 {
    v.run(|| s.with(|s| s.config.settings.debounce))
}

#[test]
fn number_commit_refusal_and_escape() {
    let (mut v, s) = open(Page::Device);
    let initial = debounce(&v, s);
    write(&mut v, "Debounce", "124");
    key(&mut v, Key::Enter);
    assert_eq!(debounce(&v, s), initial);
    assert_eq!(focused(&v), Some(("Debounce".into(), "124".into())));
    let message = "Enter a whole number from 0 to 100.";
    assert!(says(&v, message, message));
    key(&mut v, Key::Escape);
    assert_eq!(focused(&v), Some(("Debounce".into(), initial.to_string())));
    key(&mut v, Key::Escape);
    assert_eq!(focused(&v), None);
    write(&mut v, "Debounce", "20+4");
    key(&mut v, Key::Enter);
    assert!(says(&v, "Debounce", "24ms"));
    assert_eq!(focused(&v), None);
    key(&mut v, Key::ArrowUp);
    assert_eq!(debounce(&v, s), 24);
    write(&mut v, "Debounce", "0.029s");
    key(&mut v, Key::Enter);
    assert_eq!(debounce(&v, s), 29);
    write(&mut v, "Debounce", "29.5");
    key(&mut v, Key::Enter);
    assert_eq!(debounce(&v, s), 29);
    assert!(says(&v, message, message));
}

#[test]
fn tab_and_click_away_keep_the_edit() {
    let (mut v, s) = open(Page::Device);
    write(&mut v, "Debounce", "20+4");
    key(&mut v, Key::Tab);
    assert_eq!(debounce(&v, s), 24);
    assert_eq!(
        focused(&v),
        Some(("Reference count (2200–4095)".into(), String::new()))
    );
    let old = v.run(|| s.with(|s| s.config.vbus_at_5v));
    v.inject_text("3000+5");
    v.frames(4);
    v.click_at(at(&v, "Debounce"));
    v.frames(5);
    assert_eq!(v.run(|| s.with(|s| s.calibration.clone())), "3005");
    assert_eq!(v.run(|| s.with(|s| s.config.vbus_at_5v)), old);
    v.click_at(at(&v, "Set reference"));
    v.frames(5);
    assert_eq!(v.run(|| s.with(|s| s.config.vbus_at_5v)), 3005);
}

#[test]
fn set_reference_uses_the_current_draft() {
    let (mut v, s) = open(Page::Device);
    write(&mut v, "Reference count (2200–4095)", "2810");
    v.click_at(at(&v, "Set reference"));
    v.frames(6);
    assert_eq!(v.run(|| s.with(|s| s.config.vbus_at_5v)), 2810);
}

#[test]
fn up_and_down_obey_the_step_and_modifiers() {
    let (mut v, s) = open(Page::Typing);
    v.click_at(at(&v, "Num Lock wait"));
    v.frames(4);
    let mut expected = v.run(|| s.with(|s| s.config.timing.confirm_ms));
    for (m, step) in [(Mods::empty(), 10), (Mods::SHIFT, 100), (Mods::ALT, 1)] {
        v.set_key_modifiers(m);
        key(&mut v, Key::ArrowUp);
        expected += step;
        assert_eq!(v.run(|| s.with(|s| s.config.timing.confirm_ms)), expected);
        key(&mut v, Key::ArrowDown);
        expected -= step;
        assert_eq!(v.run(|| s.with(|s| s.config.timing.confirm_ms)), expected);
    }
}

#[test]
fn dimensions_accept_lengths_and_the_wheel_scrolls_the_page() {
    let (mut v, _) = open(Page::Layout);
    write(&mut v, "Width", "1in + 2");
    key(&mut v, Key::Enter);
    assert!(says(&v, "Width", "3.3333u"));
    let p = at(&v, "Width");
    v.pointer_scroll(MOUSE, p, 0., -80.);
    v.frames(10);
    assert!(at(&v, "Width").y < p.y);
    assert!(says(&v, "Width", "3.3333u"));
}

#[test]
fn picker_typing_cannot_change_keyboard_selection() {
    use compost_ui::{
        KeyboardEvent,
        winit::{
            event::ElementState,
            keyboard::{Key as Logical, KeyCode, KeyLocation, PhysicalKey},
        },
    };
    let (mut v, s) = open(Page::Keymap);
    let hit = || s.with(|s| s.hit);
    let before = v.run(hit);
    let letter = |v: &mut UiTest| {
        for state in [ElementState::Pressed, ElementState::Released] {
            v.inject_key_event(KeyboardEvent {
                logical_key: Logical::Character("a".into()),
                physical_key: PhysicalKey::Code(KeyCode::KeyA),
                text: Some("a".to_owned()),
                location: KeyLocation::Standard,
                state,
                repeat: false,
            });
            v.frames(3);
        }
    };
    v.click_at(at(&v, "Search keys…"));
    v.frames(4);
    letter(&mut v);
    assert_eq!(v.run(|| s.with(|s| s.query.clone())), "a");
    assert_eq!(v.run(hit), before);
    key(&mut v, Key::Enter);
    letter(&mut v);
    assert_eq!(v.run(hit), before + 1);
}

#[test]
fn right_click_offers_text_editing_actions() {
    for (page, label) in [(Page::Keymap, "Search keys…"), (Page::Device, "Debounce")] {
        let (mut view, _) = open(page);
        let p = at(&view, label);
        view.click_at(p);
        view.frames(4);
        view.pointer_press(MOUSE, p, Button::Right);
        view.pointer_release(MOUSE, p, Button::Right);
        view.frames(8);
        for action in ["Cut", "Copy", "Paste", "Select All"] {
            at(&view, action);
        }
    }
}

#[test]
fn port_power_heading_folds_as_one_button() {
    let (mut v, _) = open(Page::Device);
    let heading = at(&v, "Port power now");
    let before = at(&v, "Debounce").y;
    v.click_at(heading);
    v.frames(4);
    assert!(at(&v, "Debounce").y < before);
    key(&mut v, Key::Enter);
    assert_eq!(at(&v, "Debounce").y, before);
}

#[test]
fn number_drag_is_one_edit_and_escape_cancels() {
    let (mut v, s) = open(Page::Device);
    let initial = debounce(&v, s);
    let history = || s.with(|s| s.history_len(true));
    let p = at(&v, "Debounce");
    let offset = |dx: f32| P::from_f32_xy(p.x + dx, p.y);
    let drag = |v: &mut UiTest, fine: bool, cancel: bool| {
        v.set_key_modifiers(if fine { Mods::SHIFT } else { Mods::empty() });
        v.pointer_press(MOUSE, p, Button::Left);
        v.frames(2);
        v.pointer_move(MOUSE, offset(3.));
        v.frames(2);
        assert_eq!(debounce(v, s), initial);
        // Compare precision over the same distance once the drag has
        // started, independently of crossing the initial 3 px threshold.
        v.pointer_move(MOUSE, offset(8.));
        v.frames(2);
        let started = debounce(v, s);
        for d in [20., 40., 80.] {
            v.pointer_move(MOUSE, offset(d));
            v.frames(2);
        }
        let last = debounce(v, s);
        if cancel {
            key(v, Key::Escape);
            assert_eq!(debounce(v, s), initial, "Escape restores before release");
        }
        v.pointer_release(MOUSE, offset(80.), Button::Left);
        v.frames(3);
        last - started
    };
    let normal = drag(&mut v, false, true);
    assert!(normal > 0);
    assert_eq!(debounce(&v, s), initial);
    assert_eq!(v.run(history), 0);
    let fine = drag(&mut v, true, false);
    assert!(fine > 0);
    assert!(
        (normal as i32 - 10 * fine as i32).abs() <= 10,
        "{normal}, {fine}"
    );
    assert_eq!(v.run(history), 1);
    v.run(|| s.with_mut(|s| s.history(true)));
    assert_eq!(debounce(&v, s), initial);
}
