//! Drop CTRL updater. Detection never opens a serial port.
use super::*;
use firmware_image::{Image, samba::Error as ProbeError};
#[cfg(target_family = "wasm")]
#[path = "loader_web.rs"]
mod web;
#[cfg(windows)]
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
    generation: u64,
    status: Option<Result<String>>,
    #[cfg(feature = "loader-test")]
    approval: Option<job::Approval>,
    #[cfg(feature = "loader-test")]
    verified: Option<job::Verified>,
    #[cfg(feature = "loader-test")]
    export: Option<Arc<[u8]>>,
}

impl Check {
    pub(super) fn running(&self) -> bool {
        self.running
    }

    pub(super) fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.status = None;
        #[cfg(feature = "loader-test")]
        {
            self.approval = None;
            self.verified = None;
            self.export = None;
        }
    }
}

fn reason(e: ProbeError) -> String {
    match e {
        ProbeError::Mismatch(address) => {
            format!("Recovery file or erased padding differs at 0x{address:08X}.")
        }
        ProbeError::Chip => "Unexpected chip. Expected a SAMD51J18A.".into(),
        ProbeError::Version(reply) => format!("Unknown bootloader version {reply}"),
        ProbeError::Register(issue) => issue.to_string(),
        ProbeError::Image | ProbeError::Recovery => "Invalid application or recovery file.".into(),
        _ => "Invalid or incomplete bootloader reply.".into(),
    }
}

#[cfg(windows)]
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
        (description, f.result[kind as usize].is_some(), !s.busy)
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
                    run_file_action(move || platform::open(ui, kind))
                });
            });
    });
}

fn reset_file(ui: Ui, kind: Kind) {
    ui.with_mut(|s| {
        if s.busy || s.files.loader.running {
            return;
        }
        s.files.result[kind as usize] = None;
        s.files.simulation.clear(kind);
        s.files.loader.invalidate();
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
            recovery_ok && f.flash_image().is_ok(),
            !s.busy && !s.connected,
            backup,
        )
    });
    if state.running {
        let progress = state
            .status
            .and_then(|s| s.ok())
            .unwrap_or_else(|| "Checking keyboard…".into());
        card(width, PANEL, move || note(progress.clone(), INK));
        return;
    }
    #[cfg(feature = "loader-test")]
    if state.reviewing() {
        card(width, PANEL, move || job::controls(ui, &state));
        return;
    }
    #[cfg(windows)]
    let ports = state.ports.clone();
    #[cfg(target_family = "wasm")]
    let ports = vec![String::new()];
    let detected = !ports.is_empty();
    let single = ports.len() == 1;
    let port = ports.first().cloned().unwrap_or_default();
    let (status, hint) = if !detected {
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
    column()
        .modifier(Modifier::new().fill_max_width())
        .item_spacing(ListItemDefaults::SEGMENTED_GAP)
        .children(move || {
            file(ui, Kind::Firmware);
            file(ui, Kind::Recovery);
            let port = port.clone();
            item(
                ListItemPosition::Last,
                round::USB_SVG,
                status,
                hint.into(),
                move || {
                    let name = port.clone();
                    action(label, label, true, single && idle && ready, move || {
                        #[cfg(feature = "loader-test")]
                        job::review(ui, name.clone(), false);
                        #[cfg(not(feature = "loader-test"))]
                        check(ui, name.clone());
                    });
                },
            );
        });
    #[cfg(windows)]
    if let Some(error) = state.port_error.as_ref() {
        note(error, INK);
    }
    match state.status.as_ref() {
        Some(Ok(s)) => note(s, INK),
        Some(Err(e)) => note(e, INK),
        None => {}
    }
    #[cfg(feature = "loader-test")]
    if state.verified.is_some() && idle {
        job::controls(ui, &state);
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
    #[compost]
    fn active_update() {
        let ui = remember(|| {
            let mut editor = Editor::default();
            editor.files.loader.running = true;
            editor.files.loader.status = Some(Ok("Verifying application".into()));
            editor.busy = true;
            editor
        });
        material_theme()
            .theme(|| MaterialTheme::from_color_scheme(MaterialColorScheme::dark()))
            .child(move || crate::workspace(ui, 720.));
    }

    #[cfg(feature = "loader-test")]
    #[test]
    #[ignore = "Requires a graphics adapter"]
    fn update_keeps_progress_visible_without_edit_controls() {
        let mut renderer = EntryPoint::new(active_update)
            .package(ComponentsPackage)
            .into_headless(compost_ui::headless::HeadlessConfig {
                width: 1080,
                height: 600,
                scale_factor: 1.5,
                ..Default::default()
            })
            .unwrap();
        renderer.render_frames(3);
        let tree = renderer.inspect_components();
        let progress = tree
            .matching_label("Verifying application")
            .find_map(|n| n.bounds())
            .unwrap();
        assert!(progress.y >= 0. && progress.y + progress.height <= 600.);
        for label in [
            "Find bootloader",
            "Save firmware .bin",
            "Offline update simulation",
            "Keymap",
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
