//! Drive the whole desktop editor with no device discovery or OS input.
use super::*;
use compost_ui::{
    KeyboardEvent, MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
    testing::UiTest,
    winit::{
        event::ElementState,
        keyboard::{KeyCode, ModifiersState as Mods, NamedKey as K, PhysicalKey},
    },
};

// Cargo runs unit tests from the package directory. The checkout's absolute
// path must not determine how many breadcrumbs fit beside the toolbar.
const PROFILES: &str = "../docs/rust-mockup";

pub(super) struct App {
    view: UiTest<'static>,
    ui: Ui,
}

#[compost]
pub(super) fn fixture(ui: Ui) {
    let _fonts = remember(load_fonts);
    shortcuts::install(ui);
    window(ui);
}
impl App {
    fn enter_board_and_back(&mut self) {
        self.wait_for("drop-ctrl-v1");
        self.click("drop-ctrl-v1");
        self.key(K::Enter);
        self.wait_for("board.yaml");
        self.click("Back");
        // The child's name also appears in its own breadcrumb. A sibling
        // proves Back reached the parent and its directory read completed.
        self.wait_for("is31fl3733");
        assert!(self.at("board.yaml").is_none());
    }
    fn wait_for(&mut self, label: &str) {
        self.wait_until(label, |a| a.at(label).is_some());
    }
    fn wait_until(&mut self, expected: &str, ready: impl Fn(&Self) -> bool) {
        for _ in 0..100 {
            self.view.frames(2);
            if ready(self) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("timed out waiting for {expected}, focus {:?}", self.focus());
    }
    pub(super) fn new(editor: Editor) -> Self {
        // Record drawn clips so covered controls cannot win pointer hits.
        let view = UiTest::new()
            .viewport(1280, 900)
            .scale_factor(1.)
            .record_scene();
        let ui = view.state(editor);
        let mut view = view.content(move || fixture(ui));
        view.frames(6);
        Self { view, ui }
    }
    pub(super) fn read<T>(&self, f: impl FnOnce(&Editor) -> T) -> T {
        self.view.run(|| self.ui.with(f))
    }
    pub(super) fn at(&self, label: &str) -> Option<PxPosition> {
        self.view
            .inspect_components()
            .matching_label(label)
            .find_map(|n| n.bounds())
            .map(|b| PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.))
    }
    pub(super) fn click(&mut self, label: &str) {
        let point = self.at(label).unwrap_or_else(|| panic!("missing {label}"));
        self.view.click_at(point);
        self.view.frames(8);
    }
    pub(super) fn key(&mut self, key: K) {
        for state in [ElementState::Pressed, ElementState::Released] {
            let mut e = KeyboardEvent::named(key, state);
            match key {
                K::F6 => e.physical_key = PhysicalKey::Code(KeyCode::F6),
                K::Escape => e.physical_key = PhysicalKey::Code(KeyCode::Escape),
                _ => {}
            }
            self.view.inject_key_event(e);
            self.view.frames(2);
        }
        self.view.frames(6);
    }
    fn focus(&self) -> (Option<String>, f64, f64) {
        let t = self.view.accessibility_snapshot().unwrap();
        let n = t.nodes.iter().find(|(id, _)| *id == t.focus).unwrap();
        let b = n.1.bounds().unwrap();
        (n.1.label().map(str::to_owned), b.x0, b.y0)
    }
}

#[test]
fn profile_file_navigation() {
    let mut editor = Editor::default();
    let chosen = editor.files.profile_picker_at(PROFILES.as_ref(), false);
    let mut a = App::new(editor);
    a.enter_board_and_back();
    a.key(K::Backspace);
    a.wait_for("configurator-mockup");
    // Up selects the directory just left. Enter should reopen it directly.
    a.key(K::Enter);
    a.wait_for("is31fl3733");
    a.view.set_key_modifiers(Mods::ALT);
    a.key(K::ArrowLeft);
    a.view.set_key_modifiers(Mods::empty());
    a.wait_for("configurator-mockup");
    a.view.set_key_modifiers(Mods::ALT);
    a.key(K::ArrowRight);
    a.view.set_key_modifiers(Mods::empty());
    a.wait_for("is31fl3733");
    a.key(K::Escape);
    assert_eq!(chosen.try_recv().unwrap(), None);
}

