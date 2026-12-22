//! Drop CTRL updater. Detection never opens a serial port.
use super::*;
#[cfg(any(not(feature = "loader-test"), all(windows, test, bundled)))]
use firmware_image::Image;
#[cfg(any(not(feature = "loader-test"), all(windows, test, bundled)))]
use firmware_image::samba::Error as ProbeError;
#[cfg(target_family = "wasm")]
#[path = "loader_web.rs"]
mod web;
#[cfg(all(windows, any(not(feature = "loader-test"), all(test, bundled))))]
use firmware_image::samba::{Preview, Probe};
#[cfg(windows)]
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};

#[cfg(windows)]
#[path = "loader_port.rs"]
mod port;

#[cfg(feature = "loader-test")]
#[path = "loader_backup.rs"]
mod backup;
#[cfg(feature = "loader-test")]
#[path = "loader_job.rs"]
mod job;
#[cfg(feature = "loader-test")]
#[path = "loader_ram.rs"]
mod ram;
#[cfg(all(feature = "loader-test", target_family = "wasm"))]
use job::{Job, execute};

#[derive(Clone, Default)]
pub(super) struct Check {
    #[cfg(windows)]
    ports: Vec<String>,
    #[cfg(windows)]
    interfaces: Vec<(String, std::ffi::OsString)>,
    #[cfg(windows)]
    port_error: Option<String>,
    running: bool,
    activity: &'static str,
    percent: Option<u8>,
    generation: u64,
    status: Option<Result<String>>,
    #[cfg(feature = "loader-test")]
    approval: Option<job::Approval>,
    #[cfg(all(feature = "loader-test", test))]
    review_example: bool,
    #[cfg(feature = "loader-test")]
    verified: Option<job::Verified>,
    #[cfg(feature = "loader-test")]
    export: Option<Arc<[u8]>>,
}

impl Check {
    #[cfg(feature = "loader-test")]
    pub(super) fn keyboard_read(&mut self) {
        // A fresh HID session supersedes any previous serial session,
        // including a pending approval or a disconnected loader.
        if !self.running {
            self.invalidate();
        }
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }

    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.status = None;
        self.percent = None;
        self.activity = "";
        #[cfg(feature = "loader-test")]
        {
            self.approval = None;
            self.verified = None;
            self.export = None;
        }
    }
}

#[cfg(any(not(feature = "loader-test"), all(windows, test, bundled)))]
fn reason(e: ProbeError) -> String {
    match e {
        ProbeError::Mismatch(address) => {
            format!("Recovery file or erased padding differs at 0x{address:08X}.")
        }
        ProbeError::Chip => "Unexpected chip. Expected a SAMD51J18A.".into(),
        ProbeError::Version(reply) => format!("Unknown bootloader version {reply}"),
        ProbeError::Register(issue) => issue.to_string(),
        ProbeError::Image | ProbeError::Recovery => "Invalid firmware or fallback file.".into(),
        _ => "Invalid or incomplete bootloader reply.".into(),
    }
}

#[cfg(all(windows, any(not(feature = "loader-test"), all(test, bundled))))]
fn compare(link: &mut (impl Read + Write), image: &Image, backup: &[u8]) -> Result<Preview> {
    let mut probe = Probe::new(image, backup).map_err(reason)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut buf = [0u8; 500];
    while let Some(command) = probe.request() {
        if Instant::now() >= deadline {
            return Err("Bootloader check timed out.".into());
        }
        link.write_all(command.as_bytes())
            .map_err(|e| format!("Bootloader request failed. {e}"))?;
        let expected = probe.reply_len();
        let limit = expected.unwrap_or(127);
        let mut used = 0;
        while used < limit {
            if Instant::now() >= deadline {
                return Err("Bootloader check timed out.".into());
            }
            match link.read(&mut buf[used..limit]) {
                Ok(0) => break,
                Ok(n) => used += n,
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => break,
                Err(e) => return Err(format!("Bootloader disconnected. {e}")),
            }
            if expected.is_none()
                && (buf[..used].ends_with(b"\n\r") || buf[..used].ends_with(b"\r\n"))
            {
                break;
            }
        }
        if used == 0 || expected.is_some_and(|len| len != used) {
            return Err("Bootloader reply timed out or was truncated.".into());
        }
        probe.receive(&buf[..used], true).map_err(reason)?;
    }
    probe
        .preview()
        .ok_or_else(|| "Bootloader check incomplete.".into())
}

