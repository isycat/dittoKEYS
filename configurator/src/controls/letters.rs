//! Typing the start of a name in an open menu.
use compost_ui::{
    FocusRequester, KeyboardInput, KeyboardInputModifierNode, State,
    time::Instant,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    },
};

/// The rows of an open menu, for typing the start of a name. The library keeps
/// the same list for its own rows only, and those are never lower than 48 dp.
#[derive(Default)]
pub(super) struct Letters {
    pub(super) rows: Vec<(FocusRequester, String)>,
    pub(super) chosen: Option<FocusRequester>,
    typed: String,
    last: Option<Instant>,
}
impl Letters {
    /// The row a menu opens at.
    pub(super) fn start(&self) -> Option<FocusRequester> {
        let first = self.rows.first().map(|(row, _)| *row);
        self.chosen.or(first)
    }
    /// Whether the next letter belongs to the ones before it.
    fn typing(&self, now: Instant) -> bool {
        const PAUSE: std::time::Duration = std::time::Duration::from_secs(1);
        self.last
            .is_some_and(|last| now.saturating_duration_since(last) < PAUSE)
    }
    /// Typing on narrows the match. The same letter again goes to the next one.
    fn find(&mut self, text: &str, now: Instant) -> Option<FocusRequester> {
        let text = text.to_lowercase();
        if !self.typing(now) {
            self.typed.clear();
        }
        if self.typed.is_empty() && text.trim().is_empty() || text.chars().any(char::is_control) {
            return None;
        }
        self.last = Some(now);
        self.typed.push_str(&text);
        let at = self.rows.iter().position(|(row, _)| row.is_focused());
        let names: Vec<&str> = self.rows.iter().map(|(_, name)| name.as_str()).collect();
        let found = jump(&names, at, &self.typed).or_else(|| {
            // Nothing starts like that, so the last letter starts again.
            self.typed = text;
            jump(&names, at, &self.typed)
        })?;
        Some(self.rows[found].0)
    }
}
/// The row that typing goes to, from the row in focus.
fn jump(names: &[&str], at: Option<usize>, typed: &str) -> Option<usize> {
    let first = typed.chars().next()?;
    let again = typed.chars().all(|c| c == first);
    let start = at.map_or(0, |at| at + usize::from(again));
    let prefix = if again {
        &typed[..first.len_utf8()]
    } else {
        typed
    };
    (0..names.len())
        .map(|i| (start + i) % names.len())
        .find(|&i| names[i].starts_with(prefix))
}
/// Takes a row off the list when it leaves the menu.
pub(super) struct Row(pub(super) State<Letters>, pub(super) FocusRequester);
impl Drop for Row {
    fn drop(&mut self) {
        if self.0.is_alive() {
            self.0.with_mut(|l| {
                l.rows.retain(|(row, _)| *row != self.1);
                l.chosen = l.chosen.filter(|row| *row != self.1);
            });
        }
    }
}
pub(super) struct Typing(pub(super) State<Letters>);
impl KeyboardInputModifierNode for Typing {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let mods = input.key_modifiers;
        if mods.control_key() || mods.alt_key() || mods.super_key() {
            return;
        }
        let now = input.timestamp;
        input.keyboard_events.retain(|event| {
            let text = match &event.logical_key {
                Key::Character(text) => text.as_str(),
                // A space presses the row, except in the middle of a name.
                Key::Named(NamedKey::Space) if self.0.with(|l| l.typing(now)) => " ",
                _ => return true,
            };
            if event.state == ElementState::Pressed
                && let Some(row) = self.0.with_mut(|l| l.find(text, now))
            {
                row.request_focus();
            }
            false
        });
    }
}

#[test]
fn letters_go_to_the_next_match() {
    let names = ["ctrl", "shift", "scroll lock", "space", "sleep"];
    assert_eq!(jump(&names, None, "s"), Some(1));
    // The same letter goes round. Another one narrows the match.
    assert_eq!(jump(&names, Some(1), "s"), Some(2));
    assert_eq!(jump(&names, Some(4), "sss"), Some(1));
    assert_eq!(jump(&names, Some(1), "sp"), Some(3));
    assert_eq!(jump(&names, Some(3), "sp"), Some(3));
    assert_eq!(jump(&names, Some(0), "x"), None);
    assert_eq!(jump(&[], None, "s"), None);
}
