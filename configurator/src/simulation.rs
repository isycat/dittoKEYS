//! Offline only. The simulator owns synthetic flash and cannot open a port.
use super::*;
use firmware_image::update::{Phase, Progress, Simulator};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Source {
    #[default]
    Bundle,
    Imported,
    Custom,
}

#[derive(Clone, Default)]
pub(super) struct Simulation {
    source: Source,
    pub(super) imported: Option<Arc<[u8]>>,
    pub(super) backup: Option<Arc<[u8]>>,
    // The editor is snapshotted for rendering. Keep the flash buffers out of
    // both the snapshots and the undo history.
    machine: Option<Arc<Mutex<Simulator>>>,
    error: Option<String>,
    epoch: u32,
}
impl Simulation {
    fn reset(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.machine = None;
        self.error = None;
    }
    pub(super) fn bundle_changed(&mut self) {
        if self.source == Source::Bundle {
            self.reset()
        }
    }
    pub(super) fn custom_changed(&mut self) {
        if self.source == Source::Custom {
            self.reset()
        }
    }
    pub(super) fn clear(&mut self, kind: Kind) {
        match kind {
            Kind::Profile | Kind::ViaLayout | Kind::Layout | Kind::Board => return,
            Kind::Recovery => self.backup = None,
            Kind::Firmware => {
                self.imported = None;
                if self.source != Source::Imported {
                    return;
                }
            }
        }
        self.reset();
    }
    pub(super) fn load(&mut self, kind: Kind, bytes: Arc<[u8]>) {
        match kind {
            Kind::Profile | Kind::ViaLayout | Kind::Layout | Kind::Board => return,
            Kind::Recovery => self.backup = Some(bytes),
            Kind::Firmware => {
                self.imported = Some(bytes);
                self.source = Source::Imported;
            }
        }
        self.reset();
    }
    fn begin(&mut self, candidate: &[u8]) {
        self.reset();
        let Some(recovery) = &self.backup else {
            self.error = Some("Choose a recovery binary first.".into());
            return;
        };
        match Simulator::new(candidate, recovery, 1) {
            Ok(machine) => self.machine = Some(Arc::new(Mutex::new(machine))),
            Err(error) => self.error = Some(format!("Simulation refused. {error}")),
        }
    }
    fn advance(&mut self, epoch: u32) -> bool {
        if epoch != self.epoch || self.error.is_some() {
            return false;
        }
        let Some(machine) = &self.machine else {
            return false;
        };
        let mut machine = machine.lock().unwrap();
        let phase = machine.progress().phase;
        if !running(phase) {
            return false;
        }
        // Process a bounded amount per frame and render every phase boundary.
        for _ in 0..8 {
            match machine.step() {
                Ok(next) if next.phase != phase => return running(next.phase),
                Ok(_) => {}
                Err(e) => {
                    self.error = Some(format!("Simulation stopped. {e}"));
                    return false;
                }
            }
        }
        true
    }
    fn recover(&mut self) {
        let Some(machine) = &self.machine else {
            return;
        };
        self.epoch = self.epoch.wrapping_add(1);
        self.error = machine
            .lock()
            .unwrap()
            .recover()
            .err()
            .map(|e| format!("Cannot simulate recovery. {e}"));
    }
}
impl Files {
    fn candidate(&self) -> Option<&[u8]> {
        match self.simulation.source {
            Source::Bundle => self.bundled().ok(),
            Source::Imported => self.simulation.imported.as_deref(),
            Source::Custom => self
                .build
                .outcome
                .as_ref()?
                .as_ref()
                .ok()
                .map(|a| &*a.bytes),
        }
    }
    fn start_simulation(&mut self) {
        // No source remains borrowed across frames. Re-check the exact inputs
        // when starting, so an earlier successful check cannot be reused.
        let mut next = self.simulation.clone();
        if next.source == Source::Bundle
            && let Err(error) = self.bundled()
        {
            next.reset();
            next.error = Some(error);
        } else if let Some(bytes) = self.candidate() {
            next.begin(bytes);
        } else {
            next.reset();
            next.error = Some("Choose an available image.".into());
        }
        self.simulation = next;
    }
}