#[cfg(not(feature = "loader-test"))]
fn check(ui: Ui, name: String) {
    let request = ui.with_mut(|s| {
        let files = &mut s.files;
        if files.loader.running || s.busy {
            return None;
        }
        #[cfg(windows)]
        if !files.loader.ports.contains(&name) {
            return None;
        }
        files.sync(&s.config, s.device.as_deref());
        let backup = files.simulation.backup.clone()?;
        let bytes = files.flash_image().ok()?.to_vec();
        files.loader.invalidate();
        files.loader.running = true;
        s.busy = true;
        Some((files.loader.generation, bytes, backup))
    });
    let Some((generation, bytes, backup)) = request else {
        return;
    };
    let image = board::check_binary(&bytes)
        .map(|vectors| Image {
            address: board::APPLICATION.start,
            bytes,
            vectors,
        })
        .map_err(|e| e.to_string());
    let finish = move |result: Result<firmware_image::samba::Preview>| {
        let result = result.map(|p| {
            format!(
                "{:?} · {} recovery bytes matched. No flash writes.",
                p.loader, p.backup_bytes
            )
        });
        ui.with_mut(|s| {
            let state = &mut s.files.loader;
            state.running = false;
            s.busy = false;
            if state.generation == generation {
                state.status = Some(result);
            }
        });
    };
    #[cfg(windows)]
    run_file_action(move || {
        finish(image.and_then(|image| compare(&mut port::open(&name)?, &image, &backup)))
    });
    #[cfg(target_family = "wasm")]
    {
        let _ = name;
        wasm_bindgen_futures::spawn_local(async move {
            finish(match image {
                Ok(image) => web::check(&image, &backup).await,
                Err(e) => Err(e),
            })
        });
    }
}

impl Check {
    pub(super) fn reviewing(&self) -> bool {
        #[cfg(all(feature = "loader-test", test))]
        if self.review_example {
            return true;
        }
        #[cfg(feature = "loader-test")]
        return self.approval.is_some();
        #[cfg(not(feature = "loader-test"))]
        false
    }
}

use compost_components::md3::list_item::{
    ListItemDefaults, ListItemPosition, ListItemVerticalAlignment, list_item,
};

fn item(
    position: ListItemPosition,
    asset: Asset,
    label: &'static str,
    detail: String,
    action: impl Fn() + Send + Sync + 'static,
) {
    let mut colors = ListItemDefaults::colors(&MaterialColorScheme::dark());
    colors.container_color = color(PANEL);
    list_item()
        .modifier(Modifier::new().fill_max_width())
        .position(position)
        .colors(colors)
        .min_height(Dp(80.))
        .vertical_alignment(ListItemVerticalAlignment::Center)
        .leading(move || {
            surface()
                .style(fill(CHIP))
                .shape(rounded(20.))
                .modifier(size(40., 40.))
                .content_alignment(Alignment::Center)
                .child(move || symbol(asset, ACCENT, 22.));
        })
        .content(move || weighted(label, 16., INK, 500))
        .supporting_content(move || {
            text(detail.clone())
                .style(compost_components::md3::theme::TextStyle {
                    font_size: Dp(14.),
                    line_height: Some(Dp(20.)),
                    font_weight: 400,
                    font_family: Some("Roboto"),
                    letter_spacing: Dp(0.),
                })
                .color(color(MUTED));
        })
        .trailing(action);
}

fn action(
    label: &'static str,
    name: &'static str,
    primary: bool,
    enabled: bool,
    click: impl Fn() + Send + Sync + 'static,
) {
    use compost_components::md3::button::{ButtonSize, ButtonVariant, button};
    button()
        .modifier(Modifier::new().width(Dp(152.)))
        .content_padding(compost_foundation::modifier::Padding::symmetric(
            Dp(10.),
            Dp(8.),
        ))
        .size(ButtonSize::Small)
        .variant(if primary {
            ButtonVariant::Filled
        } else {
            ButtonVariant::Tonal
        })
        .color(color(if primary { ACCENT } else { 0x343243 }))
        .content_color(color(if primary { DARK } else { INK }))
        .animate_pressed_shape(remember(editor::motion_enabled).get())
        .enabled(enabled)
        .accessibility_label(name)
        .on_click(click)
        .child(move || {
            text(label).single_line(true);
        });
}

