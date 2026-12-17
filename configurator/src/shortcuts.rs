//! Only events left unconsumed by the focused control reach this handler.
use super::*;
use compost_ui::{
    KeyboardEvent,
    winit::{
        event::ElementState,
        keyboard::{Key, KeyCode, ModifiersState, PhysicalKey},
    },
};

fn position(code: KeyCode) -> Option<usize> {
    let id = match code {
        KeyCode::Escape => "esc",
        KeyCode::Backquote => "grv",
        KeyCode::Minus => "mins",
        KeyCode::Equal => "eql",
        KeyCode::Backspace => "bspc",
        KeyCode::Insert => "ins",
        KeyCode::Home => "home",
        KeyCode::PageUp => "pgup",
        KeyCode::BracketLeft => "lbrc",
        KeyCode::BracketRight => "rbrc",
        KeyCode::Backslash => "bsls",
        KeyCode::Delete => "del",
        KeyCode::End => "end",
        KeyCode::PageDown => "pgdn",
        KeyCode::CapsLock => "caps",
        KeyCode::Semicolon => "scln",
        KeyCode::Quote => "quot",
        KeyCode::Enter => "ent",
        KeyCode::ShiftLeft => "lsft",
        KeyCode::ShiftRight => "rsft",
        KeyCode::Comma => "comm",
        KeyCode::Period => "dot",
        KeyCode::Slash => "slsh",
        KeyCode::ArrowUp => "up",
        KeyCode::ControlLeft => "lctl",
        KeyCode::SuperLeft => "lgui",
        KeyCode::AltLeft => "lalt",
        KeyCode::Space => "spc",
        KeyCode::AltRight => "ralt",
        KeyCode::ContextMenu => "app",
        KeyCode::ControlRight => "rctl",
        KeyCode::ArrowLeft => "left",
        KeyCode::ArrowDown => "down",
        KeyCode::ArrowRight => "rght",
        KeyCode::PrintScreen => "pscr",
        KeyCode::ScrollLock => "scrl",
        KeyCode::Pause => "paus",
        KeyCode::KeyA => "a",
        KeyCode::KeyB => "b",
        KeyCode::KeyC => "c",
        KeyCode::KeyD => "d",
        KeyCode::KeyE => "e",
        KeyCode::KeyF => "f",
        KeyCode::KeyG => "g",
        KeyCode::KeyH => "h",
        KeyCode::KeyI => "i",
        KeyCode::KeyJ => "j",
        KeyCode::KeyK => "k",
        KeyCode::KeyL => "l",
        KeyCode::KeyM => "m",
        KeyCode::KeyN => "n",
        KeyCode::KeyO => "o",
        KeyCode::KeyP => "p",
        KeyCode::KeyQ => "q",
        KeyCode::KeyR => "r",
        KeyCode::KeyS => "s",
        KeyCode::KeyT => "t",
        KeyCode::KeyU => "u",
        KeyCode::KeyV => "v",
        KeyCode::KeyW => "w",
        KeyCode::KeyX => "x",
        KeyCode::KeyY => "y",
        KeyCode::KeyZ => "z",
        KeyCode::Digit0 => "0",
        KeyCode::Digit1 => "1",
        KeyCode::Digit2 => "2",
        KeyCode::Digit3 => "3",
        KeyCode::Digit4 => "4",
        KeyCode::Digit5 => "5",
        KeyCode::Digit6 => "6",
        KeyCode::Digit7 => "7",
        KeyCode::Digit8 => "8",
        KeyCode::Digit9 => "9",
        KeyCode::F1 => "f1",
        KeyCode::F2 => "f2",
        KeyCode::F3 => "f3",
        KeyCode::F4 => "f4",
        KeyCode::F5 => "f5",
        KeyCode::F6 => "f6",
        KeyCode::F7 => "f7",
        KeyCode::F8 => "f8",
        KeyCode::F9 => "f9",
        KeyCode::F10 => "f10",
        KeyCode::F11 => "f11",
        KeyCode::F12 => "f12",
        // Keep Tab for focus traversal. Fn has no host key code.
        _ => return None,
    };
    KEYS.iter().find(|k| k.id == id).map(|k| k.index)
}

pub fn install(ui: Ui) {
    compost_ui::window_key_handler(move |(event, mods): (KeyboardEvent, ModifiersState)| {
        if event.state != ElementState::Pressed
            || event.repeat
            || ui.with(|s| s.files.loader_running())
        {
            return false;
        }
        if (mods.control_key() || mods.super_key())
            && !mods.alt_key()
            && matches!(&event.logical_key,Key::Character(c) if c.eq_ignore_ascii_case("z"))
        {
            let undo = !mods.shift_key();
            if ui.with(|s| s.page == Page::Layout) {
                files::layout::history(ui, undo)
            } else {
                ui.with_mut(|s| s.history(undo))
            }
            return true;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return false;
        };
        let Some(key) = position(code) else {
            return false;
        };
        if !ui.with(|s| {
            (s.page == Page::Keymap
                || (s.page == Page::Lighting
                    && s.painting
                    && s.paint_until
                        .is_some_and(|until| compost_ui::time::Instant::now() < until)))
                && !s.busy
                && !s.request_read
                && s.drag().is_none()
        }) {
            return false;
        }
        ui.with_mut(|s| {
            s.select(key);
            s.hit = s.hit.wrapping_add(1);
        });
        true
    });
}
#[test]
fn shortcuts_follow_the_board_ids() {
    assert_eq!(
        position(KeyCode::KeyA),
        KEYS.iter().find(|k| k.id == "a").map(|k| k.index)
    );
    assert_eq!(position(KeyCode::Tab), None);
    assert_eq!(position(KeyCode::Numpad1), None);
    assert_eq!(
        position(KeyCode::Pause),
        KEYS.iter().find(|k| k.id == "paus").map(|k| k.index)
    );
}
