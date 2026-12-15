//! File handling never writes to the keyboard. Import stages an undoable edit.
use super::*;
use firmware_image::drop_ctrl_v1 as board;

type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Profile,
    Firmware,
}
impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Profile => 64 * 1024,
            Self::Firmware => 16 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Default)]
pub struct Files {
    #[cfg(not(target_family = "wasm"))]
    paths: [String; 2],
    result: [Option<Result<String>>; 2],
}
fn inspect(data: &[u8]) -> Result<String> {
    let (format, len, v) = if data.starts_with(b"\x7fELF") {
        let image = board::from_elf(data).map_err(|e| e.to_string())?;
        ("ELF", image.bytes.len(), image.vectors)
    } else {
        (
            "Binary",
            data.len(),
            board::check_binary(data).map_err(|e| e.to_string())?,
        )
    };
    Ok(format!(
        "{format} · {len} bytes at 0x{:04X}\nInitial stack 0x{:08X} · Reset 0x{:08X}\nPassed address and vector checks. Device identity and reserved flash space remain unverified.",
        board::APPLICATION.start,
        v.stack,
        v.reset
    ))
}
fn stage(ui: Ui, kind: Kind, file: Result<(String, Vec<u8>)>) {
    let result = file.and_then(|(name, data)| {
        if data.len() > kind.limit() {
            return Err("File is too large.".into());
        }
        match kind {
            Kind::Firmware => inspect(&data).map(|facts| format!("{name}\n{facts}")),
            Kind::Profile => {
                let mut c = profiles::import(
                    std::str::from_utf8(&data).map_err(|_| "Expected a UTF-8 YAML profile.")?,
                )?;
                ui.with_mut(|s| {
                    if s.busy {
                        return Err("Wait for the keyboard transfer to finish.".into());
                    }
                    c.game.active = s.config.game.active;
                    s.edit(|old| *old = c);
                    s.load_text(s.text_slot);
                    Ok(format!(
                        "{name} loaded in the editor. Review the settings before applying."
                    ))
                })
            }
        }
    });
    ui.with_mut(|s| s.files.result[kind as usize] = Some(result));
}

#[cfg(not(target_family = "wasm"))]
mod platform {
    use super::*;
    use std::{
        fs::File,
        io::{Read, Write},
        path::PathBuf,
    };
    fn path(ui: Ui, kind: Kind) -> Result<PathBuf> {
        let path =
            ui.with(|s| PathBuf::from(s.files.paths[kind as usize].trim().trim_matches('"')));
        if !path.is_absolute() {
            return Err("Enter the full path to a file.".into());
        }
        Ok(path)
    }
    pub fn open(ui: Ui, kind: Kind) {
        let data = path(ui, kind).and_then(|path| {
            let file = File::open(&path).map_err(|e| e.to_string())?;
            if !file.metadata().is_ok_and(|m| m.is_file()) {
                return Err("Select a regular file.".into());
            }
            let mut data = Vec::new();
            file.take(kind.limit() as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|e| e.to_string())?;
            Ok((
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                data,
            ))
        });
        stage(ui, kind, data);
    }
    pub fn save(ui: Ui, data: &str) -> Result<String> {
        let path = path(ui, Kind::Profile)?;
        if path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case("yaml"))
        {
            return Err("Choose a new file ending in .yaml.".into());
        }
        let mut f = File::create_new(&path).map_err(|e| e.to_string())?;
        f.write_all(data.as_bytes())
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(format!("Saved {}", path.display()))
    }
}