fn file(ui: Ui, kind: Kind) {
    let new = kind == Kind::Firmware;
    let (position, asset, title, name) = if new {
        (
            ListItemPosition::First,
            round::MEMORY_SVG,
            "New firmware",
            "Choose new firmware .bin",
        )
    } else {
        (
            ListItemPosition::Middle,
            round::KEYBOARD_SVG,
            "Fallback",
            "Choose fallback .bin",
        )
    };
    let (detail, selected, enabled) = ui.with(|s| {
        let f = &s.files;
        let selected = f.selected_name(kind);
        let description = match (&selected, &f.result[kind as usize]) {
            (Some(name), _) => name.clone(),
            (_, Some(Err(e))) => e.clone(),
            _ if new => format!("Included · {}", f.protocol.label()),
            _ if cfg!(feature = "loader-test") => {
                "Optional · A working .bin you can reinstall".into()
            }
            _ => "Choose the current firmware file".into(),
        };
        (
            description,
            f.result[kind as usize].is_some(),
            !s.busy && !f.loader.running && !f.loader.reviewing(),
        )
    });
    let label = if selected {
        "Change file"
    } else if new {
        "Choose firmware"
    } else {
        "Choose fallback"
    };
    item(position, asset, title, detail, move || {
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .item_spacing(Dp(4.))
            .children(move || {
                if selected {
                    use compost_components::md3::button::{ButtonVariant, button};
                    button()
                        .variant(ButtonVariant::Text)
                        .accessibility_label(if new {
                            "Return to included firmware"
                        } else {
                            "Remove fallback"
                        })
                        .enabled(enabled)
                        .modifier(Modifier::new().width(Dp(44.)))
                        .content_padding(compost_foundation::modifier::Padding::symmetric(
                            Dp(4.),
                            Dp(4.),
                        ))
                        .on_click(move || reset_file(ui, kind))
                        .child(move || {
                            symbol(
                                if new {
                                    round::UNDO_SVG
                                } else {
                                    round::CLOSE_SVG
                                },
                                MUTED,
                                20.,
                            )
                        });
                }
                action(label, name, false, enabled, move || {
                    if ui.with(|s| !s.files.loader.running() && !s.files.loader.reviewing()) {
                        run_file_action(move || platform::open(ui, kind))
                    }
                });
            });
    });
}

fn reset_file(ui: Ui, kind: Kind) {
    ui.with_mut(|s| {
        if s.busy || s.files.loader.running || s.files.loader.reviewing() {
            return;
        }
        s.files.result[kind as usize] = None;
        s.files.simulation.clear(kind);
        s.files.loader.invalidate();
    });
}

fn progress(percent: Option<u8>) {
    use compost_components::md3::progress::linear_progress_indicator;
    column()
        .modifier(Modifier::new().width(Dp(152.)))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .item_spacing(Dp(6.))
        .children(move || {
            if let Some(value) = percent {
                weighted(format!("{value}%"), 14., ACCENT, 600);
                linear_progress_indicator()
                    .accessibility_label("Firmware progress")
                    .modifier(size(152., 4.))
                    .progress(f32::from(value) / 100.);
            } else if editor::motion_enabled() {
                linear_progress_indicator()
                    .accessibility_label("Firmware progress")
                    .modifier(size(152., 4.));
            } else {
                weighted("Please wait", 14., MUTED, 500);
            }
        });
}