#[test]
fn file_rows_still_handle_pointer_input_after_back() {
    check_pointer_after_back(PROFILES);
}

#[test]
fn long_breadcrumbs_do_not_intercept_back() {
    // Reach the same files through enough path components to scroll the
    // breadcrumb strip, without writing to disk or changing the process cwd.
    let prefix = "keyboard-config/../".repeat(4);
    check_pointer_after_back(&format!("../{prefix}docs/rust-mockup"));
}

fn check_pointer_after_back(start: &str) {
    let mut editor = Editor::default();
    let chosen = editor.files.profile_picker_at(start.as_ref(), false);
    let mut a = App::new(editor);
    a.enter_board_and_back();
    let p = a.at("drop-ctrl-v1").unwrap();
    a.view.pointer_move(MOUSE_POINTER_ID, p);
    a.view
        .pointer_press(MOUSE_POINTER_ID, p, PressKeyEventType::Right);
    a.view
        .pointer_release(MOUSE_POINTER_ID, p, PressKeyEventType::Right);
    a.view.frames(8);
    assert!(a.at("Rename").is_some());
    a.click("Rename");
    assert_eq!(a.focus().0.as_deref(), Some("drop-ctrl-v1"));
    a.key(K::Escape);
    a.click("Cancel");
    assert_eq!(chosen.try_recv().unwrap(), None);
}

#[test]
fn open_dialog_focus_and_drag() {
    let mut editor = Editor::default();
    let chosen = editor.files.profile_picker(false);
    let mut a = App::new(editor);
    a.wait_for("drop-ctrl-v1");
    a.view.frames(20);
    let start = a.at("Load YAML").unwrap();
    let mut end = start;
    a.view
        .pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Left);
    for _ in 0..6 {
        end.x += 10.;
        a.view.pointer_move(MOUSE_POINTER_ID, end);
        a.view.frames(2);
    }
    a.view
        .pointer_release(MOUSE_POINTER_ID, end, PressKeyEventType::Left);
    a.view.frames(5);
    assert!(a.at("Load YAML").unwrap().x > start.x + 25.);
    a.click("Search this directory");
    assert_eq!(a.focus().0.as_deref(), Some("Search this directory"));
    let mut wrapped = false;
    for _ in 0..64 {
        a.key(K::Tab);
        let (label, x, y) = a.focus();
        assert!(x >= 140. && y >= 130., "Tab left the dialog at {x},{y}");
        if label.as_deref() == Some("Search this directory") {
            wrapped = true;
            break;
        }
    }
    assert!(wrapped);
    // Escape first leaves Search, then closes the dialog from the list.
    a.key(K::Escape);
    assert!(a.read(|e| e.files.choosing_file()));
    a.key(K::Escape);
    assert_eq!(chosen.try_recv().unwrap(), None);
}

#[test]
fn file_row_keys() {
    let mut editor = Editor::default();
    let _chosen = editor.files.profile_picker(false);
    let mut a = App::new(editor);
    a.wait_for("drop-ctrl-v1");
    a.view.frames(20);
    // Open starts in the file list. Down selects the first directory.
    a.key(K::ArrowDown);
    a.key(K::ArrowDown);
    a.key(K::F2);
    assert_eq!(a.focus().0.as_deref(), Some("is31fl3733"));
    a.key(K::Escape);
    assert!(a.at("Load YAML").is_some());
}

#[test]
fn save_returns_path_only_after_confirmation() {
    let mut editor = Editor::default();
    let chosen = editor.files.profile_picker(true);
    let mut a = App::new(editor);
    a.wait_for("drop-ctrl-v1");
    assert_eq!(a.focus().0.as_deref(), Some("File name"));
    assert!(chosen.try_recv().is_err());
    a.key(K::Enter);
    // Saving checks the destination asynchronously. The picker sends its
    // answer on the UI thread, so keep driving frames until it closes.
    a.wait_until("Save to close", |a| !a.read(|e| e.files.choosing_file()));
    assert!(chosen.try_recv().unwrap().unwrap().ends_with("draft.yaml"));
}

