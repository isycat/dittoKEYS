//! The HID owner sends the most recent edit. A reply advances only the
//! keyboard baseline, never the editor, its undo stack or a newer stroke.
use super::*;

#[derive(Clone, Default)]
pub(crate) struct Live {
    pending: Option<f64>,
    sending: bool,
    staged: bool,
}

#[cfg(target_family = "wasm")]
pub(super) fn now() -> f64 {
    js_sys::Date::now()
}
#[cfg(not(target_family = "wasm"))]
pub(super) fn now() -> f64 {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

impl Live {
    pub(crate) fn edited(&mut self) {
        if !self.staged {
            self.pending = Some(now());
        }
    }

    pub(crate) fn stage(&mut self) {
        self.pending = None;
        self.staged = true;
    }

    pub(crate) fn active(&self) -> bool {
        self.sending || self.pending.is_some()
    }

    fn ready(&self, fast: bool, time: f64) -> bool {
        // Old firmware journals every D5. Wait out a drag before writing it.
        self.pending
            .is_some_and(|at| fast || time - at >= 450. || time < at)
    }
}

pub(super) const EDGE_UPDATE: &str = "Update your keyboard firmware to paint individual edge LEDs. Clear underglow paint to keep using whole-strip effects.";

pub(super) async fn sync(ui: crate::Ui, link: &mut impl Transport, features: u8) -> Result<()> {
    let fast = features & 7 == 7;
    if ui.try_with(|e| e.live.ready(fast, now())) != Some(true) {
        return Ok(());
    }
    let edit = ui.try_with_mut(|e| {
        if !e.connected || e.busy || e.files.loader_running() || !e.live.ready(fast, now()) {
            return None;
        }
        e.live.pending = None;
        if e.config == e.saved {
            return None;
        }
        if e.telemetry.read_only {
            e.live.stage();
            return None;
        }
        if features & isycat::EDGE_PAINT == 0 && e.config.has_edge_paint() {
            e.status = EDGE_UPDATE.into();
            return None;
        }
        if e.config.encode().is_none() {
            e.status = "Check timing and available space for text, macros and underglow.".into();
            return None;
        }
        e.live.sending = true;
        Some((e.saved.clone(), e.config.clone()))
    });
    let Some((before, sent)) = edit.flatten() else {
        return Ok(());
    };
    if fast {
        patch(link, &before, &sent).await?;
    } else {
        let expected = before.encode().map(|b| digest(&b));
        transfer(link, Some((*sent).clone()), expected).await?;
    }
    ui.with_mut(|e| {
        e.live.sending = false;
        e.saved = sent;
        e.telemetry.pending = fast;
    });
    Ok(())
}

async fn patch(link: &mut impl Transport, before: &Config, sent: &Config) -> Result<()> {
    let old = before
        .encode()
        .ok_or("Cannot verify the last keyboard settings.")?;
    let new = sent
        .encode()
        .ok_or("Text or timing settings exceed keyboard capacity.")?;
    let base = digest(&old).to_le_bytes();
    let mut start = [0; 32];
    start[..2].copy_from_slice(&[0xd2, 2]);
    start[2..14].copy_from_slice(SIGNATURE);
    let reply = link.exchange(start).await?;
    const CONFLICT: &str = "Settings changed on the keyboard. Your edits are still here. Reconnect to choose which to keep.";
    if reply[..2] != start[..2] {
        return Err("The keyboard refused live editing.".into());
    }
    if reply[2..6] != base {
        return Err(CONFLICT.into());
    }
    // Include nearby changes in one report, skipping the unchanged runs
    // between a key's colour and its palette reference.
    let mut i = 0;
    while i < SIZE {
        if old[i] == new[i] {
            i += 1;
            continue;
        }
        let mut end = (i + CHUNK).min(SIZE);
        while new[end - 1] == old[end - 1] {
            end -= 1;
        }
        let mut p = [0; 32];
        p[0] = 0xd4;
        p[1..3].copy_from_slice(&(i as u16).to_le_bytes());
        p[3] = (end - i) as u8;
        p[4..4 + end - i].copy_from_slice(&new[i..end]);
        if link.exchange(p).await? != p {
            return Err("The keyboard rejected part of the edit.".into());
        }
        i = end;
    }
    let mut commit = [0; 32];
    commit[0] = 0xd8;
    commit[1..5].copy_from_slice(&digest(&new).to_le_bytes());
    if !sent.game.follow && (before.game.follow || sent.game.active != before.game.active) {
        commit[5] = 1 + u8::from(sent.game.active);
    }
    commit[6] = 1;
    commit[7..11].copy_from_slice(&base);
    let reply = link.exchange(commit).await?;
    match reply[0] {
        0xfd => Err(CONFLICT.into()),
        0xfe => Err("Storage unavailable. Existing settings were kept.".into()),
        _ if reply == commit => Ok(()),
        _ => Err("The keyboard did not confirm the edit.".into()),
    }
}