pub(super) fn panel(ui: Ui, width: f64, advanced: bool) {
    #[cfg(windows)]
    port::watch(ui);
    let (state, ready, idle, fallback) = ui.with(|s| {
        let f = &s.files;
        let backup = f.simulation.backup.is_some();
        let recovery_ok = cfg!(feature = "loader-test") || backup;
        (
            f.loader.clone(),
            !f.loader.running && recovery_ok && f.flash_image().is_ok(),
            !s.busy && !s.connected && !f.loader.running && !f.loader.reviewing(),
            backup,
        )
    });
    #[cfg(windows)]
    let ports = state.ports.clone();
    #[cfg(target_family = "wasm")]
    let ports = vec![String::new()];
    let detected = !ports.is_empty();
    let single = ports.len() == 1;
    let port = ports.first().cloned().unwrap_or_default();
    let running = state.running;
    let percent = state.percent;
    let connected = ui.with(|s| s.connected);
    // Discovery keeps polling. A dismissal applies to this error only and
    // must not change the watcher's knowledge of the current interfaces.
    let dismissed = remember(|| None::<String>);
    #[cfg(windows)]
    let port_error = state.port_error.as_deref();
    #[cfg(not(windows))]
    let port_error: Option<&str> = None;
    if dismissed.with(|e| e.is_some() && e.as_deref() != port_error) {
        dismissed.set(None);
    }
    let discovery = port_error.filter(|_| dismissed.with(Option::is_none));
    let result = state
        .status
        .as_ref()
        .filter(|_| !running && !state.reviewing());
    #[cfg(feature = "loader-test")]
    let result_title = state
        .verified
        .filter(|_| !running)
        .map(|result| match result {
            job::Verified::Installed(Some(Protocol::Via)) => "VIA firmware verified",
            job::Verified::Installed(_) => "Firmware verified",
            job::Verified::Restored => "Recovery verified",
        });
    #[cfg(not(feature = "loader-test"))]
    let result_title: Option<&'static str> = None;
    let verified = result_title.is_some();
    let (status, hint) = if running {
        (
            if state.activity.is_empty() {
                "Checking keyboard"
            } else {
                state.activity
            },
            "Keep this window open and the keyboard plugged in.",
        )
    } else if state.reviewing() {
        ("Drop CTRL detected", "No changes have been made yet.")
    } else if let Some(title) = result_title {
        (title, "Check the keyboard after it restarts.")
    } else if let Some(Err(_)) = result {
        ("Firmware operation stopped", "")
    } else if let Some(Ok(_)) = result {
        (
            if !cfg!(feature = "loader-test") {
                "Firmware checked"
            } else if cfg!(windows) {
                "Backup saved"
            } else {
                "Backup download requested"
            },
            "",
        )
    } else if let Some(error) = discovery {
        ("Couldn’t detect update mode", error)
    } else if connected {
        (
            "Keyboard connected",
            "Press Fn+Esc or hold Fn+B for half a second to enter update mode.",
        )
    } else if !detected {
        (
            "Waiting for update mode",
            "Press Fn+Esc or hold Fn+B for half a second and release.",
        )
    } else if !single {
        ("Multiple keyboards", "Choose a keyboard below to continue.")
    } else if !idle {
        (
            "Waiting for disconnect",
            "Finish the current keyboard session.",
        )
    } else if cfg!(windows) {
        ("Update mode detected", "Review the update before flashing.")
    } else {
        (
            "Update mode",
            "Press Fn+Esc, then select your keyboard when prompted.",
        )
    };
    let label = if cfg!(feature = "loader-test") {
        "Flash firmware"
    } else {
        "Check keyboard"
    };
    let detail = match result {
        Some(Ok(s) | Err(s)) => s.clone(),
        None => hint.into(),
    };
    let discovery_error =
        !running && !state.reviewing() && !verified && result.is_none() && discovery.is_some();
    let error = matches!(result, Some(Err(_))) || discovery_error;
    let dismissible = error || (!verified && result.is_some());
    let generation = state.generation;
    let reviewing = state.reviewing();
    column()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(ListItemDefaults::SEGMENTED_GAP)
        .children(move || {
            file(ui, Kind::Firmware);
            file(ui, Kind::Recovery);
            let port = port.clone();
            item(
                ListItemPosition::Last,
                if error {
                    round::ERROR_OUTLINE_SVG
                } else if verified {
                    round::CHECK_CIRCLE_SVG
                } else {
                    round::USB_SVG
                },
                status,
                detail.clone(),
                move || {
                    if running {
                        progress(percent);
                        return;
                    }
                    if reviewing {
                        return;
                    }
                    let port = port.clone();
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(4.))
                        .children(move || {
                            if dismissible {
                                icon_button(
                                    round::CLOSE_SVG,
                                    "Dismiss firmware message",
                                    true,
                                    move || {
                                        if discovery_error {
                                            #[cfg(windows)]
                                            dismissed.set(
                                                ui.with(|s| s.files.loader.port_error.clone()),
                                            );
                                        } else {
                                            ui.with_mut(|s| {
                                                let current = &mut s.files.loader;
                                                if current.generation == generation
                                                    && !current.running
                                                {
                                                    current.status = None;
                                                }
                                            });
                                        }
                                    },
                                );
                            }
                            if verified && !detected {
                                return;
                            }
                            let name = port.clone();
                            action(label, label, true, single && idle && ready, move || {
                                #[cfg(feature = "loader-test")]
                                job::review(ui, name.clone(), false);
                                #[cfg(not(feature = "loader-test"))]
                                check(ui, name.clone());
                            });
                        });
                },
            );
        });
    #[cfg(feature = "loader-test")]
    if state.reviewing() && !running {
        let review = state.clone();
        card(width, PANEL, move || job::controls(ui, &review));
    }
    if ports.len() > 1 {
        for port in &ports {
            let name = port.clone();
            button(
                format!("{label} · {port}"),
                true,
                idle && ready,
                move || {
                    #[cfg(feature = "loader-test")]
                    job::review(ui, name.clone(), false);
                    #[cfg(not(feature = "loader-test"))]
                    check(ui, name.clone());
                },
            );
        }
    }
    #[cfg(feature = "loader-test")]
    if advanced {
        weighted("Recovery", 18., INK, 500);
        let port = ports.first().cloned().unwrap_or_default();
        let enabled = single && idle;
        let hint = if !detected {
            "Enter update mode to save the installed .bin"
        } else if !single {
            "Connect only the keyboard you want to back up"
        } else {
            "Save the installed firmware as a .bin file"
        };
        column()
            .modifier(Modifier::new().fill_max_width())
            .item_spacing(ListItemDefaults::SEGMENTED_GAP)
            .children(move || {
                let name = port.clone();
                item(
                    ListItemPosition::First,
                    round::SAVE_SVG,
                    "Back up firmware",
                    hint.into(),
                    move || {
                        let name = name.clone();
                        action("Save backup", "Save backup", false, enabled, move || {
                            job::export(ui, name.clone())
                        });
                    },
                );
                let name = port.clone();
                let detail = ui
                    .with(|s| s.files.selected_name(Kind::Recovery))
                    .unwrap_or_else(|| "Choose a fallback file above".into());
                item(
                    ListItemPosition::Middle,
                    round::KEYBOARD_SVG,
                    "Install fallback",
                    detail,
                    move || {
                        let name = name.clone();
                        action(
                            "Review fallback",
                            "Review fallback",
                            false,
                            enabled && fallback,
                            move || job::fallback(ui, name.clone()),
                        );
                    },
                );
                let name = port.clone();
                item(
                    ListItemPosition::Last,
                    round::UNDO_SVG,
                    "Restore last backup",
                    "Use the copy saved automatically before flashing".into(),
                    move || {
                        let name = name.clone();
                        action(
                            "Review restore",
                            "Review restore",
                            false,
                            enabled,
                            move || job::review(ui, name.clone(), true),
                        );
                    },
                );
            });
    }
}
#[cfg(all(test, bundled, windows))]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    #[cfg(feature = "loader-test")]
    #[compost]
    fn detected_keyboard() {
        let ui = remember(|| {
            let mut editor = Editor::default();
            editor.navigate(Page::Update);
            editor.files.loader.ports.push("COM7".into());
            assert!(editor.files.simulation.backup.is_none());
            editor
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || crate::workspace(ui, 1120.));
    }

    #[cfg(feature = "loader-test")]
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn detected_port_enables_flash_with_automatic_backup() {
        use compost_ui::headless::{HeadlessConfig, write_png_file};
        // The watcher is disabled under cfg(test). Inspect the enabled
        // action without clicking it or attempting to open a port.
        let mut renderer = EntryPoint::new(detected_keyboard)
            .package(ComponentsPackage)
            .into_headless(HeadlessConfig {
                width: 1120,
                height: 540,
                scale_factor: 1.,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(6);
        let tree = renderer.inspect_components();
        assert!(tree.matching_label("Update mode detected").next().is_some());
        assert!(tree.matching_label("Choose fallback .bin").next().is_some());
        let flash = tree
            .matching_label("Flash firmware")
            .filter_map(|n| n.semantics())
            .find(|s| !s.actions.is_empty())
            .expect("Flash firmware must be actionable");
        assert!(!flash.disabled);
        write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/firmware-screen-detected.png"),
            1120,
            540,
            &renderer.read_pixels().unwrap(),
        )
        .unwrap();
    }

    #[cfg(feature = "loader-test")]
    #[test]
    fn reconnect_clears_verified_result_only_after_keyboard_read() {
        let mut editor = Editor::default();
        editor.navigate(Page::Update);
        editor.files.loader.verified = Some(job::Verified::Installed(Some(Protocol::Native)));
        editor.files.loader.status = Some(Ok("Firmware verified. Restart requested.".into()));
        crate::finish_transfer(&mut editor, Err("Disconnected".into()), false, false);
        assert!(editor.files.loader.verified.is_some());
        assert!(editor.files.loader.status.is_some());
        let device = Device::parse(&std::array::from_fn(|i| {
            isycat::descriptor(i as u8).unwrap().to_string()
        }))
        .unwrap();
        let read = crate::connection::Read {
            snapshot: (Config::default(), 0, 0),
            device: Arc::new(device),
            link: None,
        };
        crate::finish_transfer(&mut editor, Ok(read), false, false);
        assert!(editor.page == Page::Update);
        assert!(editor.connected && editor.status.is_empty());
        assert!(editor.files.loader.verified.is_none());
        assert!(editor.files.loader.status.is_none());
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn active_update() {
        update_fixture("progress")
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn pending_review() {
        update_fixture("review")
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn completed_update() {
        update_fixture("success")
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn failed_update() {
        update_fixture("error")
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn failed_discovery() {
        update_fixture("discovery")
    }

    #[cfg(feature = "loader-test")]
    #[compost]
    fn connected_keyboard() {
        update_fixture("connected")
    }

    #[cfg(feature = "loader-test")]
    fn update_fixture(stage: &'static str) {
        let ui = remember(move || {
            let mut editor = Editor::default();
            editor.navigate(Page::Update);
            match stage {
                "error" => {
                    editor.files.loader.status =
                        Some(Err("Keyboard disconnected during verification.".into()));
                    return editor;
                }
                "discovery" => {
                    editor.files.loader.port_error =
                        Some("The USB device list is unavailable.".into());
                    return editor;
                }
                "connected" => {
                    editor.connected = true;
                    return editor;
                }
                _ => {}
            }
            if stage == "success" {
                editor.files.loader.verified =
                    Some(job::Verified::Installed(Some(Protocol::Native)));
                editor.files.loader.status = Some(Ok(job::verified_message(
                    3260,
                    "Connect above to read settings.",
                )));
                return editor;
            }
            editor.files.loader.ports.push("COM7".into());
            if stage == "review" {
                editor.files.loader.review_example = true;
                return editor;
            }
            editor.files.loader.running = true;
            editor.files.loader.activity = "Verifying firmware";
            editor.files.loader.percent = Some(74);
            editor.busy = true;
            editor.navigate(Page::Keymap);
            assert!(editor.page == Page::Update);
            editor
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || {
                surface()
                    .style(fill(BG))
                    .modifier(Modifier::new().fill_max_size())
                    .child(move || {
                        column().children(move || {
                            crate::host::bar(ui);
                            crate::workspace(ui, 1120.);
                        });
                    });
            });
    }

    #[cfg(feature = "loader-test")]
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn inline_messages_can_be_dismissed_without_moving_file_rows() {
        use compost_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition,
            headless::{HeadlessConfig, write_png_file},
        };
        for (entry, stage, marker) in [
            (
                EntryPoint::new(failed_update),
                "error",
                "Keyboard disconnected during verification.",
            ),
            (
                EntryPoint::new(failed_discovery),
                "discovery",
                "The USB device list is unavailable.",
            ),
            (
                EntryPoint::new(connected_keyboard),
                "connected",
                "Keyboard connected",
            ),
        ] {
            let mut r = entry
                .package(ComponentsPackage)
                .into_headless(HeadlessConfig {
                    width: 1120,
                    height: 720,
                    scale_factor: 1.,
                    ..Default::default()
                })
                .unwrap();
            r.render_frames(6);
            write_png_file(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../target/firmware-screen-{stage}.png")),
                1120,
                720,
                &r.read_pixels().unwrap(),
            )
            .unwrap();
            let tree = r.inspect_components();
            assert!(
                tree.matching_label("Waiting for update mode")
                    .next()
                    .is_none()
            );
            let text = tree
                .matching_label(marker)
                .find_map(|n| n.bounds())
                .unwrap();
            let row = tree
                .matching_label("Fallback")
                .find_map(|n| n.bounds())
                .unwrap();
            assert!(text.y > row.y && text.y + text.height <= 435.);
            if stage == "connected" {
                continue;
            }
            let b = tree
                .matching_label("Dismiss firmware message")
                .find_map(|n| n.bounds())
                .unwrap();
            let point = PxPosition::from_f32_xy(b.x + b.width / 2., b.y + b.height / 2.);
            r.pointer_move(MOUSE_POINTER_ID, point);
            r.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            r.step_frame();
            r.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
            r.render_frames(4);
            let after = r.inspect_components();
            assert!(after.matching_label(marker).next().is_none());
            assert!(
                after
                    .matching_label("Waiting for update mode")
                    .next()
                    .is_some()
            );
            assert_eq!(
                after
                    .matching_label("Fallback")
                    .find_map(|n| n.bounds())
                    .unwrap()
                    .y,
                row.y
            );
        }
    }

    #[cfg(feature = "loader-test")]
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn update_review_and_result_keep_files_visible() {
        use compost_ui::headless::{HeadlessConfig, write_png_file};
        for (entry, stage, marker) in [
            (
                EntryPoint::new(pending_review),
                "review",
                "Flash and restart",
            ),
            (
                EntryPoint::new(completed_update),
                "success",
                "Firmware verified",
            ),
        ] {
            let mut r = entry
                .package(ComponentsPackage)
                .into_headless(HeadlessConfig {
                    width: 1120,
                    height: 720,
                    scale_factor: 1.,
                    ..Default::default()
                })
                .unwrap();
            r.render_frames(6);
            write_png_file(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("../target/firmware-screen-{stage}.png")),
                1120,
                720,
                &r.read_pixels().unwrap(),
            )
            .unwrap();
            let tree = r.inspect_components();
            if stage == "success" {
                assert!(
                    tree.matching_label(
                        "3.3 s · Restart requested. Connect above to read settings."
                    )
                    .next()
                    .is_some()
                );
            }
            for label in [
                "New firmware",
                "Fallback",
                "Device settings",
                "Connect keyboard",
                marker,
            ] {
                let b = tree
                    .matching_label(label)
                    .find_map(|n| n.bounds())
                    .unwrap_or_else(|| panic!("Missing {label}"));
                assert!(b.y >= 0. && b.y + b.height <= 720., "{label} offscreen");
            }
            for label in ["Waiting for update mode", "Reconnect keyboard"] {
                assert!(tree.matching_label(label).next().is_none(), "{label}");
            }
        }
    }

    #[cfg(feature = "loader-test")]
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn update_keeps_progress_visible_without_edit_controls() {
        let mut renderer = EntryPoint::new(active_update)
            .package(ComponentsPackage)
            .into_headless(compost_ui::headless::HeadlessConfig {
                width: 1680,
                height: 900,
                scale_factor: 1.5,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(6);
        compost_ui::headless::write_png_file(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/firmware-screen-progress.png"),
            1680,
            900,
            &renderer.read_pixels().unwrap(),
        )
        .unwrap();
        let tree = renderer.inspect_components();
        let progress = tree
            .matching_label("Verifying firmware")
            .find_map(|n| n.bounds())
            .unwrap();
        assert!(progress.y >= 0. && progress.y + progress.height <= 900.);
        for label in ["New firmware", "Fallback", "Update firmware", "74%"] {
            assert!(tree.matching_label(label).next().is_some(), "{label}");
        }
        for label in [
            "Device settings",
            "Firmware tools",
            "Keymap",
            "Lighting",
            "Advanced options",
            "Choose new firmware .bin",
            "Choose fallback .bin",
            "Connect keyboard",
            "Main menu",
            "Undo",
            "Redo",
            "Close",
        ] {
            assert!(
                tree.matching_label(label)
                    .filter_map(|n| n.semantics())
                    .any(|s| s.disabled),
                "{label} must remain visible and disabled"
            );
        }
        for label in [
            "Flash firmware",
            "Save firmware .bin",
            "Offline update simulation",
        ] {
            assert!(tree.matching_label(label).next().is_none(), "{label}");
        }
    }
    // An independent, fragmented serial peer. Fail on any command other
    // than mode negotiation and the exact expected register/application reads.
    struct Link {
        flash: Vec<u8>,
        step: usize,
        offset: usize,
        reply: Cursor<Vec<u8>>,
        truncate: Option<usize>,
    }
    impl Link {
        fn new(app: &[u8], len: usize) -> Self {
            let mut flash = app.to_vec();
            flash.resize(len.max(app.len()), 0xff);
            Self {
                flash,
                step: 0,
                offset: 0,
                reply: Cursor::default(),
                truncate: None,
            }
        }
    }
    impl Write for Link {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            assert_eq!(self.reply.position() as usize, self.reply.get_ref().len());
            let commands: [(&str, &[u8]); 7] = [
                ("N#", b"\n\r"),
                ("w41002018,#", &0x6006_0306u32.to_le_bytes()),
                ("V#", b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n\r"),
                ("w41004008,#", &0x8006_0200u32.to_le_bytes()),
                ("h41004012,#", &0x0d11u16.to_le_bytes()),
                ("w4100402c,#", &0x0003_0100u32.to_le_bytes()),
                ("w41004018,#", &0xffff_fffcu32.to_le_bytes()),
            ];
            let mut reply = if let Some((cmd, response)) = commands.get(self.step) {
                assert_eq!(data, cmd.as_bytes());
                response.to_vec()
            } else {
                let n = 500.min(self.flash.len() - self.offset);
                assert!(n > 0);
                assert_eq!(
                    data,
                    format!("R{:08x},{n:08x}#", 0x4000 + self.offset).as_bytes()
                );
                self.offset += n;
                self.flash[self.offset - n..self.offset].to_vec()
            };
            if self.truncate == Some(self.step) {
                reply.pop();
            }
            self.step += 1;
            self.reply = Cursor::new(reply);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Read for Link {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(7);
            self.reply.read(&mut buf[..n])
        }
    }
    fn candidate(protocol: Protocol) -> Image {
        let bytes = protocol.image().unwrap().0.to_vec();
        Image {
            address: 0x4000,
            vectors: board::check_binary(&bytes).unwrap(),
            bytes,
        }
    }
    #[test]
    fn short_response_and_dirty_padding_stop_comparison() {
        let image = candidate(Protocol::Both);
        let backup = candidate(Protocol::Via).bytes;
        let len = image.bytes.len().next_multiple_of(8192);
        for i in [0, 1, 3, 4, 5, 6, 7, 9] {
            let mut link = Link::new(&backup, len);
            link.truncate = Some(i);
            assert!(compare(&mut link, &image, &backup).is_err());
            assert_eq!(link.step, i + 1);
        }
        let mut link = Link::new(&backup, len);
        *link.flash.last_mut().unwrap() = 0;
        assert!(
            compare(&mut link, &image, &backup)
                .unwrap_err()
                .contains(&format!("0x{:08X}", 0x4000 + len - 1))
        );
    }
    #[test]
    #[ignore = "requires DITTOKEYS_V12 pointing to owner's application"]
    fn v12_serial_comparison_all_protocols() {
        let backup = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
        for protocol in [Protocol::Native, Protocol::Both, Protocol::Via] {
            let image = candidate(protocol);
            let mut link = Link::new(&backup, image.bytes.len().next_multiple_of(8192));
            assert_eq!(
                compare(&mut link, &image, &backup).unwrap().backup_bytes,
                backup.len()
            );
            assert_eq!(link.offset, link.flash.len());
        }
    }
}
