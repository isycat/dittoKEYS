//! Read-only Drop loader connection. Hardware updates require the
//! explicit loader-test build and a separate confirmation.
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
#[cfg(all(feature = "loader-test", target_family = "wasm"))]
use job::{Job, execute};

#[derive(Clone, Default)]
pub(super) struct Check {
    #[cfg(windows)]
    ports: Vec<String>,
    running: bool,
    generation: u64,
    status: Option<Result<String>>,
    #[cfg(feature = "loader-test")]
    approval: Option<job::Approval>,
    #[cfg(feature = "loader-test")]
    verified: Option<job::Verified>,
}

impl Check {
    #[cfg(feature = "loader-test")]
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
        ProbeError::Geometry | ProbeError::Protection | ProbeError::Locked => {
            "Flash layout or protection is incompatible.".into()
        }
        ProbeError::Busy => "Flash controller is busy.".into(),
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
            #[cfg(windows)]
            state.ports.clear();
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

pub(super) fn panel(ui: Ui, width: f64) {
    card(width, PANEL, move || {
        weighted("Update firmware", 23., INK, 600);
        #[cfg(not(feature = "loader-test"))]
        note(
            "Read-only build · You can check the keyboard but cannot flash it here.",
            MUTED,
        );
        let (state, ready) = ui.with(|s| {
            (
                s.files.loader.clone(),
                !s.busy && s.files.simulation.backup.is_some() && s.files.flash_image().is_ok(),
            )
        });
        if state.running {
            #[cfg(feature = "loader-test")]
            if let Some(Ok(s)) = &state.status {
                note(s, INK);
                return;
            }
            note("Checking bootloader…", ACCENT);
            return;
        }
        #[cfg(feature = "loader-test")]
        if state.approval.is_some() {
            job::controls(ui, &state, ready);
            return;
        }
        firmware_file(ui, Kind::Firmware, width);
        firmware_divider();
        firmware_file(ui, Kind::Recovery, width);
        firmware_divider();
        #[cfg(windows)]
        let search = state.ports.is_empty();
        row()
            .modifier(
                Modifier::new()
                    .fill_max_width()
                    .padding_symmetric(Dp(0.), Dp(6.)),
            )
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .item_spacing(Dp(16.))
            .children(move || {
                if width > 520. {
                    symbol(round::USB_SVG, MUTED, 22.);
                }
                column()
                    .modifier(Modifier::new().weight(1.))
                    .item_spacing(Dp(4.))
                    .children(|| {
                        weighted("Bootloader", 16., INK, 600);
                        note(
                            "Hold Fn+B for half a second and release, or use Fn+Esc.",
                            MUTED,
                        );
                    });
                #[cfg(target_family = "wasm")]
                button("Check device", false, ready, move || {
                    check(ui, String::new())
                });
                #[cfg(windows)]
                button(
                    if search {
                        "Find bootloader"
                    } else {
                        "Search again"
                    },
                    search,
                    true,
                    move || {
                        ui.with_mut(|s| {
                            s.files.loader.running = true;
                            s.files.loader.invalidate();
                        });
                        run_file_action(move || {
                            let result = port::discover();
                            ui.with_mut(|s| {
                                let state = &mut s.files.loader;
                                state.running = false;
                                state.ports.clear();
                                match result {
                                    Ok(ports) if ports.is_empty() => {
                                        state.status =
                                            Some(Err("No SAM-BA bootloader found.".into()))
                                    }
                                    Ok(ports) => state.ports = ports,
                                    Err(e) => state.status = Some(Err(e)),
                                }
                            });
                        });
                    },
                );
            });
        #[cfg(feature = "loader-test")]
        job::controls(ui, &state, ready);
        #[cfg(windows)]
        for port in &state.ports {
            #[cfg(feature = "loader-test")]
            if !ui.with(|s| s.connected || s.busy) {
                continue;
            }
            let name = port.clone();
            button(format!("Check {name}"), false, ready, move || {
                check(ui, name.clone())
            });
        }
        match state.status.as_ref() {
            Some(Ok(s)) => note(s, INK),
            Some(Err(e)) => note(e, WARN),
            None => {}
        }
    });
}

#[cfg(all(test, bundled, windows))]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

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
