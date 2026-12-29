//! Driven checks in the desktop window, without the device watcher.
use super::*;
use compost_ui::{
    MOUSE_POINTER_ID as MOUSE,
    PressKeyEventType::{self, Left, Right},
    PxPosition,
    testing::UiTest,
    winit::keyboard::NamedKey,
};

struct App {
    view: UiTest<'static>,
    ui: Ui,
}

impl App {
    fn new(page: Page) -> Self {
        let view = UiTest::new().viewport(1280, 1150).scale_factor(1.);
        let mut editor = Editor::default();
        editor.animate = false;
        editor.navigate(page);
        let ui = view.state(editor);
        let mut view = view.content(move || window_checks::fixture(ui));
        view.frames(5);
        Self { view, ui }
    }

    fn read<T>(&self, f: impl FnOnce(&Editor) -> T) -> T {
        self.view.run(|| self.ui.with(f))
    }
    fn at(&self, label: &str) -> PxPosition {
        let tree = self.view.inspect_components();
        let b = tree
            .matching_label(label)
            .filter_map(|n| n.bounds())
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .unwrap_or_else(|| panic!("no {label}"));
        PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.)
    }
    fn has(&self, label: &str) -> bool {
        self.view
            .inspect_components()
            .matching_label(label)
            .next()
            .is_some()
    }
    fn drag(&mut self, start: PxPosition, end: PxPosition, cancel: bool) {
        self.view.pointer_move(MOUSE, start);
        self.view.pointer_press(MOUSE, start, Left);
        self.view.frames(2);
        for i in 1..=4 {
            let t = i as f32 / 4.;
            self.view.pointer_move(
                MOUSE,
                PxPosition::from_f32_xy(
                    start.x + (end.x - start.x) * t,
                    start.y + (end.y - start.y) * t,
                ),
            );
            self.view.frames(2);
        }
        if cancel {
            self.escape();
        }
        self.view.pointer_release(MOUSE, end, Left);
        self.view.frames(25);
    }
    fn click(&mut self, label: &str) {
        self.press(self.at(label), Left);
    }
    fn press(&mut self, p: PxPosition, button: PressKeyEventType) {
        self.view.pointer_move(MOUSE, p);
        self.view.pointer_press(MOUSE, p, button);
        self.view.frames(1);
        self.view.pointer_release(MOUSE, p, button);
        self.view.frames(6);
    }
    fn escape(&mut self) {
        self.view.press_key(NamedKey::Escape);
        self.view.frames(2);
        self.view.inject_key_event(compost_ui::KeyboardEvent::named(
            NamedKey::Escape,
            compost_ui::winit::event::ElementState::Released,
        ));
        self.view.frames(20);
    }
}

#[test]
fn colour_edits_are_live_and_undo_once_per_opening() {
    let mut a = App::new(Page::Lighting);
    let before = a.read(|e| e.config.light.hsv);
    a.click("Effect colour");
    a.click("Opacity");
    let p = a.at("Hue");
    a.drag(p, PxPosition::from_f32_xy(p.x + 80., p.y), false);
    a.click("Strength and light");
    assert_ne!(before, a.read(|e| e.config.light.hsv));
    assert_eq!(a.read(|e| e.history_len(true)), 1);
    a.escape();
    assert!(!a.has("Strength and light"), "Esc must close colour field");
    let first = a.read(|e| e.config.light.hsv);
    assert_ne!(before, first);
    a.click("Effect colour");
    a.click("Hue");
    a.escape();
    assert_eq!(a.read(|e| e.history_len(true)), 2);
    a.click("Undo 1 edit");
    assert_eq!(first, a.read(|e| e.config.light.hsv));
    a.click("Undo 1 edit");
    assert_eq!(before, a.read(|e| e.config.light.hsv));
}

#[test]
fn copy_colour_preserves_brightness_and_hue() {
    let mut a = App::new(Page::Lighting);
    let before = a.read(|e| e.config.light.hsv);
    a.click("Effect colour");
    a.click("Opacity");
    a.click("Hue");
    a.escape();
    let edited = a.read(|e| e.config.light.hsv);
    assert_ne!(before, edited);
    a.press(a.at("Colour"), Right);
    a.click("Copy");
    a.press(a.at("Colour"), Right);
    a.click("Back to default");
    assert_eq!(before, a.read(|e| e.config.light.hsv));
    a.press(a.at("Colour"), Right);
    a.click("Paste");
    assert_eq!(edited, a.read(|e| e.config.light.hsv));
}

#[test]
fn copy_paste_binding_then_restore_default() {
    let mut a = App::new(Page::Behaviour);
    a.click("Pause tap dance");
    let before = a.read(|e| e.config.settings.dance);
    a.press(a.at("Tap once"), Right);
    a.click("Copy");
    a.press(a.at("Tap twice"), Right);
    a.click("Paste");
    assert_eq!(a.read(|e| e.config.settings.dance), [before[0]; 2]);
    a.press(a.at("Tap twice"), Right);
    a.click("Back to default");
    assert_eq!(a.read(|e| e.config.settings.dance), before);
}

