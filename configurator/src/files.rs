//! File handling never writes to the keyboard. Import stages an undoable edit.
use super::*;
use crate::descriptor::Device;
use firmware_image::drop_ctrl_v1 as board;
use std::sync::Arc;
#[path = "layout.rs"]
pub mod layout;
#[cfg(any(windows, target_family = "wasm"))]
#[path = "loader.rs"]
mod loader;
#[path = "simulation.rs"]
mod simulation;

type Result<T> = std::result::Result<T, String>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Profile,
    Firmware,
    Recovery,
    ViaLayout,
    Layout,
    Board,
}
impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Profile | Self::ViaLayout | Self::Layout | Self::Board => 64 * 1024,
            Self::Firmware => 16 * 1024 * 1024,
            Self::Recovery => board::APPLICATION.len(),
        }
    }
}
#[derive(Clone, Default)]
pub struct Files {
    #[cfg(any(windows, target_family = "wasm"))]
    loader: loader::Check,
    layout: Option<Arc<layout::Workspace>>,
    simulation: simulation::Simulation,
    build: Build,
    protocol: Protocol,
    defaults: Option<Prepared>,
    exported: Option<Result<String>>,
    #[cfg(not(any(windows, target_family = "wasm")))]
    paths: [String; 6],
    result: [Option<Result<String>>; 6],
}
/// Retain the exact (possibly failed) preparation for this editor revision.
/// A failed preparation must never turn into an export of the stock image.
#[derive(Clone)]
struct Prepared {
    protocol: Protocol,
    config: Arc<Config>,
    remap_names: Vec<String>,
    bytes: Result<Arc<[u8]>>,
}
impl Files {
    #[cfg(all(feature = "loader-test", any(windows, target_family = "wasm")))]
    fn flash_protocol(&self) -> Option<Protocol> {
        if self.result[Kind::Firmware as usize].is_none() {
            return Some(self.protocol);
        }
        let bytes = self.flash_image().ok()?;
        [Protocol::Native, Protocol::Both, Protocol::Via]
            .into_iter()
            .find(|p| p.image().is_some_and(|(image, _)| image == bytes))
    }

    #[cfg(any(windows, target_family = "wasm"))]
    fn flash_image(&self) -> Result<&[u8]> {
        match &self.result[Kind::Firmware as usize] {
            Some(Ok(_)) => self
                .simulation
                .imported
                .as_deref()
                .ok_or_else(|| "Choose new firmware.".into()),
            Some(Err(e)) => Err(e.clone()),
            None => self.bundled(),
        }
    }

    #[cfg(any(windows, target_family = "wasm"))]
    fn selected_name(&self, kind: Kind) -> Option<String> {
        self.result[kind as usize]
            .as_ref()?
            .as_ref()
            .ok()?
            .lines()
            .next()
            .map(str::to_owned)
    }
    pub(crate) fn loader_running(&self) -> bool {
        #[cfg(any(windows, target_family = "wasm"))]
        return self.loader.running();
        #[cfg(not(any(windows, target_family = "wasm")))]
        false
    }

    pub(crate) fn keyboard_read(&mut self) {
        #[cfg(all(feature = "loader-test", any(windows, target_family = "wasm")))]
        self.loader.keyboard_read();
    }

    fn firmware_locked(&self) -> bool {
        #[cfg(any(windows, target_family = "wasm"))]
        return self.loader.running() || self.loader.reviewing();
        #[cfg(not(any(windows, target_family = "wasm")))]
        false
    }