#[cfg(target_family = "wasm")]
mod platform {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::{JsFuture, spawn_local};
    use web_sys::{Blob, HtmlAnchorElement, HtmlInputElement, Url};
    fn create<T: JsCast>(tag: &str) -> Result<T> {
        web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.create_element(tag).ok())
            .and_then(|e| e.dyn_into().ok())
            .ok_or_else(|| "File access is unavailable in this browser.".into())
    }
    pub fn open(ui: Ui, kind: Kind) {
        let input: HtmlInputElement = match create("input") {
            Ok(input) => input,
            Err(e) => return stage(ui, kind, Err(e)),
        };
        input.set_type("file");
        input.set_accept(if kind == Kind::Profile {
            ".yaml"
        } else {
            ".bin,.elf,application/octet-stream"
        });
        let (send, recv) = futures_channel::oneshot::channel::<()>();
        let send = Rc::new(RefCell::new(Some(send)));
        let changed = Closure::<dyn FnMut()>::new(move || {
            if let Some(send) = send.borrow_mut().take() {
                let _ = send.send(());
            }
        });
        input.set_onchange(Some(changed.as_ref().unchecked_ref()));
        let _ = input.add_event_listener_with_callback("cancel", changed.as_ref().unchecked_ref());
        input.click();
        spawn_local(async move {
            let _ = recv.await;
            input.set_onchange(None);
            let _ = input
                .remove_event_listener_with_callback("cancel", changed.as_ref().unchecked_ref());
            let Some(file) = input.files().and_then(|list| list.item(0)) else {
                return;
            };
            if file.size() > kind.limit() as f64 {
                return stage(ui, kind, Err("File is too large.".into()));
            }
            let bytes = JsFuture::from(file.array_buffer())
                .await
                .map(|b| (file.name(), js_sys::Uint8Array::new(&b).to_vec()))
                .map_err(|_| "Unable to read the selected file.".into());
            stage(ui, kind, bytes);
        });
    }
    pub fn save(_: Ui, data: &str) -> Result<String> {
        let link: HtmlAnchorElement = create("a")?;
        let parts = js_sys::Array::of1(&JsValue::from_str(data));
        let blob = Blob::new_with_str_sequence(&parts).map_err(|_| "Cannot create download.")?;
        let url =
            Url::create_object_url_with_blob(&blob).map_err(|_| "Cannot create download link.")?;
        link.set_href(&url);
        link.set_download("drop-ctrl-v1.yaml");
        link.click();
        let _ = Url::revoke_object_url(&url);
        Ok("Profile download requested.".into())
    }
}

fn file_controls(ui: Ui, kind: Kind) {
    let i = kind as usize;
    #[cfg(not(target_family = "wasm"))]
    field(
        if kind == Kind::Profile {
            "Full path to .yaml file"
        } else {
            "Full path to .bin or ELF file"
        },
        ui.with(|s| s.files.paths[i].clone()),
        move |v| {
            ui.with_mut(|s| {
                s.files.paths[i] = v;
                s.files.result[i] = None;
            })
        },
    );
    wrap(move || {
        button(
            if kind == Kind::Profile {
                "Load YAML"
            } else {
                "Check firmware"
            },
            true,
            ui.with(|s| !s.busy),
            move || platform::open(ui, kind),
        );
        if kind == Kind::Profile {
            chip("Export YAML", false, move || {
                let data = ui.with(|s| profiles::export(&s.config));
                let result = platform::save(ui, &data);
                ui.with_mut(|s| s.files.result[i] = Some(result));
            });
        }
    });
    if let Some(result) = ui.with(|s| s.files.result[i].clone()) {
        match result {
            Ok(text) => note(text, TEAL),
            Err(error) => note(error, WARN),
        }
    }
}

pub fn profile(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        heading("Keyboard profile", false);
        note(
            "Load settings into the editor or export your current edits. Profiles include typed text and exclude live lock states.",
            MUTED,
        );
        #[cfg(not(target_family = "wasm"))]
        note(
            "Use a new filename to export. Existing files are kept.",
            MUTED,
        );
        file_controls(ui, Kind::Profile);
    })
}

pub fn firmware(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        heading("Firmware check", true);
        note(
            "Inspect a Drop CTRL v1 application binary or Rust ELF locally. This check does not flash the keyboard.",
            MUTED,
        );
        file_controls(ui, Kind::Firmware);
    })
}
