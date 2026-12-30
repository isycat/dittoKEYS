//! The question whether to take a newer dittoKEYS, and what comes of it. The
//! release-updates crate does the work, off the interface's thread. Only a
//! release build has a version, so a build from source never asks.
use super::*;
use compost_ui::{PluginContext, launch, launch_once, time::delay};
use ditto::{DialogWidth, answer_row, dialog_frame};
use release_updates::{Place, Problem, Source, Update, Updater};
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// What releases are signed for.
const PROGRAM: &str = "dittokeys";
/// The date the question was put off on.
const LATER: &str = "later";
/// The version to be there at the next launch, while it is not yet.
const NEXT: &str = "next";

const RUNNING: &str = match option_env!("DITTOKEYS_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

static UPDATER: OnceLock<Option<Updater>> = OnceLock::new();
static ANEW: AtomicBool = AtomicBool::new(false);

fn updater() -> Option<&'static Updater> {
    UPDATER
        .get_or_init(|| {
            let mut source = Source::github("isycat/dittoKEYS");
            // Only a build made to try updates out names another server and key.
            if let Some((server, key)) =
                option_env!("DITTOKEYS_UPDATE_TEST").and_then(|test| test.split_once(' '))
            {
                source.api = server.into();
                source.site = server.into();
                source.keys = vec![key.into()];
            }
            Updater::new(
                source,
                PROGRAM,
                option_env!("DITTOKEYS_VERSION")?,
                Place::of_this_run()?,
            )
        })
        .as_ref()
}

/// The first thing the program does. False where this run is to end at once.
pub fn start() -> bool {
    updater().is_none_or(Updater::start)
}

/// The last thing it does.
pub fn end() {
    if let Some(updater) = updater() {
        updater.settle();
        if ANEW.load(Ordering::Relaxed) {
            updater.start_anew();
        }
    }
}

#[derive(Clone, Default)]
pub enum Question {
    #[default]
    None,
    /// Whether to take this version.
    Take(Update),
    /// It is on its way, and waited for: how much is there, then nothing more
    /// while it is tried out.
    Coming(Update, Option<f32>),
    /// It is in place, but starting anew would lose what is not saved.
    Restart(String),
    Failed(Problem),
    /// The window closes, and the new version starts.
    Closing,
}

/// Looks for a newer version once the window shows.
pub fn watch(ui: Ui) {
    if cfg!(test) {
        return;
    }
    let Some(updater) = updater() else { return };
    launch_once(async move {
        std::thread::spawn(move || look(ui, updater));
        // A version just put in place is known to run once it has for a while.
        delay(Duration::from_secs(10)).await;
        std::thread::spawn(|| updater.runs_well());
    });
}

fn look(ui: Ui, updater: &Updater) {
    let later = updater.kept(LATER).is_some_and(|day| day == today());
    let next = updater.kept(NEXT);
    if later && next.is_none() {
        return;
    }
    let Ok(Some(update)) = updater.check() else {
        return;
    };
    if next == Some(update.version()) {
        quietly(updater, &update);
    } else if !later {
        let _ = ui.try_with_mut(|e| e.update = Question::Take(update));
    }
}

fn today() -> String {
    let [year, month, day] = disk::today().unwrap_or_default();
    format!("{year:04}-{month:02}-{day:02}")
}

/// Brings `update` in unseen. One that didn't arrive is tried again at the
/// next launch, one that doesn't start is left alone.
fn quietly(updater: &Updater, update: &Update) {
    if matches!(
        updater.install(update, |_| ()),
        Ok(()) | Err(Problem::DoesNotStart)
    ) {
        updater.keep(NEXT, "");
    }
}

fn now(ui: Ui, update: Update) {
    ui.with_mut(|e| e.update = Question::Coming(update.clone(), Some(0.)));
    let Some(updater) = updater() else { return };
    std::thread::spawn(move || {
        let result = updater.install(&update, |share| {
            let _ = ui.try_with_mut(|e| {
                if let Question::Coming(_, shown) = &mut e.update {
                    *shown = (share < 1.).then_some(share);
                }
            });
        });
        if result.is_ok() {
            updater.keep(NEXT, "");
        }
        let _ = ui.try_with_mut(|e| arrived(e, update.version(), result));
    });
}

