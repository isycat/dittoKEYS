//! The question as it is shown, answered and dismissed.
use super::*;
use crate::window_checks::App;
use compost_ui::winit::keyboard::NamedKey as K;

fn take() -> Question {
    Question::Take(Update::drawn("1.4.0").unwrap())
}
fn with(update: Question) -> Editor {
    let mut editor = Editor::default();
    editor.update = update;
    editor
}
fn asking(update: Question) -> App {
    App::new(with(update))
}
fn open(app: &App) -> bool {
    !app.read(|e| matches!(e.update, Question::None))
}

#[test]
fn every_answer_leads_on() {
    let mut a = asking(take());
    assert!(a.at("Version 1.4.0 is ready. You have 0.1.0.").is_some());
    a.click("Not today");
    assert!(!open(&a));
    let mut a = asking(take());
    a.click("For next launch");
    assert!(!open(&a));
    let mut a = asking(take());
    a.key(K::Escape);
    assert!(!open(&a));
    // A second Enter must not press what stands there next.
    let mut a = asking(take());
    a.key(K::Enter);
    assert!(a.at("Downloading version 1.4.0").is_some());
    a.key(K::Enter);
    assert!(a.read(|e| matches!(e.update, Question::Coming(..))));
    a.click("For next launch");
    assert!(!open(&a));
    let mut a = asking(Question::Failed(Problem::Offline));
    assert!(a.at("You still have version 0.1.0.").is_some());
    a.key(K::Enter);
    assert!(!open(&a));
}

#[test]
fn a_restart_never_loses_edits_unasked() {
    let coming = || with(Question::Coming(Update::drawn("1.4.0").unwrap(), None));
    let arrive = |mut e: Editor| {
        arrived(&mut e, "1.4.0".into(), Ok(()));
        e
    };
    assert!(matches!(arrive(coming()).update, Question::Closing));
    let mut config = coming();
    config.edit(|c| c.nkro = !c.nkro);
    let mut text = coming();
    text.draft.push('!');
    for editor in [config, text] {
        let mut a = App::new(arrive(editor));
        assert!(a.at("Restart dittoKEYS?").is_some());
        a.click("Keep editing");
        assert!(!open(&a));
    }
    // Put off to the next launch while it came in.
    let mut e = coming();
    e.update = Question::None;
    assert!(matches!(arrive(e).update, Question::None));
}

#[test]
fn unsent_edits_are_asked_about_first() {
    let mut editor = with(take());
    editor.request_read = true;
    let a = App::new(editor);
    assert!(a.at("Unsent edits").is_some() && a.at("Update dittoKEYS?").is_none());
}

#[test]
#[ignore = "Requires a graphics adapter"]
fn pictures() {
    use compost_ui::headless::{HeadlessConfig, write_png_file};
    use std::sync::atomic::AtomicUsize;
    static SHOWN: AtomicUsize = AtomicUsize::new(0);
    #[compost]
    fn shown() {
        let ui = remember(|| {
            let new = || Update::drawn("1.4.0").unwrap();
            with(match SHOWN.load(Ordering::Relaxed) {
                0 => take(),
                1 => Question::Coming(new(), Some(0.4)),
                2 => Question::Restart("1.4.0".into()),
                _ => Question::Failed(Problem::Offline),
            })
        });
        window_checks::fixture(ui);
    }
    for (at, name) in ["take", "coming", "restart", "failed"].iter().enumerate() {
        SHOWN.store(at, Ordering::Relaxed);
        let mut r = EntryPoint::new(shown)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 1280,
                height: 900,
                scale_factor: 1.,
                ..Default::default()
            })
            .unwrap();
        r.render_frames(36);
        write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../target/update-{name}.png")),
            1280,
            900,
            &r.read_pixels().unwrap(),
        )
        .unwrap();
    }
}
