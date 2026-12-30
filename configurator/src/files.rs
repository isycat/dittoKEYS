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
    // Park inactive offline previews, including unstaged fields and source history.
    layouts: [Option<Arc<layout::Workspace>>; layout::BOARD_COUNT],
    simulation: simulation::Simulation,
    build: Build,
    protocol: Protocol,
    defaults: Option<Prepared>,
    exported: Option<Result<String>>,
    /// What the file picker is up for, and the directory each kind was last
    /// found in.
    #[cfg(not(target_family = "wasm"))]
    asking: Option<Ask>,
    #[cfg(not(target_family = "wasm"))]
    last: [Option<String>; 6],
    result: [Option<Result<String>>; 6],
}
impl Files {
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn profile_picker(
        &mut self,
        save: bool,
    ) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
        let start = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("docs")
            .join("rust-mockup");
        self.profile_picker_at(&start, save)
    }

    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn profile_picker_at(
        &mut self,
        start: &std::path::Path,
        save: bool,
    ) -> std::sync::mpsc::Receiver<Option<std::path::PathBuf>> {
        assert!(start.is_dir(), "missing fixture {}", start.display());
        let (reply, answer) = std::sync::mpsc::channel();
        // The picker restores selection by matching the path read from disk.
        // Use the platform separator even for relative test directories.
        self.last[Kind::Profile as usize] = Some(
            start
                .components()
                .collect::<std::path::PathBuf>()
                .to_string_lossy()
                .into_owned(),
        );
        self.asking = Some(Ask {
            kind: Kind::Profile,
            save: save.then(|| "draft.yaml".into()),
            reply,
        });
        answer
    }

    pub fn choosing_file(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        return self.asking.is_some();
        #[cfg(target_family = "wasm")]
        false
    }
}
/// A file that a worker waits for. Nothing in reply means none was chosen.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
struct Ask {
    kind: Kind,
    /// The name to save as, or none to open one.
    save: Option<String>,
    reply: std::sync::mpsc::Sender<Option<std::path::PathBuf>>,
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

    pub(crate) fn firmware_locked(&self) -> bool {
        #[cfg(any(windows, target_family = "wasm"))]
        return self.loader.running() || self.loader.reviewing();
        #[cfg(not(any(windows, target_family = "wasm")))]
        false
    }