/// The version waited for came, or didn't.
fn arrived(e: &mut Editor, version: String, result: Result<(), Problem>) {
    // Since put off to the next launch, or the window closes.
    if !matches!(e.update, Question::Coming(..)) {
        return;
    }
    e.update = match result {
        Err(problem) => Question::Failed(problem),
        Ok(()) if unsaved(e) => Question::Restart(version),
        Ok(()) => Question::Closing,
    };
}

/// Whether closing the window now would lose something.
fn unsaved(e: &Editor) -> bool {
    let text = &e.config.texts[e.text_slot];
    e.changed()
        || e.live.active()
        || e.draft != text.plain()
        || e.shift != text.shift()
        || e.files.unsaved()
}

/// One already on its way goes on unseen: this waits for it, and finds it in
/// its place.
fn next_launch(ui: Ui, update: &Update) {
    put_away(ui);
    let (Some(updater), update) = (updater(), update.clone()) else {
        return;
    };
    std::thread::spawn(move || {
        updater.keep(NEXT, &update.version());
        quietly(updater, &update);
    });
}

fn not_today(ui: Ui) {
    put_away(ui);
    if let Some(updater) = updater() {
        updater.keep(LATER, &today());
    }
}

fn put_away(ui: Ui) {
    ui.with_mut(|e| e.update = Question::None);
}

/// What it says, under its title.
fn words(content: impl Fn() + 'static) {
    column()
        .modifier(wide().padding_symmetric(Dp(CARD_PAD + GAP_XS), Dp(0.)))
        .item_spacing(Dp(GAP))
        .children(content);
}

pub fn dialog(ui: Ui) {
    let width = Modifier::new().width(DialogWidth::QUESTION);
    match ui.with(|e| e.update.clone()) {
        Question::None => {}
        Question::Take(update) => {
            let version = update.version();
            let taken = update.clone();
            dialog_frame(
                "Update dittoKEYS?",
                move || not_today(ui),
                move || {
                    let version = version.clone();
                    words(move || {
                        text(format!("Version {version} is ready. You have {RUNNING}."))
                            .color(quiet());
                    });
                },
            )
            .modifier(width)
            .on_enter(move || now(ui, taken.clone()))
            .foot(move || {
                let (taken, later) = (update.clone(), update.clone());
                answer_row("Now", move || now(ui, taken.clone()))
                    .on_cancel(move || next_launch(ui, &later))
                    .cancel("For next launch")
                    .aside(move || {
                        button("Not today", move || not_today(ui)).kind(ButtonKind::Text);
                    });
            });
        }
        Question::Coming(update, share) => {
            let version = update.version();
            let closed = update.clone();
            dialog_frame(
                "Updating dittoKEYS",
                move || next_launch(ui, &closed),
                move || {
                    let version = version.clone();
                    words(move || {
                        text(match share {
                            Some(_) => format!("Downloading version {version}"),
                            None => format!("Putting version {version} in place"),
                        })
                        .color(quiet());
                        progress_bar(share.map_or(Progress::Unknown, Progress::Share))
                            .modifier(wide().padding_symmetric(Dp(0.), Dp(GAP_XS)));
                    });
                },
            )
            .modifier(width)
            .foot(move || {
                let update = update.clone();
                answer_row("For next launch", move || next_launch(ui, &update));
            });
        }
        Question::Restart(version) => {
            ditto::dialog(
                "Restart dittoKEYS?",
                "Restart",
                move || ui.with_mut(|e| e.update = Question::Closing),
                move || put_away(ui),
            )
            .about(format!(
                "Version {version} is in place. You have edits that are not sent or saved. Restarting now loses them."
            ))
            .cancel("Keep editing");
        }
        Question::Failed(problem) => {
            let why = match problem {
                Problem::Offline => "The download stopped. Check the connection to the internet.",
                Problem::Damaged => "The download is not the file that was released.",
                Problem::DoesNotStart => "The new version does not start.",
                Problem::NotInPlace => "The new version could not be put in place.",
            };
            dialog_frame(
                "dittoKEYS was not updated",
                move || put_away(ui),
                move || {
                    words(move || {
                        text(why).color(quiet());
                        text(format!("You still have version {RUNNING}.")).color(quiet());
                    });
                },
            )
            .modifier(width)
            .on_enter(move || put_away(ui))
            .foot(move || {
                answer_row("Close", move || put_away(ui));
            });
        }
        Question::Closing => launch((), async {
            if let Some(context) = PluginContext::current() {
                ANEW.store(true, Ordering::Relaxed);
                context.desktop().request_close();
            }
        }),
    }
}

#[cfg(test)]
#[path = "update_checks.rs"]
mod checks;