fn running(phase: Phase) -> bool {
    matches!(
        phase,
        Phase::Erase | Phase::Program | Phase::Verify | Phase::Activate
    )
}
pub(super) fn choices<T: Copy + Eq + Send + Sync + 'static>(
    selected: T,
    compact_labels: Option<[&'static str; 3]>,
    options: [(T, &'static str, bool); 3],
    on_select: impl Fn(T) + Copy + Send + Sync + 'static,
) {
    use compost_components::md3::segmented_buttons::{
        SegmentedButtonDefaults, segmented_button, single_choice_segmented_button_row,
    };
    single_choice_segmented_button_row()
        .modifier(Modifier::new().width(Dp(540.)))
        .equal_width(true)
        .content(move |mode| {
            for (i, (value, label, enabled)) in options.into_iter().enumerate() {
                segmented_button(value == selected)
                    .selection_mode(mode)
                    .enabled(enabled)
                    .label(compact_labels.map_or(label, |labels| labels[i]))
                    .content_padding(compost_foundation::modifier::Padding::symmetric(
                        Dp(if compact_labels.is_some() { 4. } else { 6. }),
                        Dp(8.),
                    ))
                    .accessibility_label(label)
                    .shape(SegmentedButtonDefaults::item_shape(
                        i,
                        options.len(),
                        SegmentedButtonDefaults::shape(),
                    ))
                    .on_click(move || on_select(value));
            }
        });
}

fn firmware_source(ui: Ui, busy: bool) {
    let files = ui.with(|s| s.files.clone());
    let selected = files.simulation.source;
    let protocol = files.protocol;
    let custom = files.build.outcome.as_ref().is_some_and(|b| b.is_ok());
    weighted("Firmware source", 17., INK, 600);
    choices(
        selected,
        None,
        [
            (
                Source::Bundle,
                "Bundled",
                !busy && protocol.image().is_some(),
            ),
            (
                Source::Imported,
                "Imported",
                !busy && files.simulation.imported.is_some(),
            ),
            (Source::Custom, "Custom build", !busy && custom),
        ],
        move |source| {
            ui.with_mut(|s| {
                let sim = &mut s.files.simulation;
                if sim.source != source {
                    sim.reset();
                    sim.source = source;
                }
            })
        },
    );
    if selected == Source::Bundle && protocol.image().is_some() && !busy {
        select_protocol(ui, protocol, false);
        defaults_switch(ui);
    }
    if let Some(bytes) = files.candidate() {
        let protocol = match selected {
            Source::Imported => "Imported application",
            Source::Bundle => protocol.label(),
            Source::Custom if files.build.via => "Custom native HID + VIA",
            Source::Custom => "Custom native HID",
        };
        let profile = if selected == Source::Bundle && files.defaults.is_some() {
            " · Editor defaults"
        } else {
            ""
        };
        note(
            format!("{protocol} · {} bytes{profile}", bytes.len()),
            MUTED,
        );
    } else if selected != Source::Bundle || files.defaults.is_none() {
        note(
            "Check a firmware file above or choose an available build.",
            MUTED,
        );
    }
}

fn recovery_file(ui: Ui, busy: bool) {
    weighted("Recovery image", 17., INK, 600);
    note(
        "Choose a separate .bin that works on your board, such as your original QMK v12. Keep a copy outside the app.",
        MUTED,
    );
    if !busy {
        file_controls(ui, Kind::Recovery);
    } else if let Some(Ok(info)) = ui.with(|s| s.files.result[Kind::Recovery as usize].clone()) {
        note(info, TEAL);
    }
}

fn divider() {
    surface()
        .modifier(Modifier::new().fill_max_width().height(Dp(1.)))
        .style(fill(CHIP));
}

fn render_progress(p: Progress, protected: bool, v12: bool) {
    let action = if p.recovering { "Recovery" } else { "Update" };
    let phase = match p.phase {
        Phase::Erase => "Erasing application blocks",
        Phase::Program => "Writing application pages",
        Phase::Verify => "Verifying application bytes",
        Phase::Activate => "Activating image",
        Phase::Complete => "Complete",
        Phase::Interrupted => "Interrupted",
        Phase::Failed => "Failed",
    };
    weighted(format!("{action} · {phase}"), 17., INK, 600);
    if running(p.phase) {
        let fraction = p.done.min(p.total) as f32 / p.total.max(1) as f32;
        compost_components::md3::progress::linear_progress_indicator()
            .progress(fraction)
            .modifier(Modifier::new().fill_max_width().height(Dp(8.)))
            .color(color(ACCENT))
            .track_color(color(CHIP))
            .accessibility_label("Simulation progress");
        note(
            format!(
                "{} / {} · {} blocks · {} pages",
                p.done, p.total, p.blocks, p.pages
            ),
            MUTED,
        );
    } else {
        note(
            format!("{} erase blocks · {} program pages", p.blocks, p.pages),
            MUTED,
        );
        if p.phase == Phase::Complete {
            note(
                if p.recovering {
                    "The model restored the recovery image."
                } else {
                    "The model verified the candidate image."
                },
                TEAL,
            );
        } else {
            note(
                "The simulated application may be incomplete. Test recovery from your backup.",
                WARN,
            );
        }
    }
    note(
        if v12 {
            "Recovery matches the QMK v12 SHA-256 digest."
        } else {
            "Recovery passed image checks but differs from the known QMK v12 binary."
        },
        MUTED,
    );
    if protected {
        note("Simulated bootloader and storage unchanged.", TEAL);
    } else {
        note("Simulated bootloader or storage changed.", WARN);
    }
}

pub(super) fn panel(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        sync_bundle(ui);
        group_title("Offline update simulation", Some("drop-ctrl-v1"));
        note(
            "Runs in memory with one SmartEEPROM block per sector. Nothing is written to the keyboard.",
            TEAL,
        );
        divider();
        let files = ui.with(|s| s.files.clone());
        let simulation = &files.simulation;
        let progress = simulation.machine.as_ref().map(|m| {
            let m = m.lock().unwrap();
            (m.progress(), m.protected_unchanged(), m.recovery_is_v12())
        });
        let locked = files.firmware_locked();
        let busy = progress.as_ref().is_some_and(|(p, _, _)| running(p.phase))
            && simulation.error.is_none();
        let epoch = simulation.epoch;
        compost_ui::launch((epoch, busy, locked), async move {
            if !busy || locked {
                return;
            }
            loop {
                compost_ui::with_frame_time(|_| ()).await;
                if !ui.with_mut(|s| s.files.simulation.advance(epoch)) {
                    break;
                }
            }
        });

        if width >= 940. {
            row()
                .modifier(Modifier::new().fill_max_width())
                .item_spacing(Dp(28.))
                .children(move || {
                    column()
                        .modifier(Modifier::new().weight(1.))
                        .item_spacing(Dp(12.))
                        .children(move || firmware_source(ui, busy || locked));
                    column()
                        .modifier(Modifier::new().weight(1.))
                        .item_spacing(Dp(12.))
                        .children(move || recovery_file(ui, busy || locked));
                });
        } else {
            firmware_source(ui, busy || locked);
            divider();
            recovery_file(ui, busy || locked);
        }
        divider();
        if let Some(error) = &simulation.error {
            note(error, WARN);
        }
        if let Some((p, protected, v12)) = progress {
            render_progress(p, protected, v12);
        }
        note(
            "A pass cannot confirm safe flashing, device identity, bootloader access, startup or physical recovery.",
            WARN,
        );
        let ready = files.candidate().is_some() && simulation.backup.is_some();
        let can_recover = progress.is_some_and(|(p, _, _)| {
            !running(p.phase) && !(p.phase == Phase::Complete && p.recovering)
        });
        wrap(move || {
            if busy {
                button("Interrupt simulation", false, !locked, move || {
                    ui.with_mut(|s| {
                        if let Some(m) = &s.files.simulation.machine {
                            m.lock().unwrap().interrupt();
                        }
                    })
                });
            } else {
                if can_recover {
                    button("Simulate recovery", true, !locked, move || {
                        ui.with_mut(|s| s.files.simulation.recover())
                    });
                }
                button(
                    "Simulate update",
                    !can_recover,
                    ready && !locked,
                    move || {
                        ui.with_mut(|s| {
                            s.files.sync(&s.config, s.device.as_deref());
                            s.files.start_simulation();
                        })
                    },
                );
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(bundled, not(target_family = "wasm")))]
    #[compost]
    fn preview() {
        let ui = remember(|| {
            let mut editor = Editor::default();
            let (bytes, summary) =
                inspect(Kind::Recovery, bundle::get(true).unwrap().0.to_vec()).unwrap();
            editor.files.simulation.load(Kind::Recovery, bytes);
            editor.files.result[Kind::Recovery as usize] =
                Some(Ok(format!("both-isycat.bin\n{summary}")));
            editor
        });
        material_theme().child(move || panel(ui, 530.));
    }

    #[cfg(all(bundled, not(target_family = "wasm")))]
    #[test]
    #[ignore = "Requires a graphics adapter and bundled firmware"]
    fn interrupt_and_restore_from_panel() {
        use compost_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
            headless::{HeadlessConfig, write_png_file},
        };
        let (width, height) = (530, 1200);
        let mut renderer = EntryPoint::new(preview)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width,
                height,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(3);
        let label = "Use editor settings on first boot";
        let summary = String::from(
            "Saved settings on the keyboard take priority after reflashing. These defaults apply when no saved settings exist.",
        );
        assert!(
            renderer
                .inspect_components()
                .matching_label(&summary)
                .next()
                .is_none()
        );
        for (action, after, expected, file) in [
            (label, 3, summary.as_str(), "offline-defaults"),
            (
                "Simulate update",
                2,
                "Interrupt simulation",
                "offline-update",
            ),
            (
                "Interrupt simulation",
                2,
                "Simulate recovery",
                "offline-interrupted",
            ),
            (
                "Simulate recovery",
                150,
                "The model restored the recovery image.",
                "offline-restored",
            ),
        ] {
            let node = renderer
                .inspect_components()
                .matching_label(action)
                .filter_map(|n| n.bounds())
                .next()
                .unwrap();
            let x = if action == label {
                width as f32 - 40.
            } else {
                node.x + node.width / 2.
            };
            let point = PxPosition::from_f32_xy(x, node.y + node.height / 2.);
            renderer.pointer_move(MOUSE_POINTER_ID, point);
            renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.step_frame();
            renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            renderer.render_frames(after);
            let pixels = renderer.read_pixels().unwrap();
            write_png_file(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../target")
                    .join(format!("{file}.png")),
                width,
                height,
                &pixels,
            )
            .unwrap();
            assert!(
                renderer
                    .inspect_components()
                    .matching_label(expected)
                    .next()
                    .is_some(),
                "missing {expected}"
            );
        }
    }
    #[test]
    fn refuses_missing_or_invalid_inputs_and_clears_stale_state() {
        let mut files = Files::default();
        files.simulation.load(Kind::Firmware, Arc::from([0u8; 32]));
        files.start_simulation();
        assert!(
            files
                .simulation
                .error
                .as_deref()
                .unwrap()
                .contains("recovery")
        );
        files.simulation.load(Kind::Recovery, Arc::from([0u8; 32]));
        assert!(files.simulation.error.is_none());
        files.start_simulation();
        assert!(files.simulation.machine.is_none() && files.simulation.error.is_some());
        files.simulation.clear(Kind::Firmware);
        assert!(files.candidate().is_none());
        assert!(inspect(Kind::Recovery, b"\x7fELF".to_vec()).is_err());
    }

    #[cfg(bundled)]
    #[test]
    fn editor_defaults_target_only_the_selected_bundle() {
        let mut files = Files::default();
        assert!(files.defaults.is_none());
        let mut config = Arc::new(Config::default());
        let edits = Arc::make_mut(&mut config);
        edits.fps = 64;
        edits.texts[14] = isycat::Text::new("Hej!", "HEY").unwrap();
        assert!(edits.macros.replace(2, b"example"));
        let backup = Arc::from(bundle::get(false).unwrap().0);
        files.simulation.load(Kind::Recovery, backup);
        for protocol in [Protocol::Native, Protocol::Both, Protocol::Via] {
            files.protocol = protocol;
            files.prepare(Some(&config), None);
            let original = protocol.image().unwrap().0;
            let bytes = files.bundled().unwrap();
            assert_ne!(bytes.as_ptr(), original.as_ptr());
            let payload = config.encode().unwrap();
            assert!(bytes.windows(payload.len()).any(|p| p == payload));
            let expected = bytes.to_vec();
            files.start_simulation();
            let active = config.game.active;
            Arc::make_mut(&mut config).game.active = !active;
            files.sync(&config, None);
            assert!(files.bundled().unwrap() == expected);
            {
                let mut m = files.simulation.machine.as_ref().unwrap().lock().unwrap();
                m.run().unwrap();
                let start = board::APPLICATION.start as usize;
                assert!(&m.flash()[start..start + expected.len()] == expected);
            }
            Arc::make_mut(&mut config).fps += 1;
            files.sync(&config, None);
            assert!(files.simulation.machine.is_none());
            assert!(files.bundled().unwrap() != expected);
            files.prepare(None, None);
            assert!(files.bundled().unwrap() == original);
        }
    }

    #[test]
    #[cfg(bundled)]
    fn defaults_translate_remote_names_and_reject_missing_destinations() {
        let mut files = Files::default();
        let mut device = Device::parse(&std::array::from_fn(|i| {
            isycat::descriptor(i as u8).unwrap().to_string()
        }))
        .unwrap();
        let mut config = Config::default();
        config.settings.groups = 1;
        let config = Arc::new(config);
        files.prepare(Some(&config), None);
        device.remap_names.swap(0, 1);
        device.remap_names.pop();
        // Same Arc and same bytes, but now in the remote order.
        files.sync(&config, Some(&device));
        let mut expected = (*config).clone();
        expected.settings.groups = 2 | (Device::offline().behaviour.groups & 16);
        let payload = expected.encode().unwrap();
        assert!(
            files
                .bundled()
                .unwrap()
                .windows(payload.len())
                .any(|x| x == payload)
        );
        device.remap_names.push("custom_shortcut".into());
        files.sync(&config, Some(&device));
        assert!(files.bundled().unwrap_err().contains("custom_shortcut"));
        assert!(files.candidate().is_none());
    }

    #[test]
    fn failed_preparation_never_substitutes_stock_firmware() {
        let mut files = Files::default();
        let invalid = Arc::new(Config {
            fps: 255,
            ..Config::default()
        });
        files.prepare(Some(&invalid), None);
        assert!(files.bundled().is_err());
        assert!(files.candidate().is_none());
        files.start_simulation();
        assert!(files.simulation.machine.is_none() && files.simulation.error.is_some());
        let imported: Arc<[u8]> = Arc::from([42; 32]);
        files.simulation.load(Kind::Firmware, imported.clone());
        assert_eq!(files.candidate(), Some(&*imported));
        files.prepare(None, None);
        assert_eq!(files.candidate(), Some(&*imported));
    }
    #[cfg(bundled)]
    #[test]
    fn protocol_options_reach_separate_validated_images() {
        let mut files = Files::default();
        let backup = Arc::from(bundle::get(false).unwrap().0);
        files.simulation.load(Kind::Recovery, backup);
        for protocol in [Protocol::Both, Protocol::Via] {
            files.protocol = protocol;
            files.simulation.bundle_changed();
            let expected = protocol.image().unwrap();
            assert!(expected.1.is_some());
            assert_eq!(files.candidate().unwrap().len(), expected.0.len());
            files.start_simulation();
            let s = &mut files.simulation;
            assert!(s.error.is_none(), "{:?}", s.error);
            for _ in 0..1024 {
                if !s.advance(s.epoch) {
                    break;
                }
            }
            let m = s.machine.as_ref().unwrap().lock().unwrap();
            assert_eq!(m.progress().phase, Phase::Complete);
            let start = board::APPLICATION.start as usize;
            assert!(&m.flash()[start..start + expected.0.len()] == expected.0);
        }
    }

    #[cfg(bundled)]
    #[test]
    fn bundled_simulation_interrupt_and_recovery() {
        let mut files = Files::default();
        let (backup, _) = inspect(Kind::Recovery, bundle::get(true).unwrap().0.to_vec()).unwrap();
        files.simulation.load(Kind::Recovery, backup);
        files.start_simulation();
        let s = &mut files.simulation;
        assert!(s.error.is_none(), "{:?}", s.error);
        assert!(s.advance(s.epoch));
        let original = s.epoch;
        s.machine.as_ref().unwrap().lock().unwrap().interrupt();
        assert!(!s.advance(original));
        s.recover();
        assert!(!s.advance(original));
        for _ in 0..1024 {
            if !s.advance(s.epoch) {
                break;
            }
        }
        {
            let machine = s.machine.as_ref().unwrap().lock().unwrap();
            assert_eq!(machine.progress().phase, Phase::Complete);
            assert!(machine.progress().recovering && machine.protected_unchanged());
        }
        s.bundle_changed();
        assert!(s.machine.is_none());
    }
}