    /// Whether closing the window now would lose what is written here.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn unsaved(&self) -> bool {
        self.build.source.is_some()
            || self
                .layouts
                .iter()
                .chain([&self.layout])
                .flatten()
                .any(|w| w.edited())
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
    switch_row(
        "Use editor settings on first boot",
        enabled,
        move |value: bool| {
            ui.with_mut(|s| {
                if s.files.firmware_locked() {
                    return;
                }
                s.files
                    .prepare(value.then_some(&s.config), s.device.as_deref())
            })
        },
    )
    .enabled(!ui.with(|s| s.files.firmware_locked()));
    if enabled {
        warn(
            "The binary contains your keymap, text, macros and settings. Live lock states are excluded. Check for private text before sharing.",
        );
        note(
            "Saved settings on the keyboard take priority after reflashing. These defaults apply when no saved settings exist.",
        );
        if let Some(error) = ui.with(|s| s.files.bundled().err()) {
            warn(format!("Cannot embed editor settings. {error}"));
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
pub fn protocol_picker(ui: Ui) {
    sync_bundle(ui);
    // The three names need more room than a column of names leaves them.
    text("Protocol").color(quiet());
    protocol_choice(ui);
    protocol_warning(ui);
}
fn select_protocol(ui: Ui) {
    text("Protocol").style(Ditto::types().title);
    protocol_choice(ui);
    protocol_warning(ui);
}
fn protocol_choice(ui: Ui) {
    const PROTOCOLS: [Protocol; 3] = [Protocol::Native, Protocol::Both, Protocol::Via];
    let protocol = ui.with(|s| s.files.protocol);
    let editable = !ui.with(|s| s.files.firmware_locked());
    button_group(
        PROTOCOLS
            .map(|value| {
                Choice::new(value, value.label()).enabled(editable && value.image().is_some())
            })
            .into(),
        protocol,
        move |value: Protocol| {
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
}
fn protocol_warning(ui: Ui) {
    if ui.with(|s| s.files.protocol) == Protocol::Via {
        warn("VIA only disables native HID. Use VIA to read or edit this firmware.");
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
/// The Rust of game mode and its build: a page of its own, or a card on the
/// Device page that opens the source inside it.
pub fn custom(ui: Ui, width: f64, full: bool) {
    if full {
        beside(
            width,
            TWO_COLUMNS,
            vec![
                (910., std::rc::Rc::new(move |w| source_card(ui, w))),
                (420., std::rc::Rc::new(move |w| build_card(ui, w, true))),
            ],
        );
    } else {
        build_card(ui, width, false);
    }
}
fn source_card(ui: Ui, width: f64) {
    card(move || {
        let edited = ui.with(|s| s.files.build.source.is_some());
        titled("game_mode.rs", move || {
            if edited {
                badge("Edited");
            }
        });
        note("Edit game_mode.rs for the Drop CTRL v1. Builds use the built-in profile. Apply keymap and settings separately.");
        source_field(ui, EDITOR);
    }).modifier(Modifier::new().width(Dp(width)));
}
fn source_field(ui: Ui, height: f64) {
    let b = ui.with(|s| s.files.build.clone());
    compost_ui::key(b.epoch, || {
        code_editor(
            b.source.as_deref().unwrap_or(builder::GAME).to_string(),
            move |value: String| {
                ui.with_mut(|s| {
                    let b = &mut s.files.build;
                    b.source = Some(Arc::from(value.as_str()));
                    b.invalidate();
                    s.files.simulation.custom_changed();
                })
            },
            "game_mode.rs",
        )
        .syntax(ditto::rust_syntax)
        .enabled(!b.running)
        .modifier(wide().height(Dp(height)));
    });
}
fn build_card(ui: Ui, width: f64, full: bool) {
    card(move || {
        let b = ui.with(|s| s.files.build.clone());
        #[cfg(target_family = "wasm")]
        note("CheerpX by Leaning Technologies loads on demand to compile in this browser.");
        if !full {
            note("Edit game_mode.rs for the Drop CTRL v1. Builds use the built-in profile. Apply keymap and settings separately.");
            button(if b.expanded {
                    "Hide source"
                } else {
                    "Edit source"
                }, move || ui.with_mut(|s| s.files.build.expanded = !b.expanded)).icon(DittoIcons::CODE);
            if b.expanded {
                source_field(ui, EDITOR_SMALL);
            }
        }
        let available = builder::available();
        if !available {
            #[cfg(target_family = "wasm")]
            warn("Building requires a web package with the build image and cross-origin isolation.");
            #[cfg(not(target_family = "wasm"))]
            warn("Build tools unavailable. This package needs the build-vm kernel and root.raw image.");
        }
        switch_row("Include VIA compatibility", b.via, move |value| {
                ui.with_mut(|s| {
                    s.files.build.via = value;
                    s.files.build.invalidate();
                    s.files.simulation.custom_changed();
                })
            }).enabled(!b.running);
        let ready = matches!(b.outcome, Some(Ok(_)));
        let edited = b.source.is_some();
        wrap(move || {
            button(if b.running {
                    "Building Rust…"
                } else {
                    "Build firmware"
                }, move || start_build(ui)).kind(ButtonKind::Main).enabled(available && !b.running);
            button("Restore source", move || {
                ui.with_mut(|s| {
                    let b = &mut s.files.build;
                    b.source = None;
                    b.epoch = b.epoch.wrapping_add(1);
                    b.invalidate();
                    s.files.simulation.custom_changed();
                })
            }).enabled(edited && !b.running);
            button("Save binary", move || save_custom(ui)).icon(icons::SAVE).enabled(ready);
        });
        match b.outcome {
            Some(Ok(a)) => note(format!(
                    "{} bytes · {} · Vector checks passed",
                    a.bytes.len(),
                    a.backend
                )),
            Some(Err(error)) => warn(error),
            None => note("Building creates a binary in memory. Saving writes a new file without flashing the keyboard."),
        }
        if let Some(result) = b.saved {
            outcome(result)
        }
    }).title("Custom Rust").modifier(Modifier::new().width(Dp(width)));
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
    editor.stage(|c| c.map.keys = imported.map.keys);
    if let Some((layer, key)) = lost_boot {
        editor.layer = layer;
        editor.key = key.index;
        editor.status="Fn + Esc becomes transparent and loses its direct bootloader binding. Review this key before applying.".into();
    }
    let noun = if changed == 1 { "binding" } else { "bindings" };
    Ok(format!(
        "{name} changed {changed} {noun} in the editor. Review the keymap before selecting Send to keyboard."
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
/// What work off the interface's thread ends with once the window has closed.
fn closed<T>() -> Result<T> {
    Err("The window was closed.".into())
}
/// Keep the layout we started from across both the picker and the file read.
struct Opening {
    kind: Kind,
    layout: Option<Arc<layout::Workspace>>,
}
fn open_file(ui: Ui, kind: Kind) {
    let layout = if matches!(kind, Kind::Layout | Kind::Board) {
        let Some(workspace) = layout::staged(ui) else {
            return;
        };
        Some(workspace)
    } else {
        None
    };
    run_file_action(move || platform::open(ui, Opening { kind, layout }));
}
fn stage(ui: Ui, opening: Opening, file: Result<(String, Vec<u8>)>) {
    let Opening { kind, layout } = opening;
    // A file picker started before confirmation can resolve asynchronously.
    // The window may have closed by then too.
    if ui.try_with(|s| s.files.firmware_locked()) != Some(false) {
        return;
    }
    let result = file.and_then(|(name, data)| {
        if data.len() > kind.limit() {
            return Err("File is too large.".into());
        }
        match kind {
            Kind::Layout | Kind::Board => {
                let previous = layout.as_deref().ok_or("The layout is no longer open.")?;
                layout::load(ui, previous, kind, &name, &data)
            }
            Kind::ViaLayout => ui
                .try_with_mut(|s| stage_via(s, &name, &data))
                .unwrap_or_else(closed),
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
                ui.try_with_mut(|s| {
                    if s.busy {
                        return Err("Wait for the keyboard transfer to finish.".into());
                    }
                    let mut c = profiles::import_for(text, s.info())?;
                    c.game.active = s.config.game.active;
                    s.stage(|old| *old = c);
                    s.load_text(s.text_slot);
                    Ok(format!(
                        "{name} loaded in the editor. Review the settings before sending them to the keyboard."
                    ))
                })
                .unwrap_or_else(closed)
            }
        }
    });
    ui.try_with_mut(|s| {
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
    /// Puts the file picker up and waits for its answer, off the interface's
    /// thread.
    fn path(ui: Ui, kind: Kind, save: Option<&str>) -> Option<PathBuf> {
        let (reply, answer) = std::sync::mpsc::channel();
        ui.with_mut(|s| {
            s.files.asking = Some(Ask {
                kind,
                save: save.map(str::to_owned),
                reply,
            })
        });
        answer.recv().ok().flatten()
    }
    fn answer(ui: Ui, path: Option<PathBuf>) {
        ui.with_mut(|s| {
            let Some(ask) = s.files.asking.take() else {
                return;
            };
            if let Some(directory) = path.as_ref().and_then(|p| p.parent()) {
                s.files.last[ask.kind as usize] = Some(directory.to_string_lossy().into_owned());
            }
            let _ = ask.reply.send(path);
        });
    }
    /// The file picker, while a file is asked for.
    pub fn picker(ui: Ui) -> bool {
        use ditto::{FileBrowser, FileChoice, FileKind, FileWork, file_picker};
        let Some(ask) = ui.with(|s| s.files.asking.clone()) else {
            return false;
        };
        let ending = ask
            .save
            .as_deref()
            .and_then(|name| name.rsplit_once('.'))
            .map(|(_, ending)| ending);
        let (title, kinds) = match (ask.kind, ending) {
            (Kind::Profile, None) => (
                "Load YAML",
                vec![FileKind::new("dittoKEYS profile", [".yaml"])],
            ),
            (Kind::Profile, _) => (
                "Export YAML",
                vec![FileKind::new("dittoKEYS profile", [".yaml"])],
            ),
            (Kind::Layout, None) => (
                "Open hardware layout",
                vec![FileKind::new("Board YAML", [".yaml"])],
            ),
            (Kind::Layout, _) => (
                "Export layout YAML",
                vec![FileKind::new("Board YAML", [".yaml"])],
            ),
            (Kind::Board, _) => ("Open YAML", vec![FileKind::new("Board YAML", [".yaml"])]),
            (Kind::ViaLayout, _) => (
                "Import VIA layout",
                vec![
                    FileKind::new("VIA layout", [".layout.json"]),
                    FileKind::new("JSON files", [".json"]),
                ],
            ),
            (Kind::Recovery, _) => ("Fallback", vec![FileKind::new("Fallback", [".bin"])]),
            (Kind::Firmware, None) => (
                "New firmware",
                vec![FileKind::new("Firmware", [".bin", ".elf"])],
            ),
            (Kind::Firmware, Some("json")) => (
                "Save VIA definition",
                vec![FileKind::new("VIA definition", [".json"])],
            ),
            (Kind::Firmware, Some(_)) => (
                "Save firmware .bin",
                vec![FileKind::new("Firmware", [".bin"])],
            ),
        };
        let disk =
            remember(|| std::rc::Rc::new(disk::System) as std::rc::Rc<dyn ditto::Disk>).get();
        let start = remember(|| {
            ui.with(|s| s.files.last[ask.kind as usize].clone())
                .or_else(disk::start)
        })
        .get();
        let browser = FileBrowser::remember(
            disk.clone(),
            start.as_deref(),
            FileChoice::new().kinds(kinds),
        );
        file_picker(
            title,
            if ask.save.is_some() {
                FileWork::Save
            } else {
                FileWork::Open
            },
            disk,
            browser,
            move |chosen: Vec<String>| answer(ui, chosen.first().map(PathBuf::from)),
            move || answer(ui, None),
        )
        .name(ask.save.unwrap_or_default());
        true
    }
    pub fn open(ui: Ui, opening: Opening) {
        let kind = opening.kind;
        let Some(path) = path(ui, kind, None) else {
            return;
        };
        let data = (|| {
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
        })();
        stage(ui, opening, data);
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
        )
        .ok_or("No file selected.")?;
        if path
            .extension()
            .is_none_or(|s| !s.eq_ignore_ascii_case(ext))
        {
            return Err(format!("Choose a new file ending in .{ext}."));
        }
        // The picker has asked before it gives a file that is there already.
        // Such a file stays whole until the new one is.
        let part = path.with_extension(format!("{ext}.part"));
        let write = |to: &std::path::Path| {
            let mut f = File::create_new(to)?;
            f.write_all(data).and_then(|_| f.sync_all())
        };
        if path.exists() {
            write(&part)
                .and_then(|_| std::fs::rename(&part, &path))
                .inspect_err(|e| {
                    if e.kind() != std::io::ErrorKind::AlreadyExists {
                        let _ = std::fs::remove_file(&part);
                    }
                })
        } else {
            write(&path)
        }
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

    async fn read(ui: Ui, opening: Opening, file: web_sys::File) {
        if file.size() > opening.kind.limit() as f64 {
            return stage(ui, opening, Err("File is too large.".into()));
        }
        let bytes = JsFuture::from(file.array_buffer())
            .await
            .map(|b| (file.name(), js_sys::Uint8Array::new(&b).to_vec()))
            .map_err(|_| "Unable to read the selected file.".into());
        stage(ui, opening, bytes);
    }

    pub fn open(ui: Ui, opening: Opening) {
        let kind = opening.kind;
        // Start synchronously during user activation. Only use the ordinary
        // input when the API is absent, never retry a failed or cancelled pick.
        match picker(kind) {
            Ok(Some(request)) => {
                return spawn_local(async move {
                    match selected(request).await {
                        Ok(Some(file)) => read(ui, opening, file).await,
                        Ok(None) => {}
                        Err(error) => stage(ui, opening, Err(error)),
                    }
                });
            }
            Err(_) => {
                return stage(
                    ui,
                    opening,
                    Err("The browser could not open the file picker.".into()),
                );
            }
            Ok(None) => {}
        }
        let input: HtmlInputElement = match create("input") {
            Ok(input) => input,
            Err(e) => return stage(ui, opening, Err(e)),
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
            read(ui, opening, file).await;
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
            move || open_file(ui, kind),
        )
        .icon(if kind == Kind::Profile || kind == Kind::ViaLayout {
            DittoIcons::UPLOAD_FILE
        } else {
            DittoIcons::FOLDER_OPEN
        })
        .enabled(matches!(kind, Kind::Layout | Kind::Board) || !ui.with(|s| s.busy));
        if kind == Kind::Profile {
            button("Export YAML", move || {
                let data = ui.with(|s| profiles::export_for(&s.config, s.info()));
                run_file_action(move || {
                    let result = platform::save(ui, "drop-ctrl-v1.yaml", data.as_bytes());
                    ui.with_mut(|s| s.files.result[i] = Some(result));
                });
            })
            .icon(icons::SAVE);
        } else if kind == Kind::ViaLayout && ui.with(|s| matches!(s.files.result[i], Some(Ok(_)))) {
            button("Review keymap", move || {
                ui.with_mut(|s| s.navigate(Page::Keymap))
            });
        }
    });
    if let Some(result) = ui.with(|s| s.files.result[i].clone()) {
        outcome(result)
    }
}
/// What a flash asks before it starts.
#[cfg(all(feature = "loader-test", any(windows, target_family = "wasm")))]
pub fn review(ui: Ui) {
    let state = ui.with(|s| {
        let loader = &s.files.loader;
        (loader.reviewing() && !loader.running()).then(|| loader.clone())
    });
    if let Some(state) = state {
        loader::job::controls(ui, &state)
    }
}
/// The file picker, while a file is asked for. A browser puts up its own.
pub fn picker(ui: Ui) -> bool {
    #[cfg(not(target_family = "wasm"))]
    return platform::picker(ui);
    #[cfg(target_family = "wasm")]
    {
        let _ = ui;
        false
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
    card(move || {
        note("Load settings into the editor or export your current edits. Profiles include typed text and exclude live lock states.");
        #[cfg(not(target_family = "wasm"))]
        note("Exporting over an existing file asks first.");
        file_controls(ui, Kind::Profile);
    }).title("Keyboard profile").modifier(Modifier::new().width(Dp(width)));
    card(move || {
        titled_from("VIA layout", Some("drop-ctrl-v1"));
        note("Choose a Drop CTRL .layout.json backup exported by VIA (up to 64 KiB). Only key bindings change, in one undoable edit.");
        file_controls(ui, Kind::ViaLayout);
        note("Four-layer v12 backups keep your native AltGr layer. Macros, text and settings stay as they are. Use YAML for full profiles.");
    }).modifier(Modifier::new().width(Dp(width)));
}

pub fn firmware(ui: Ui, width: f64) {
    let width = width.min(COLUMN);
    boxed()
        .modifier(wide())
        .alignment(Alignment::TopCenter)
        .children(move || {
            column()
                .modifier(Modifier::new().width(Dp(width)))
                .item_spacing(Dp(GAP_L))
                .children(move || firmware_content(ui, width));
        });
}
fn firmware_content(ui: Ui, width: f64) {
    sync_bundle(ui);
    #[cfg(any(windows, target_family = "wasm"))]
    {
        // What an ordinary update never needs starts out of sight.
        let more = remember(|| false);
        firmware_heading(ui, more);
        loader::panel(ui);
        if more.get() {
            advanced(ui, width);
        }
    }
    #[cfg(not(any(windows, target_family = "wasm")))]
    advanced(ui, width);
}
#[cfg(any(windows, target_family = "wasm"))]
fn firmware_heading(ui: Ui, more: State<bool>) {
    let open = more.get();
    let locked = move || ui.with(|s| s.files.firmware_locked());
    row()
        .modifier(wide())
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            text("Update firmware")
                .modifier(weight(1.))
                .style(Ditto::types().heads_up);
            button(
                if open {
                    "Hide advanced options"
                } else {
                    "Advanced options"
                },
                move || {
                    if !locked() {
                        more.set(!more.get())
                    }
                },
            )
            .kind(ButtonKind::Text)
            .icon(if open {
                DittoIcons::KEYBOARD_ARROW_UP
            } else {
                DittoIcons::KEYBOARD_ARROW_DOWN
            })
            .enabled(!locked());
        });
}
fn advanced(ui: Ui, width: f64) {
    let expanded = remember(|| false);
    let editable = !ui.with(|s| s.files.firmware_locked());
    #[cfg(all(feature = "loader-test", any(windows, target_family = "wasm")))]
    loader::recovery(ui);
    part("Export firmware");
    card(move || {
        let protocol = ui.with(|s| s.files.protocol);
        select_protocol(ui);
        let Some((_, definition)) = protocol.image() else {
            note("No firmware is bundled with this build.");
            return;
        };
        defaults_switch(ui);
        let files = ui.with(|s| s.files.clone());
        let Ok(bytes) = files.bundled() else { return };
        if let Err(e) = board::check_binary(bytes) {
            warn(e.to_string());
            return;
        }
        wrap(move || {
            button("Save firmware .bin", move || save_firmware(ui))
                .icon(icons::SAVE)
                .enabled(editable);
            if let Some(definition) = definition {
                button("Save VIA definition", move || {
                    save_bundle(
                        ui,
                        if protocol == Protocol::Via {
                            "drop-ctrl-v1-via-only.json"
                        } else {
                            "drop-ctrl-v1-native-via.json"
                        },
                        definition.as_bytes(),
                    )
                })
                .icon(icons::SAVE)
                .enabled(editable);
            }
        });
        if let Some(result) = ui.with(|s| s.files.exported.clone()) {
            match result {
                Ok(text) => note(text),
                Err(error) => warn(error),
            }
        }
    })
    .modifier(Modifier::new().width(Dp(width)));
    #[cfg(not(any(windows, target_family = "wasm")))]
    card(move || file_controls(ui, Kind::Firmware)).modifier(Modifier::new().width(Dp(width)));
    part("Tools");
    action_row(
        icons::SCIENCE,
        quiet(),
        "Offline simulation",
        "Test an update without changing the keyboard.",
        move || {
            button(
                if expanded.get() {
                    "Hide simulation"
                } else {
                    "Open simulation"
                },
                move || expanded.set(!expanded.get()),
            )
            .enabled(editable);
        },
    );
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