#[test]
fn consecutive_brush_slider_drags_undo_separately() {
    let mut a = App::new(Page::Lighting);
    a.click("Paint keys & underglow");
    a.click("Colour 3");
    let before = a.read(|e| e.config.palette);
    let p = a.at("Hue");
    a.drag(p, PxPosition::from_f32_xy(p.x + 55., p.y), false);
    let first = a.read(|e| e.config.palette);
    assert_ne!(before, first);
    a.drag(p, PxPosition::from_f32_xy(p.x - 55., p.y), false);
    assert_ne!(first, a.read(|e| e.config.palette));
    assert_eq!(a.read(|e| e.history_len(true)), 2);
    a.click("Undo 1 edit");
    assert_eq!(first, a.read(|e| e.config.palette));
    a.click("Undo 1 edit");
    assert_eq!(before, a.read(|e| e.config.palette));
}

#[test]
fn one_undo_per_stroke_and_only_escape_leaves_paint() {
    let mut a = App::new(Page::Lighting);
    a.click("Paint keys & underglow");
    a.click("Colour 3");
    let before = a.read(|e| e.config.edge_paint);
    a.drag(a.at("Edge LED 1"), a.at("Edge LED 3"), false);
    assert!(before != a.read(|e| e.config.edge_paint));
    assert_eq!(a.read(|e| e.history_len(true)), 1);
    a.press(PxPosition::from_f32_xy(98., 120.), Left);
    assert!(a.read(Editor::painting));
    a.press(a.at("Edge LED 1"), Right);
    assert!(a.read(Editor::painting));
    a.escape();
    assert!(!a.read(Editor::painting));
}

#[test]
fn copy_paste_numeric_settings_and_restore_default() {
    let mut a = App::new(Page::Lighting);
    let speed = a.read(|e| e.config.light.speed);
    let fps = a.read(|e| e.config.fps);
    a.press(a.at("LED refresh"), Right);
    assert!(a.has("Back to default"));
    a.click("Copy");
    a.press(a.at("Speed"), Right);
    a.click("Paste");
    assert_eq!(a.read(|e| e.config.light.speed), fps);
    a.press(a.at("Speed"), Right);
    a.click("Back to default");
    assert_eq!(a.read(|e| e.config.light.speed), speed);
}

#[test]
fn navigate_saved_texts_and_click_through_to_a_switch() {
    let mut a = App::new(Page::Typing);
    assert!(!a.has("Save text"));
    a.click("å   Alt + 0229");
    assert!(a.has("Edit text · slot 2"));
    a.view.press_key(NamedKey::ArrowDown);
    a.view.frames(4);
    assert!(a.has("Edit text · slot 3"));
    a.escape();
    assert!(!a.has("Edit text · slot 3"));
    a.click("å   Alt + 0229");
    let before = a.read(|e| e.config.settings.altgr_enabled);
    let name = "Enable text on AltGr";
    a.click(name);
    assert_ne!(before, a.read(|e| e.config.settings.altgr_enabled));
    assert!(!a.has("Edit text · slot 2"));
    a.press(a.at(name), Right);
    a.click("Back to default");
    assert_eq!(before, a.read(|e| e.config.settings.altgr_enabled));
}

#[test]
fn enter_adds_the_committed_delay_once() {
    let mut a = App::new(Page::Macros);
    let history = a.read(|e| e.history_len(true));
    a.click("Milliseconds");
    a.view.inject_text("400+50");
    a.view.frames(4);
    a.view.press_key(NamedKey::Enter);
    a.view.frames(8);
    assert!(a.has("450 ms"));
    assert_eq!(a.read(|e| e.history_len(true)), history + 1);
}

#[test]
fn reorder_cancel_and_duplicate_macro_steps() {
    let mut a = App::new(Page::Macros);
    a.click("Tap");
    a.click("Add delay");
    a.click("Press");
    a.click("Tap A");
    assert!(a.has("Duplicate"));
    let history = a.read(|e| e.history_len(true));
    let mut end = a.at("Press A");
    end.y += 8.;
    a.drag(a.at("Tap A"), end, true);
    assert!(a.at("Tap A").y < a.at("Press A").y);
    assert_eq!(a.read(|e| e.history_len(true)), history);
    a.drag(a.at("Tap A"), end, false);
    assert!(a.at("Tap A").y > a.at("Press A").y);
    assert_eq!(a.read(|e| e.history_len(true)), history + 1);
    a.escape();
    assert!(!a.has("Duplicate"));
    a.press(a.at("Press A"), Right);
    assert!(a.has("Duplicate step"));
    a.click("Duplicate step");
    assert_eq!(a.read(|e| e.history_len(true)), history + 2);
}
