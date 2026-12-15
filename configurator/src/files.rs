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
    via: bool,
    exported: Option<Result<String>>,
    #[cfg(not(any(windows, target_family = "wasm")))]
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
    #[cfg(not(windows))]
    fn path(ui: Ui, kind: Kind, _filename: Option<&str>) -> Result<PathBuf> {
        let path =
            ui.with(|s| PathBuf::from(s.files.paths[kind as usize].trim().trim_matches('"')));
        if !path.is_absolute() {
            return Err("Enter the full path to a file.".into());
        }
        Ok(path)
    }
    #[cfg(windows)]
    fn path(_: Ui, kind: Kind, filename: Option<&str>) -> Result<PathBuf> {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut path = vec![0u16; 32768];
        let save = filename.is_some();
        let extension = filename
            .and_then(|s| s.rsplit_once('.'))
            .map(|(_, ext)| ext);
        if let Some(name) = filename {
            for (p, c) in path.iter_mut().zip(name.encode_utf16()) {
                *p = c
            }
        }
        let filter = match (kind, extension) {
            (Kind::Profile, _) => "dittoKEYS profile (*.yaml)\0*.yaml\0\0",
            (_, Some("json")) => "VIA definition (*.json)\0*.json\0\0",
            (_, Some("bin")) => "Firmware (*.bin)\0*.bin\0\0",
            _ => "Firmware (*.bin, *.elf)\0*.bin;*.elf\0All files\0*.*\0\0",
        }
        .encode_utf16()
        .collect::<Vec<_>>();
        let suffix = extension
            .unwrap_or_default()
            .encode_utf16()
            .chain([0])
            .collect::<Vec<_>>();
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            lpstrFile: path.as_mut_ptr(),
            nMaxFile: path.len() as u32,
            lpstrFilter: filter.as_ptr(),
            nFilterIndex: 1,
            lpstrDefExt: if save {
                suffix.as_ptr()
            } else {
                std::ptr::null()
            },
            Flags: OFN_EXPLORER
                | OFN_NOCHANGEDIR
                | OFN_DONTADDTORECENT
                | OFN_HIDEREADONLY
                | OFN_PATHMUSTEXIST
                | if save { 0 } else { OFN_FILEMUSTEXIST },
            ..Default::default()
        };
        // SAFETY: the UTF-16 strings are NUL-terminated, the filter is double-terminated,
        // and all buffers outlive this synchronous call. nMaxFile is in UTF-16 units.
        let chosen = unsafe {
            if save {
                GetSaveFileNameW(&mut dialog)
            } else {
                GetOpenFileNameW(&mut dialog)
            }
        };
        if chosen == 0 {
            // SAFETY: no preconditions, reads this thread's most recent common-dialog error.
            let code = unsafe { CommDlgExtendedError() };
            return Err(if code == 0 {
                "No file selected.".into()
            } else {
                format!("Windows dialog failed (0x{code:X}).")
            });
        }
        let len = path
            .iter()
            .position(|&v| v == 0)
            .ok_or("Path is too long.")?;
        Ok(PathBuf::from(OsString::from_wide(&path[..len])))
    }
    pub fn open(ui: Ui, kind: Kind) {
        let data = path(ui, kind, None).and_then(|path| {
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
    pub fn save(ui: Ui, filename: &str, data: &[u8]) -> Result<String> {
        let (_, ext) = filename.rsplit_once('.').unwrap();
        let path = path(
            ui,
            if ext == "yaml" {
                Kind::Profile
            } else {
                Kind::Firmware
            },
            Some(filename),
        )?;
        if path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case(ext))
        {
            return Err(format!("Choose a new file ending in .{ext}."));
        }
        let mut f = File::create_new(&path).map_err(|e| e.to_string())?;
        f.write_all(data)
            .and_then(|_| f.sync_all())
            .map_err(|e| e.to_string())?;
        Ok(format!("Saved {}", path.display()))
    }
}

#[cfg(target_family = "wasm")]
mod platform {
    use super::*;
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::{JsCast, closure::Closure};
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
    pub fn save(_: Ui, filename: &str, data: &[u8]) -> Result<String> {
        let link: HtmlAnchorElement = create("a")?;
        let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(data));
        let blob =
            Blob::new_with_u8_array_sequence(&parts).map_err(|_| "Cannot create download.")?;
        let url =
            Url::create_object_url_with_blob(&blob).map_err(|_| "Cannot create download link.")?;
        link.set_href(&url);
        link.set_download(filename);
        link.click();
        let _ = Url::revoke_object_url(&url);
        Ok(format!("Requested download of {filename}."))
    }
}

fn file_controls(ui: Ui, kind: Kind) {
    let i = kind as usize;
    #[cfg(not(any(windows, target_family = "wasm")))]
    field(
        if kind == Kind::Profile {
            "Full path to .yaml file"
        } else {
            "Full path to firmware or export file"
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
            move || {
                run_file_action(move || platform::open(ui, kind));
            },
        );
        if kind == Kind::Profile {
            chip("Export YAML", false, move || {
                let data = ui.with(|s| profiles::export(&s.config));
                run_file_action(move || {
                    let result = platform::save(ui, "drop-ctrl-v1.yaml", data.as_bytes());
                    ui.with_mut(|s| s.files.result[i] = Some(result));
                });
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
fn run_file_action(action: impl FnOnce() + Send + 'static) {
    // Keep the Compost event loop responsive while the native picker is open.
    // Browser file dialogs require the originating user activation.
    #[cfg(not(target_family = "wasm"))]
    std::thread::spawn(action);
    #[cfg(target_family = "wasm")]
    action();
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
    });
    card(width, PANEL, move || {
        heading("Firmware export", false);
        let via = ui.with(|s| s.files.via);
        toggle("Include VIA compatibility", via, move |v| {
            ui.with_mut(|s| {
                s.files.via = v;
                s.files.exported = None;
            })
        });
        let Some((bytes, definition)) = bundle::get(via) else {
            note(
                "No firmware is bundled with this build of the configurator.",
                MUTED,
            );
            return;
        };
        if let Err(e) = board::check_binary(bytes) {
            note(e.to_string(), WARN);
            return;
        }
        note(
            format!(
                "{}   ·   {} bytes",
                if via {
                    "Native HID + VIA"
                } else {
                    "Native HID"
                },
                bytes.len()
            ),
            TEAL,
        );
        note(
            "Firmware uses the built-in defaults. Send your edits separately with Apply after connecting. These development images still need hardware verification.",
            MUTED,
        );
        #[cfg(not(any(windows, target_family = "wasm")))]
        note("Enter a new export path in the file field above.", MUTED);
        wrap(move || {
            chip("Save firmware", true, move || {
                save_bundle(
                    ui,
                    if via {
                        "drop-ctrl-v1-via.bin"
                    } else {
                        "drop-ctrl-v1.bin"
                    },
                    bytes,
                )
            });
            if let Some(definition) = definition {
                chip("Save VIA definition", false, move || {
                    save_bundle(ui, "drop-ctrl-v1-via.json", definition.as_bytes())
                });
            }
        });
        if let Some(result) = ui.with(|s| s.files.exported.clone()) {
            match result {
                Ok(text) => note(text, TEAL),
                Err(error) => note(error, WARN),
            }
        }
    });
}
fn save_bundle(ui: Ui, name: &'static str, data: &'static [u8]) {
    run_file_action(move || {
        let result = platform::save(ui, name, data);
        ui.with_mut(|s| s.files.exported = Some(result));
    })
}
