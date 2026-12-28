//! Remember one explicitly selected and verified raw HID interface. Discovery
//! has no UI side effects and never opens a browser permission chooser.
use crate::{Editor, Ui, connection};
use std::time::Duration;

const KEY: &str = "dittoKEYS.paired";
const LIMIT: usize = 4096;

#[cfg(not(target_family = "wasm"))]
mod storage {
    use super::*;
    use std::{
        fs,
        io::{self, Read, Write},
        path::PathBuf,
    };

    fn path() -> io::Result<PathBuf> {
        Ok(std::env::current_exe()?.with_file_name(KEY))
    }

    pub fn load() -> Option<String> {
        let mut id = String::new();
        fs::File::open(path().ok()?)
            .ok()?
            .take(LIMIT as u64 + 1)
            .read_to_string(&mut id)
            .ok()?;
        Some(id)
    }

    pub fn save(id: Option<&str>) -> io::Result<()> {
        let path = path()?;
        let Some(id) = id else {
            return match fs::remove_file(path) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        };
        // A portable installation keeps this next to the executable. Replace
        // the record atomically without writing through an existing link.
        let tmp = path.with_extension(format!("paired.{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp)?;
        let written = file.write_all(id.as_bytes());
        drop(file);
        let result = written.and_then(|()| fs::rename(&tmp, path));
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }
}

#[cfg(target_family = "wasm")]
mod storage {
    use super::*;
    use js_sys::{Object, Reflect};
    use wasm_bindgen::{JsCast, JsValue};

    fn local() -> Result<Object, JsValue> {
        Reflect::get(&js_sys::global(), &"localStorage".into())?.dyn_into()
    }

    pub fn load() -> Option<String> {
        let store = local().ok()?;
        Reflect::get(&store, &KEY.into()).ok()?.as_string()
    }

    pub fn save(id: Option<&str>) -> Result<(), JsValue> {
        let store = local()?;
        let saved = match id {
            Some(id) => Reflect::set(&store, &KEY.into(), &id.into())?,
            None => Reflect::delete_property(&store, &KEY.into())?,
        };
        saved.then_some(()).ok_or(JsValue::UNDEFINED)
    }
}

pub fn remember(e: &mut Editor, id: String) {
    if !id.is_empty() && id.len() <= LIMIT && storage::save(Some(&id)).is_ok() {
        e.paired = Some(id);
    } else {
        e.status = "Connected, but the pairing could not be saved for automatic connection.".into();
    }
}

pub fn forget(e: &mut Editor) {
    if !e.busy && storage::save(None).is_ok() {
        e.paired = None;
    } else {
        e.status = "Could not remove the saved pairing.".into();
    }
}

fn ready(e: &Editor) -> bool {
    let text = &e.config.texts[e.text_slot];
    !e.connected
        && e.link.is_none()
        && !e.busy
        && !e.live.active()
        && !e.request_read
        && !e.files.firmware_locked()
        && !e.changed()
        && e.draft == text.plain()
        && e.shift == text.shift()
}

fn claim(e: &mut Editor, id: &str) -> bool {
    if !ready(e) || e.paired.as_deref() != Some(id) {
        return false;
    }
    e.busy = true;
    e.status = "Reading keyboard…".into();
    true
}

fn finish(e: &mut Editor, id: &str, result: Result<connection::Read, String>) -> bool {
    // Text fields and asynchronous imports can change while USB is in flight.
    // Dropping the new link here stops its owner without installing a snapshot.
    e.busy = false;
    if !ready(e) || e.paired.as_deref() != Some(id) {
        e.status = "Automatic connection paused. Your offline edits were kept.".into();
        return false;
    }
    crate::finish_transfer(e, result, false, false);
    e.connected
}

pub fn watch(ui: Ui) {
    if cfg!(test) {
        return;
    }
    compost_ui::launch_once(async move {
        if let Some(id) = storage::load().filter(|s| !s.is_empty() && s.len() <= LIMIT) {
            ui.with_mut(|e| {
                if e.paired.is_none() {
                    e.paired = Some(id);
                }
            });
        }
        let mut rejected = None;
        loop {
            if let Some(id) = ui.with(|e| e.paired.as_ref().filter(|_| ready(e)).cloned()) {
                #[cfg(not(target_family = "wasm"))]
                let current = compost_ui::on(compost_ui::Dispatcher::Io, async {
                    connection::available()
                })
                .await;
                #[cfg(target_family = "wasm")]
                let current = connection::available().await;
                // A failed native handshake must not be sent over and over
                // to the same attached interface (for example after flashing VIA).
                if current.as_ref() != Some(&id) {
                    rejected = None;
                } else if rejected.as_ref() != Some(&id) && ui.with_mut(|e| claim(e, &id)) {
                    let (tx, rx) = futures_channel::oneshot::channel();
                    let expected = id.clone();
                    connection::reconnect(ui, id.clone(), move |result| {
                        let connected = ui
                            .try_with_mut(|e| finish(e, &expected, result))
                            .unwrap_or(false);
                        let _ = tx.send(connected);
                    });
                    rejected = (!rx.await.unwrap_or(false)).then_some(id);
                }
            } else if ui.with(|e| e.connected || e.paired.is_none()) {
                rejected = None;
            }
            compost_ui::time::delay(Duration::from_secs(1)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_remembered_clean_idle_editor_can_be_claimed_once() {
        let mut e = Editor::default();
        assert!(!claim(&mut e, "one"));
        e.paired = Some("one".into());
        assert!(!claim(&mut e, "two"));
        e.request_read = true;
        assert!(!claim(&mut e, "one"));
        e.request_read = false;
        e.edit(|c| c.nkro = !c.nkro);
        assert!(!claim(&mut e, "one"));
        e.history(true);
        assert!(claim(&mut e, "one"));
        assert!(!claim(&mut e, "one"));
    }

    #[test]
    fn text_edit_during_automatic_read_keeps_the_draft_offline() {
        let mut e = Editor::default();
        e.paired = Some("one".into());
        assert!(claim(&mut e, "one"));
        e.draft.push('!');
        let kept = e.draft.clone();
        let docs = std::array::from_fn(|i| isycat::descriptor(i as u8).unwrap().to_owned());
        let read = connection::Read {
            snapshot: (isycat::Config::default(), 0, 5000),
            device: std::sync::Arc::new(crate::descriptor::Device::parse(&docs).unwrap()),
            link: None,
            identity: "one".into(),
        };
        assert!(!finish(&mut e, "one", Ok(read)));
        assert_eq!(e.draft, kept);
        assert!(!e.busy && !e.connected && e.device.is_none());
        assert!(!claim(&mut e, "one"));
    }
}