    fn prepare(&mut self, config: Option<&Arc<Config>>, device: Option<&Device>) {
        #[cfg(any(windows, target_family = "wasm"))]
        self.loader.invalidate();
        self.simulation.bundle_changed();
        self.exported = None;
        self.defaults = config.map(|config| {
            let target = Device::offline();
            let source = device.unwrap_or(target);
            let bytes = self
                .protocol
                .image()
                .ok_or_else(|| "This firmware is not bundled.".to_string())
                .and_then(|(image, _)| {
                    let mut translated = config.as_ref().clone();
                    translated.settings.groups = target.translate_groups(
                        &source.remap_names,
                        config.settings.groups,
                        target.behaviour.groups,
                    )?;
                    bundle::with_defaults(image, &translated)
                })
                .and_then(|image| {
                    board::check_binary(&image).map_err(|e| e.to_string())?;
                    Ok(Arc::from(image))
                });
            Prepared {
                protocol: self.protocol,
                config: config.clone(),
                remap_names: source.remap_names.clone(),
                bytes,
            }
        });
    }
    fn needs_sync(&self, config: &Arc<Config>, device: Option<&Device>) -> bool {
        self.defaults.as_ref().is_some_and(|p| {
            p.protocol != self.protocol
                || !Arc::ptr_eq(&p.config, config)
                || p.remap_names != device.unwrap_or_else(|| Device::offline()).remap_names
        })
    }
    fn sync(&mut self, config: &Arc<Config>, device: Option<&Device>) {
        if !self.needs_sync(config, device) {
            return;
        }
        if let Some(previous) = &mut self.defaults
            && previous.protocol == self.protocol
            && previous.remap_names == device.unwrap_or_else(|| Device::offline()).remap_names
            && let Some(bytes) = config.encode()
            && previous.config.encode() == Some(bytes)
        {
            // In particular, a live game-mode change is not a profile edit.
            previous.config = config.clone();
            return;
        }
        self.prepare(Some(config), device);
    }
    fn bundled(&self) -> Result<&[u8]> {
        match &self.defaults {
            Some(p) if p.protocol != self.protocol => {
                Err("Selected protocol changed. Refresh the image.".into())
            }
            Some(p) => p.bytes.as_deref().map_err(Clone::clone),
            None => self
                .protocol
                .image()
                .map(|(bytes, _)| bytes)
                .ok_or_else(|| "Firmware is not bundled.".into()),
        }
    }
}
fn sync_bundle(ui: Ui) {
    if ui.with(|s| !s.files.firmware_locked() && s.files.needs_sync(&s.config, s.device.as_deref()))
    {
        ui.with_mut(|s| s.files.sync(&s.config, s.device.as_deref()));
    }
}
fn defaults_switch(ui: Ui) {
    let enabled = ui.with(|s| s.files.defaults.is_some());
    toggle_enabled(
        "Use editor settings on first boot",
        enabled,
        !ui.with(|s| s.files.firmware_locked()),
        move |value| {
            ui.with_mut(|s| {
                if s.files.firmware_locked() {
                    return;
                }
                s.files
                    .prepare(value.then_some(&s.config), s.device.as_deref())
            })
        },
    );
    if enabled {
        note(
            "The binary contains your keymap, text, macros and settings. Live lock states are excluded. Check for private text before sharing.",
            WARN,
        );
        note(
            "Saved settings on the keyboard take priority after reflashing. These defaults apply when no saved settings exist.",
            MUTED,
        );
        if let Some(error) = ui.with(|s| s.files.bundled().err()) {
            note(format!("Cannot embed editor settings. {error}"), WARN);
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Protocol {
    Native,
    #[default]
    Both,
    Via,
}
impl Protocol {
    fn label(self) -> &'static str {
        match self {
            Self::Native => "Native HID",
            Self::Both => "Native HID + VIA",
            Self::Via => "VIA only",
        }
    }
    fn image(self) -> Option<(&'static [u8], Option<&'static str>)> {
        match self {
            Self::Native => bundle::get(false),
            Self::Both => bundle::get(true),
            Self::Via => bundle::via_only().map(|(bytes, definition)| (bytes, Some(definition))),
        }
    }
    fn filename(self) -> &'static str {
        match self {
            Self::Native => "drop-ctrl-v1.bin",
            Self::Both => "drop-ctrl-v1-native-via.bin",
            Self::Via => "drop-ctrl-v1-via-only.bin",
        }
    }
}
pub fn protocol_picker(ui: Ui, width: f64) {
    sync_bundle(ui);
    select_protocol(ui, ui.with(|s| s.files.protocol), width < 500.);
}
fn select_protocol(ui: Ui, protocol: Protocol, compact: bool) {
    let editable = !ui.with(|s| s.files.firmware_locked());
    weighted("Protocol", 15., INK, 600);
    simulation::choices(
        protocol,
        compact.then_some(["HID", "Both", "VIA"]),
        [Protocol::Native, Protocol::Both, Protocol::Via]
            .map(|value| (value, value.label(), editable && value.image().is_some())),
        move |value| {
            ui.with_mut(|s| {
                if !s.files.firmware_locked() && s.files.protocol != value {
                    s.files.protocol = value;
                    s.files.prepare(
                        s.files.defaults.is_some().then_some(&s.config),
                        s.device.as_deref(),
                    );
                }
            })
        },
    );
    if protocol == Protocol::Via {
        note(
            "VIA only disables native HID. Use VIA to read or edit this firmware.",
            WARN,
        );
    }
}
#[derive(Clone, Default)]
struct Build {
    expanded: bool,
    source: Option<Arc<str>>,
    epoch: u32,
    via: bool,
    running: bool,
    outcome: Option<Result<Artifact>>,
    saved: Option<Result<String>>,
}
#[derive(Clone)]
struct Artifact {
    bytes: Arc<[u8]>,
    backend: String,
}
impl Build {
    fn invalidate(&mut self) {
        self.outcome = None;
        self.saved = None;
    }
    fn finish(&mut self, result: Result<(Vec<u8>, String)>) {
        self.running = false;
        self.outcome = Some(
            result
                .and_then(|(bytes, backend)| {
                    board::check_binary(&bytes).map_err(|e| e.to_string())?;
                    Ok(Artifact {
                        bytes: bytes.into(),
                        backend,
                    })
                })
                .map_err(|e| e.chars().take(4000).collect()),
        );
    }
}
fn start_build(ui: Ui) {
    let request = ui.with_mut(|s| {
        let b = &mut s.files.build;
        if b.running || !builder::available() {
            return None;
        }
        s.files.simulation.custom_changed();
        b.invalidate();
        b.running = true;
        Some((
            b.source.as_deref().unwrap_or(builder::GAME).to_owned(),
            b.via,
        ))
    });
    if let Some((source, via)) = request {
        builder::start(source, via, move |result| {
            ui.with_mut(|s| s.files.build.finish(result));
        });
    }
}
fn save_custom(ui: Ui) {
    let b = ui.with(|s| s.files.build.clone());
    let Some(Ok(image)) = b.outcome else { return };
    run_file_action(move || {
        let filename = if b.via {
            "drop-ctrl-v1-custom-via.bin"
        } else {
            "drop-ctrl-v1-custom.bin"
        };
        let result = platform::save(ui, filename, &image.bytes);
        ui.with_mut(|s| {
            let current = &mut s.files.build;
            if matches!(&current.outcome, Some(Ok(new)) if Arc::ptr_eq(&image.bytes,&new.bytes)) {
                current.saved = Some(result);
            }
        });
    });
}
pub fn custom(ui: Ui, width: f64, full: bool) {
    use compost_components::md3::text_field::{TextFieldLineLimit, text_field};
    card(width, PANEL, move || {
        let b = ui.with(|s| s.files.build.clone());
        heading("Custom Rust", false);
        note(
            "Edit game_mode.rs for the Drop CTRL v1. Builds use the built-in profile. Apply keymap and settings separately.",
            MUTED,
        );
        #[cfg(target_family = "wasm")]
        note(
            "CheerpX by Leaning Technologies loads on demand to compile in this browser.",
            MUTED,
        );
        if !full {
            chip(
                if b.expanded {
                    "Hide source"
                } else {
                    "Edit source"
                },
                b.expanded,
                move || ui.with_mut(|s| s.files.build.expanded = !b.expanded),
            );
            if !b.expanded {
                return;
            }
        }
        let available = builder::available();
        if !available {
            #[cfg(target_family = "wasm")]
            note(
                "Building requires a web package with the build image and cross-origin isolation.",
                WARN,
            );
            #[cfg(not(target_family = "wasm"))]
            note(
                "Build tools unavailable. This package needs the build-vm kernel and root.raw image.",
                WARN,
            );
        }
        if !b.running {
            toggle("Include VIA compatibility", b.via, move |value| {
                ui.with_mut(|s| {
                    s.files.build.via = value;
                    s.files.build.invalidate();
                    s.files.simulation.custom_changed();
                })
            });
        }
        compost_ui::key(b.epoch, || {
            text_field()
                .modifier(Modifier::new().fill_max_width().height(Dp(if full {
                    370.
                } else {
                    246.
                })))
                .line_limit(TextFieldLineLimit::MultiLine)
                .min_width(Dp(0.))
                .font_size(Dp(14.))
                .initial_text(b.source.as_deref().unwrap_or(builder::GAME).to_string())
                .accessibility_label("game_mode.rs")
                .enabled(!b.running)
                .show_scrollbar(false)
                .background_color(color(WELL))
                .text_color(color(INK))
                .shape(rounded(12.))
                .on_change(move |value: String| {
                    ui.with_mut(|s| {
                        let b = &mut s.files.build;
                        b.source = Some(Arc::from(value.as_str()));
                        b.invalidate();
                        s.files.simulation.custom_changed();
                    });
                    value
                });
        });
        #[cfg(not(any(windows, target_family = "wasm")))]
        if full {
            field(
                "Full path to new .bin file",
                ui.with(|s| s.files.paths[1].clone()),
                move |v| ui.with_mut(|s| s.files.paths[1] = v),
            );
        }
        let ready = matches!(b.outcome, Some(Ok(_)));
        let edited = b.source.is_some();
        wrap(move || {
            button(
                if b.running {
                    "Building Rust…"
                } else {
                    "Build firmware"
                },
                true,
                available && !b.running,
                move || start_build(ui),
            );
            button("Restore source", false, edited && !b.running, move || {
                ui.with_mut(|s| {
                    let b = &mut s.files.build;
                    b.source = None;
                    b.epoch = b.epoch.wrapping_add(1);
                    b.invalidate();
                    s.files.simulation.custom_changed();
                })
            });
            if ready {
                button("Save binary", true, true, move || save_custom(ui));
            }
        });
        match b.outcome {
            Some(Ok(a)) => note(
                format!(
                    "{} bytes · {} · Vector checks passed",
                    a.bytes.len(),
                    a.backend
                ),
                TEAL,
            ),
            Some(Err(error)) => note(error, WARN),
            None => note(
                "Building creates a binary in memory. Saving writes a new file without flashing the keyboard.",
                MUTED,
            ),
        }
        if let Some(result) = b.saved {
            match result {
                Ok(msg) => note(msg, TEAL),
                Err(error) => note(error, WARN),
            }
        }
    });
}
#[test]
fn malformed_build_output_cannot_be_saved() {
    let mut b = Build {
        running: true,
        ..Default::default()
    };
    b.finish(Ok((vec![0; 64], "Test VM".into())));
    assert!(!b.running && matches!(b.outcome, Some(Err(_))));
    b.invalidate();
    assert!(b.outcome.is_none());
}
fn inspect(kind: Kind, data: Vec<u8>) -> Result<(Arc<[u8]>, String)> {
    let (format, bytes, v) = if kind == Kind::Firmware && data.starts_with(b"\x7fELF") {
        let image = board::from_elf(&data).map_err(|e| e.to_string())?;
        ("ELF", image.bytes, image.vectors)
    } else {
        let vectors = board::check_binary(&data).map_err(|e| e.to_string())?;
        ("Binary", data, vectors)
    };
    let len = bytes.len();
    Ok((
        bytes.into(),
        format!(
            "{format} · {len} bytes at 0x{:04X}\nInitial stack 0x{:08X} · Reset 0x{:08X}\nPassed address and vector checks. Device identity and reserved flash space remain unverified.",
            board::APPLICATION.start,
            v.stack,
            v.reset
        ),
    ))
}
fn stage_via(editor: &mut Editor, name: &str, data: &[u8]) -> Result<String> {
    if editor.busy {
        return Err("Wait for the keyboard transfer to finish.".into());
    }
    if data.len() > Kind::ViaLayout.limit() {
        return Err("VIA layout exceeds 64 KiB.".into());
    }
    let text = std::str::from_utf8(data).map_err(|_| "Expected a UTF-8 VIA layout export.")?;
    let imported = crate::via_layout::import(text.trim_start_matches('\u{feff}'), &editor.config)?;
    let changed = editor
        .config
        .map
        .keys
        .iter()
        .flatten()
        .zip(imported.map.keys.iter().flatten())
        .filter(|(old, new)| old.code != new.code)
        .count();
    if changed == 0 {
        return Ok(format!(
            "{name} matches the current key bindings. No edits were made."
        ));
    }
    let lost_boot = editor
        .config
        .map
        .layers
        .iter()
        .position(|l| l.name == "fn")
        .zip(KEYS.iter().find(|k| k.id == "esc"))
        .filter(|(layer, key)| {
            matches!(
                editor.config.map.keys[*layer][key.index].code,
                0x7c00 | 0x7e06
            ) && imported.map.keys[*layer][key.index].code == 1
        });
    // Keep all non-binding state, including local text slots, native layer
    // parents, pending LED edits, and live Game mode, intact.
    editor.edit(|c| c.map.keys = imported.map.keys);
    if let Some((layer, key)) = lost_boot {
        editor.layer = layer;
        editor.key = key.index;
        editor.status="Fn + Esc becomes transparent and loses its direct bootloader binding. Review this key before applying.".into();
    }
    let noun = if changed == 1 { "binding" } else { "bindings" };
    Ok(format!(
        "{name} changed {changed} {noun} in the editor. Review the keymap before selecting Apply."
    ))
}
#[cfg(test)]
mod via_tests {
    use super::*;
    #[test]
    #[cfg(all(feature = "loader-test", bundled))]
    fn selected_file_overrides_bundle_and_failed_import_blocks_review() {
        let mut files = Files::default();
        files.protocol = Protocol::Native;
        let imported = Protocol::Both.image().unwrap().0;
        let backup = Protocol::Via.image().unwrap().0;
        files.simulation.load(Kind::Firmware, Arc::from(imported));
        files.result[Kind::Firmware as usize] = Some(Ok("new.bin\nDetails".into()));
        files.simulation.load(Kind::Recovery, Arc::from(backup));
        files.result[Kind::Recovery as usize] = Some(Ok("old.bin\nDetails".into()));
        assert_eq!(
            files.selected_name(Kind::Firmware).as_deref(),
            Some("new.bin")
        );
        assert_eq!(
            files.selected_name(Kind::Recovery).as_deref(),
            Some("old.bin")
        );
        assert!(files.flash_image().unwrap() == imported);
        assert!(files.flash_protocol() == Some(Protocol::Both));
        assert!(files.simulation.backup.as_deref() == Some(backup));
        files.simulation.clear(Kind::Firmware);
        files.result[Kind::Firmware as usize] = Some(Err("invalid".into()));
        assert!(files.flash_image().is_err());
        assert!(files.flash_protocol().is_none());
        assert!(files.simulation.backup.as_deref() == Some(backup));
    }
    #[test]
    fn layout_is_one_edit_while_the_keyboard_snapshot_stays_intact() {
        let mut editor = Editor::default();
        editor.connected = true;
        editor.edit(|c| {
            c.texts[14] = isycat::Text::new("Hej", "HEJ").unwrap();
            c.game.active = true;
            c.paint[4] = Some([25, 180, 120]);
            c.fps = 55;
            c.map.keys[1][10] = isycat::binding(72);
            assert!(c.macros.replace(0, b"existing"));
        });
        let before = editor.config.clone();
        let saved = editor.saved.clone();
        let backup = crate::via_layout::test_layout();
        stage_via(&mut editor, "layout.layout.json", backup.as_bytes()).unwrap();
        assert!(Arc::ptr_eq(&saved, &editor.saved));
        assert!(editor.connected && !editor.busy && editor.changed());
        assert_ne!(
            before.map.keys[0][0].code,
            editor.config.map.keys[0][0].code
        );
        assert!(before.map.keys[1] == editor.config.map.keys[1]);
        let mut expected = before.as_ref().clone();
        expected.map.keys = editor.config.map.keys;
        assert!(*editor.config == expected);
        let again = stage_via(&mut editor, "layout.layout.json", backup.as_bytes()).unwrap();
        assert!(again.contains("No edits"));
        editor.history(true);
        assert!(*editor.config == *before);
        editor.history(false);
        assert!(*editor.config == expected);
    }
    #[test]
    fn transparent_fn_escape_warns_and_focuses_the_affected_binding() {
        let mut editor = Editor::default();
        editor.edit(|c| c.map.keys[2][0] = isycat::binding(0x7c00));
        let mut backup: serde_json::Value =
            serde_json::from_str(&crate::via_layout::test_layout()).unwrap();
        backup["layers"][1][0] = "KC_TRNS".into();
        stage_via(
            &mut editor,
            "layout.layout.json",
            backup.to_string().as_bytes(),
        )
        .unwrap();
        assert!(editor.status.contains("Fn + Esc") && editor.status.contains("bootloader"));
        assert_eq!(editor.config.map.layers[editor.layer].name, "fn");
        assert_eq!(editor.config.map.keys[editor.layer][editor.key].code, 1);
        editor.history(true);
        assert_eq!(
            editor.config.map.keys[editor.layer][editor.key].code,
            0x7c00
        );
        assert!(editor.status.is_empty());
    }
    #[test]
    fn via_layout_import_rejects_bad_input_without_changes() {
        let mut editor = Editor::default();
        let before = editor.config.clone();
        assert_eq!(Kind::ViaLayout.limit(), 65536);
        for data in [vec![0xff], b"{}".to_vec(), vec![b' '; 65537]] {
            assert!(stage_via(&mut editor, "invalid.layout.json", &data).is_err());
        }
        editor.busy = true;
        assert!(
            stage_via(
                &mut editor,
                "busy.layout.json",
                crate::via_layout::test_layout().as_bytes()
            )
            .is_err()
        );
        assert!(Arc::ptr_eq(&before, &editor.config) && !editor.has(true));
    }
}
fn stage(ui: Ui, kind: Kind, file: Result<(String, Vec<u8>)>) {
    // A file picker started before confirmation can resolve asynchronously.
    if ui.with(|s| s.files.firmware_locked()) {
        return;
    }
    let result = file.and_then(|(name, data)| {
        if data.len() > kind.limit() {
            return Err("File is too large.".into());
        }
        match kind {
            Kind::Layout | Kind::Board => layout::load(ui, kind, &name, &data),
            Kind::ViaLayout => ui.with_mut(|s| stage_via(s, &name, &data)),
            Kind::Firmware | Kind::Recovery => {
                let (bytes, facts) = inspect(kind, data)?;
                ui.with_mut(|s| {
                    #[cfg(any(windows, target_family = "wasm"))]
                    s.files.loader.invalidate();
                    s.files.simulation.load(kind, bytes)
                });
                Ok(format!("{name}\n{facts}"))
            }
            Kind::Profile => {
                let text =
                    std::str::from_utf8(&data).map_err(|_| "Expected a UTF-8 YAML profile.")?;
                ui.with_mut(|s| {
                    if s.busy {
                        return Err("Wait for the keyboard transfer to finish.".into());
                    }
                    let mut c = profiles::import_for(text, s.info())?;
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
    ui.with_mut(|s| {
        if result.is_err() {
            #[cfg(any(windows, target_family = "wasm"))]
            if matches!(kind, Kind::Recovery | Kind::Firmware) {
                s.files.loader.invalidate();
            }
            s.files.simulation.clear(kind);
        }
        s.files.result[kind as usize] = Some(result)
    });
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
    fn path(ui: Ui, kind: Kind, _filename: Option<&str>) -> Result<Option<PathBuf>> {
        let path =
            ui.with(|s| PathBuf::from(s.files.paths[kind as usize].trim().trim_matches('"')));
        if !path.is_absolute() {
            return Err("Enter the full path to a file.".into());
        }
        Ok(Some(path))
    }
    #[cfg(windows)]
    mod firmware_picker {
        use super::*;
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        use windows::{
            Win32::{
                Foundation::ERROR_CANCELLED,
                System::Com::*,
                UI::Shell::{Common::COMDLG_FILTERSPEC, *},
            },
            core::{GUID, HRESULT, PCWSTR, w},
        };

        struct Picker {
            id: GUID,
            title: PCWSTR,
            filter: PCWSTR,
            all_files: bool,
        }

        // Stable shell identities isolate Windows' last visited folder for
        // each picker. No path, file handle or filename in app preferences.
        fn picker(kind: Kind) -> Option<Picker> {
            match kind {
                Kind::Firmware => Some(Picker {
                    id: GUID::from_u128(0xa652eb94_4ca8_46cf_9b6c_2749283e8779),
                    title: w!("New firmware"),
                    filter: w!("*.bin;*.elf"),
                    all_files: true,
                }),
                Kind::Recovery => Some(Picker {
                    id: GUID::from_u128(0xdcd4d324_adf2_4ae4_8728_c2b75e1e4d73),
                    title: w!("Fallback"),
                    filter: w!("*.bin"),
                    all_files: false,
                }),
                _ => None,
            }
        }

        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                // SAFETY: constructed only after successful STA initialization.
                unsafe { CoUninitialize() };
            }
        }

        fn accepted(result: windows::core::Result<()>) -> windows::core::Result<bool> {
            match result {
                Ok(()) => Ok(true),
                Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(false),
                Err(e) => Err(e),
            }
        }

        fn choose(picker: Picker) -> windows::core::Result<Option<PathBuf>> {
            // SAFETY: this synchronous dialog runs in a dedicated file-action
            // worker. All COM objects drop before the apartment, string inputs
            // are static and the shell-allocated result is copied then freed.
            unsafe {
                CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
                let _apartment = Apartment;
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                dialog.SetClientGuid(&picker.id)?;
                dialog.SetTitle(picker.title)?;
                dialog.SetOptions(
                    dialog.GetOptions()?
                        | FOS_DONTADDTORECENT
                        | FOS_FORCEFILESYSTEM
                        | FOS_FILEMUSTEXIST
                        | FOS_PATHMUSTEXIST
                        | FOS_NOCHANGEDIR,
                )?;
                let filters = [
                    COMDLG_FILTERSPEC {
                        pszName: picker.title,
                        pszSpec: picker.filter,
                    },
                    COMDLG_FILTERSPEC {
                        pszName: w!("All files"),
                        pszSpec: w!("*.*"),
                    },
                ];
                dialog.SetFileTypes(&filters[..if picker.all_files { 2 } else { 1 }])?;
                if !accepted(dialog.Show(None))? {
                    return Ok(None);
                }
                let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = OsString::from_wide(name.as_wide());
                CoTaskMemFree(Some(name.0.cast()));
                Ok(Some(PathBuf::from(path)))
            }
        }

        pub(super) fn open(kind: Kind) -> Option<Result<Option<PathBuf>>> {
            picker(kind).map(|p| {
                choose(p).map_err(|e| format!("Windows dialog failed ({:#010X}).", e.code().0))
            })
        }

        #[cfg(test)]
        mod tests {
            use super::*;
            #[test]
            fn separate_folder_history_for_firmware_and_fallback() {
                assert_ne!(
                    picker(Kind::Firmware).unwrap().id,
                    picker(Kind::Recovery).unwrap().id
                );
                assert!(picker(Kind::Profile).is_none());
            }
            #[test]
            fn cancellation_is_distinct_from_picker_failure() {
                use windows::core::Error;
                assert!(accepted(Ok(())).unwrap());
                assert!(
                    !accepted(Err(Error::from_hresult(HRESULT::from_win32(
                        ERROR_CANCELLED.0
                    ))))
                    .unwrap()
                );
                assert!(accepted(Err(Error::from_hresult(HRESULT::from_win32(5)))).is_err());
            }
        }
    }

    #[cfg(windows)]
    fn path(_: Ui, kind: Kind, filename: Option<&str>) -> Result<Option<PathBuf>> {
        use std::{ffi::OsString, os::windows::ffi::OsStringExt};
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        if filename.is_none()
            && let Some(result) = firmware_picker::open(kind)
        {
            return result;
        }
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
            (Kind::Layout | Kind::Board, _) => "Board YAML (*.yaml)\0*.yaml\0\0",
            (Kind::ViaLayout, _) => {
                "VIA layout (*.layout.json)\0*.layout.json\0JSON files (*.json)\0*.json\0\0"
            }
            (Kind::Recovery, _) => "Fallback (*.bin)\0*.bin\0\0",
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
            return if code == 0 {
                Ok(None)
            } else {
                Err(format!("Windows dialog failed (0x{code:X})."))
            };
        }
        let len = path
            .iter()
            .position(|&v| v == 0)
            .ok_or("Path is too long.")?;
        Ok(Some(PathBuf::from(OsString::from_wide(&path[..len]))))
    }
    pub fn open(ui: Ui, kind: Kind) {
        let Some(selection) = path(ui, kind, None).transpose() else {
            return;
        };
        let data = selection.and_then(|path| {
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
            if filename == "hardware_layout.yaml" {
                Kind::Layout
            } else if ext == "yaml" {
                Kind::Profile
            } else {
                Kind::Firmware
            },
            Some(filename),
        )?
        .ok_or("No file selected.")?;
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
    use js_sys::{Array, Function, Object, Promise, Reflect};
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
    // Let the browser retain the directory per ID. Never persist a file
    // handle or request permission to read the directory itself.
    fn picker(kind: Kind) -> std::result::Result<Option<Promise>, JsValue> {
        let (id, description, extensions) = match kind {
            Kind::Firmware => (
                "dittokeys-firmware",
                "New firmware",
                Array::of2(&".bin".into(), &".elf".into()),
            ),
            Kind::Recovery => ("dittokeys-fallback", "Fallback", Array::of1(&".bin".into())),
            _ => return Ok(None),
        };
        let window = js_sys::global();
        let show = Reflect::get(&window, &"showOpenFilePicker".into())?;
        if show.is_undefined() {
            return Ok(None);
        }
        let accept = Object::new();
        Reflect::set(&accept, &"application/octet-stream".into(), &extensions)?;
        let filter = Object::new();
        Reflect::set(&filter, &"description".into(), &description.into())?;
        Reflect::set(&filter, &"accept".into(), &accept)?;
        let options = Object::new();
        Reflect::set(&options, &"id".into(), &id.into())?;
        Reflect::set(&options, &"types".into(), &Array::of1(&filter))?;
        let request = show.dyn_into::<Function>()?.call1(&window, &options)?;
        Ok(Some(request.dyn_into()?))
    }

    async fn selected(request: Promise) -> Result<Option<web_sys::File>> {
        let handles = match JsFuture::from(request).await {
            Ok(value) => value,
            Err(error) => {
                let name = Reflect::get(&error, &"name".into())
                    .ok()
                    .and_then(|v| v.as_string());
                if name.as_deref() == Some("AbortError") {
                    return Ok(None);
                }
                return Err("The browser could not open the file picker.".into());
            }
        };
        let error = "Unable to open the selected file.";
        let handle = handles.dyn_into::<Array>().map_err(|_| error)?.get(0);
        let request = Reflect::get(&handle, &"getFile".into())
            .and_then(|f| f.dyn_into::<Function>())
            .and_then(|f| f.call0(&handle))
            .and_then(|v| v.dyn_into::<Promise>())
            .map_err(|_| error)?;
        JsFuture::from(request)
            .await
            .and_then(|v| v.dyn_into::<web_sys::File>())
            .map(Some)
            .map_err(|_| error.into())
    }

    async fn read(ui: Ui, kind: Kind, file: web_sys::File) {
        if file.size() > kind.limit() as f64 {
            return stage(ui, kind, Err("File is too large.".into()));
        }
        let bytes = JsFuture::from(file.array_buffer())
            .await
            .map(|b| (file.name(), js_sys::Uint8Array::new(&b).to_vec()))
            .map_err(|_| "Unable to read the selected file.".into());
        stage(ui, kind, bytes);
    }

    pub fn open(ui: Ui, kind: Kind) {
        // Start synchronously during user activation. Only use the ordinary
        // input when the API is absent, never retry a failed or cancelled pick.
        match picker(kind) {
            Ok(Some(request)) => {
                return spawn_local(async move {
                    match selected(request).await {
                        Ok(Some(file)) => read(ui, kind, file).await,
                        Ok(None) => {}
                        Err(error) => stage(ui, kind, Err(error)),
                    }
                });
            }
            Err(_) => {
                return stage(
                    ui,
                    kind,
                    Err("The browser could not open the file picker.".into()),
                );
            }
            Ok(None) => {}
        }
        let input: HtmlInputElement = match create("input") {
            Ok(input) => input,
            Err(e) => return stage(ui, kind, Err(e)),
        };
        input.set_type("file");
        input.set_accept(
            if matches!(kind, Kind::Profile | Kind::Layout | Kind::Board) {
                ".yaml"
            } else if kind == Kind::ViaLayout {
                ".layout.json,.json,application/json"
            } else if kind == Kind::Recovery {
                ".bin,application/octet-stream"
            } else {
                ".bin,.elf,application/octet-stream"
            },
        );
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
            read(ui, kind, file).await;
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
        if kind == Kind::Layout {
            "Full path to layout or new export .yaml"
        } else if kind == Kind::Board {
            "Full path to board.yaml"
        } else if kind == Kind::Profile {
            "Full path to .yaml file"
        } else if kind == Kind::ViaLayout {
            "Full path to VIA .layout.json export"
        } else if kind == Kind::Recovery {
            "Full path to recovery .bin"
        } else {
            "Full path to firmware or export file"
        },
        ui.with(|s| s.files.paths[i].clone()),
        move |v| {
            ui.with_mut(|s| {
                s.files.paths[i] = v;
                s.files.result[i] = None;
                s.files.simulation.clear(kind);
            })
        },
    );
    wrap(move || {
        button(
            if kind == Kind::Layout {
                "Open hardware layout"
            } else if kind == Kind::Board {
                "Check against board.yaml"
            } else if kind == Kind::Profile {
                "Load YAML"
            } else if kind == Kind::ViaLayout {
                "Import VIA layout"
            } else if kind == Kind::Recovery {
                "Choose recovery .bin"
            } else {
                "Check firmware"
            },
            kind != Kind::Recovery,
            ui.with(|s| {
                if matches!(kind, Kind::Layout | Kind::Board) {
                    !s.files.layout.as_ref().is_some_and(|w| w.dirty())
                } else {
                    !s.busy
                }
            }),
            move || {
                run_file_action(move || platform::open(ui, kind));
            },
        );
        if kind == Kind::Profile {
            chip("Export YAML", false, move || {
                let data = ui.with(|s| profiles::export_for(&s.config, s.info()));
                run_file_action(move || {
                    let result = platform::save(ui, "drop-ctrl-v1.yaml", data.as_bytes());
                    ui.with_mut(|s| s.files.result[i] = Some(result));
                });
            });
        } else if kind == Kind::ViaLayout && ui.with(|s| matches!(s.files.result[i], Some(Ok(_)))) {
            chip("Review keymap", false, move || {
                ui.with_mut(|s| s.navigate(Page::Keymap))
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
    });
    card(width, PANEL, move || {
        group_title("VIA layout", Some("drop-ctrl-v1"));
        note(
            "Choose a Drop CTRL .layout.json backup exported by VIA (up to 64 KiB). Only key bindings change, in one undoable edit.",
            MUTED,
        );
        file_controls(ui, Kind::ViaLayout);
        note(
            "Four-layer v12 backups keep your native AltGr layer. Macros, text and settings stay as they are. Use YAML for full profiles.",
            MUTED,
        );
    })
}

#[cfg(any(windows, target_family = "wasm"))]
fn firmware_heading(ui: Ui, more: State<bool>) {
    use compost_components::md3::button::{ButtonVariant, button};
    let open = more.get();
    row()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp(4.), Dp(4.)),
        )
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            weighted_at(
                Modifier::new().weight(1.),
                "Update firmware",
                24.,
                INK,
                500,
                false,
            );
            button()
                .variant(ButtonVariant::Text)
                .enabled(!ui.with(|s| s.files.loader.running() || s.files.loader.reviewing()))
                .animate_pressed_shape(remember(editor::motion_enabled).get())
                .accessibility_label(if open {
                    "Hide advanced options"
                } else {
                    "Advanced options"
                })
                .on_click(move || {
                    if !ui.with(|s| s.files.loader.running() || s.files.loader.reviewing()) {
                        more.set(!more.get())
                    }
                })
                .child(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(6.))
                        .children(move || {
                            weighted("Advanced options", 14., ACCENT, 500);
                            symbol(
                                if open {
                                    round::ARROW_DROP_UP_SVG
                                } else {
                                    round::ARROW_DROP_DOWN_SVG
                                },
                                ACCENT,
                                20.,
                            );
                        });
                });
        });
}
pub fn firmware(ui: Ui, width: f64) {
    let width = width.min(840.);
    boxed()
        .modifier(Modifier::new().fill_max_width())
        .alignment(Alignment::TopCenter)
        .children(move || {
            column()
                .modifier(Modifier::new().width(Dp(width)))
                .item_spacing(Dp(16.))
                .children(move || firmware_content(ui, width));
        });
}
fn firmware_content(ui: Ui, width: f64) {
    #[cfg(any(windows, target_family = "wasm"))]
    let more = remember(|| false);
    let expanded = remember(|| false);
    let editable = !ui.with(|s| s.files.firmware_locked());
    sync_bundle(ui);
    #[cfg(any(windows, target_family = "wasm"))]
    {
        firmware_heading(ui, more);
        loader::panel(ui, width, more.get());
        if !more.get() {
            return;
        }
    }
    weighted("Export firmware", 18., INK, 500);
    card(width, PANEL, move || {
        let protocol = ui.with(|s| s.files.protocol);
        select_protocol(ui, protocol, width < 500.);
        let Some((_, definition)) = protocol.image() else {
            note("No firmware is bundled with this build.", MUTED);
            return;
        };
        defaults_switch(ui);
        let files = ui.with(|s| s.files.clone());
        let Ok(bytes) = files.bundled() else { return };
        if let Err(e) = board::check_binary(bytes) {
            note(e.to_string(), WARN);
            return;
        }
        wrap(move || {
            button("Save firmware .bin", false, editable, move || {
                save_firmware(ui)
            });
            if let Some(definition) = definition {
                button("Save VIA definition", false, editable, move || {
                    save_bundle(
                        ui,
                        if protocol == Protocol::Via {
                            "drop-ctrl-v1-via-only.json"
                        } else {
                            "drop-ctrl-v1-native-via.json"
                        },
                        definition.as_bytes(),
                    )
                });
            }
        });
        if let Some(result) = ui.with(|s| s.files.exported.clone()) {
            match result {
                Ok(text) => note(text, MUTED),
                Err(error) => note(error, WARN),
            }
        }
    });
    #[cfg(not(any(windows, target_family = "wasm")))]
    card(width, PANEL, move || file_controls(ui, Kind::Firmware));
    weighted("Tools", 18., INK, 500);
    card(width, PANEL, move || {
        row()
            .modifier(Modifier::new().fill_max_width())
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .item_spacing(Dp(16.))
            .children(move || {
                column()
                    .modifier(Modifier::new().weight(1.))
                    .item_spacing(Dp(4.))
                    .children(|| {
                        weighted("Offline simulation", 16., INK, 500);
                        note("Test an update without changing the keyboard.", MUTED);
                    });
                button(
                    if expanded.get() {
                        "Hide simulation"
                    } else {
                        "Open simulation"
                    },
                    false,
                    editable,
                    move || expanded.set(!expanded.get()),
                );
            });
    });
    if expanded.get() {
        simulation::panel(ui, width);
    }
}
fn save_bundle(ui: Ui, name: &'static str, data: &'static [u8]) {
    run_file_action(move || {
        let result = platform::save(ui, name, data);
        ui.with_mut(|s| s.files.exported = Some(result));
    })
}
fn save_firmware(ui: Ui) {
    sync_bundle(ui);
    let files = ui.with(|s| s.files.clone());
    let protocol = files.protocol;
    let name = if files.defaults.is_some() {
        protocol.filename().replace(".bin", "-profile.bin")
    } else {
        protocol.filename().to_string()
    };
    run_file_action(move || {
        let result = files.bundled().and_then(|bytes| {
            board::check_binary(bytes).map_err(|e| e.to_string())?;
            platform::save(ui, &name, bytes)
        });
        ui.with_mut(|s| {
            if s.files.protocol == protocol
                && match (&s.files.defaults, &files.defaults) {
                    (Some(a), Some(b)) => Arc::ptr_eq(&a.config, &b.config),
                    (None, None) => true,
                    _ => false,
                }
            {
                s.files.exported = Some(result);
            }
        });
    });
}