#[test]
fn cycle_areas() {
    let mut a = App::new(Editor::default());
    let order: Vec<_> = (0..5)
        .map(|_| {
            a.key(K::F6);
            a.focus()
        })
        .collect();
    assert_eq!(order[0], order[4]);
    assert!(order[0].2 < 40. && order[1].1 < 90.);
    assert!(order[2].1 > 90. && order[2].2 < order[3].2);
    a.view.set_key_modifiers(Mods::SHIFT);
    a.key(K::F6);
    assert_eq!(a.focus(), order[3]);
    assert_eq!(a.read(|e| e.hit), 0);
}

#[test]
fn menu_outside_press_dismisses_without_selecting_the_key() {
    let mut a = App::new(Editor::default());
    let before = a.read(|e| e.key);
    let key = a.at("a: A").expect("A on the board");
    a.click("Keys");
    assert!(a.at("Navigation").is_some());
    a.view.pointer_move(MOUSE_POINTER_ID, key);
    a.view.frames(3);
    a.view.click_at(key);
    a.view.frames(8);
    assert!(a.at("Navigation").is_none());
    assert_eq!(a.read(|e| e.key), before);
    a.view.click_at(key);
    a.view.frames(8);
    assert_ne!(a.read(|e| e.key), before);
}

#[test]
fn menu_switches_on_one_press() {
    let mut a = App::new(Editor::default());
    a.click("Keys");
    assert!(a.at("Navigation").is_some());
    a.click("Controls");
    assert!(a.at("Navigation").is_none());
    assert!(a.at("Media").is_some());
    a.key(K::Escape);
    assert!(a.at("Media").is_none());
    a.key(K::Enter);
    assert!(a.at("Media").is_some(), "Escape returns focus to Controls");
}

#[test]
fn menu_own_button_closes_it() {
    let mut a = App::new(Editor::default());
    a.click("Keys");
    assert!(a.at("Navigation").is_some());
    a.click("Keys");
    assert!(a.at("Navigation").is_none());
}

#[test]
fn menu_buttons_stay_blocked_behind_the_file_dialog() {
    let mut editor = Editor::default();
    let _chosen = editor.files.profile_picker_at(PROFILES.as_ref(), false);
    let mut a = App::new(editor);
    a.wait_for("drop-ctrl-v1");
    // The title button is outside the file panel, behind its scrim.
    let title = PxPosition::from_f32_xy(128., 18.);
    a.view.click_at(title);
    a.view.frames(8);
    assert!(a.at("Load YAML").is_some());
    assert!(a.at("Hardware layout").is_none());
    a.key(K::Escape);
    a.view.frames(20);
    a.view.click_at(title);
    a.view.frames(8);
    assert!(a.at("Hardware layout").is_some());
}

#[test]
fn fixed_tabs_and_filter_menu() {
    let mut a = App::new(Editor::default());
    a.click("AltGr");
    let close = a.at("Close");
    for kind in [PressKeyEventType::Middle, PressKeyEventType::Right] {
        let p = a.at("AltGr").unwrap();
        a.view.pointer_press(MOUSE_POINTER_ID, p, kind);
        a.view.pointer_release(MOUSE_POINTER_ID, p, kind);
        a.view.frames(5);
        assert!(a.at("AltGr").is_some());
        assert_eq!(a.at("Close"), close);
    }
    assert_eq!(a.read(|s| s.layer), 1);
    a.click("Keys");
    assert!(a.at("Navigation").is_some());
    a.key(K::Home);
    a.key(K::ArrowDown);
    a.key(K::ArrowUp);
    a.key(K::Space);
    assert_eq!(a.read(|s| s.key_groups), 1);
    a.key(K::Escape);
    assert!(a.at("Navigation").is_none());
}

#[test]
fn escape_exits_a_pick_or_brush() {
    let mut a = App::new(Editor::default());
    a.view.run(|| a.ui.with_mut(|e| e.pick(Target::Macro)));
    a.view.frames(4);
    a.key(K::Escape);
    assert!(a.read(|s| s.page == Page::Macros));
    a.click("Lighting");
    a.click("Paint keys & underglow");
    assert!(a.read(Editor::painting));
    a.key(K::Escape);
    assert!(!a.read(Editor::painting));
}
