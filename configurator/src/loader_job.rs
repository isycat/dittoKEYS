//! Every confirmation opens a fresh session
//! and checks the full UID and immutable recovery record again.
use super::*;
use firmware_image::update::{
    Phase, Progress,
    device::{self, Identity, Link},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
    Fallback,
    Backup,
    Restore,
}

#[derive(Clone, Copy)]
pub(super) enum Verified {
    Installed(Option<Protocol>),
    Restored,
}

#[derive(Clone, PartialEq, Eq)]
struct Target {
    mode: Mode,
    port: String,
    protocol: Protocol,
    candidate: Arc<[u8]>,
}

impl Target {
    fn selected(files: &Files, mode: Mode, port: String, reviewed: Option<&Self>) -> Result<Self> {
        let candidate = match mode {
            Mode::Install => Arc::from(files.flash_image()?),
            Mode::Fallback => files
                .simulation
                .backup
                .clone()
                .ok_or("Choose a fallback file.")?,
            Mode::Restore | Mode::Backup => Arc::default(),
        };
        let selected = Self {
            mode,
            port,
            protocol: files.protocol,
            candidate,
        };
        // The recovery record describes the installed firmware. A different
        // candidate can produce the same record, even at the same filename.
        if reviewed.is_some_and(|target| *target != selected) {
            return Err("Selection changed. Review the update again.".into());
        }
        Ok(selected)
    }
}

#[test]
fn review_binds_the_exact_file_mode_protocol_and_port() {
    let mut files = Files::default();
    files.result[Kind::Firmware as usize] = Some(Ok("my.bin".into()));
    let bytes: Arc<[u8]> = Arc::from([10, 20, 30]);
    files.simulation.imported = Some(bytes.clone());
    files.simulation.backup = Some(bytes);
    let reviewed = Target::selected(&files, Mode::Install, "COM7".into(), None).unwrap();
    let confirm = |f: &Files, mode, port: &str| {
        Target::selected(f, mode, port.into(), Some(&reviewed)).is_ok()
    };
    assert!(confirm(&files, Mode::Install, "COM7"));
    assert!(!confirm(&files, Mode::Fallback, "COM7"));
    assert!(!confirm(&files, Mode::Install, "COM8"));
    files.protocol = Protocol::Via;
    assert!(!confirm(&files, Mode::Install, "COM7"));
    files.protocol = reviewed.protocol;
    files.simulation.imported = Some(Arc::from([10, 20, 31]));
    assert!(!confirm(&files, Mode::Install, "COM7"));
    let fallback = Target::selected(&files, Mode::Fallback, "COM7".into(), None).unwrap();
    files.simulation.backup = files.simulation.imported.clone();
    assert!(Target::selected(&files, Mode::Fallback, "COM7".into(), Some(&fallback)).is_err());
}

#[derive(Clone)]
pub(super) struct Approval {
    id: Identity,
    target: Target,
    record: Arc<[u8]>,
    snapshot: [u32; 8],
    #[cfg(target_family = "wasm")]
    selection: web::Selection,
}

pub(super) struct Job {
    ui: Ui,
    generation: u64,
    target: Target,
    approved: Option<Approval>,
    image_protocol: Option<Protocol>,
}

use super::ram::{Ram, UPLOAD_MISMATCH, Wire};
use firmware_image::update::Error;
#[cfg(windows)]
impl Wire for Serial {
    async fn send(&mut self, data: &[u8]) -> std::result::Result<(), Error> {
        if self.0.write(data).map_err(|_| Error::Transport)? != data.len() {
            return Err(Error::Transport);
        }
        Ok(())
    }
    async fn pause(&mut self, ms: u32) -> std::result::Result<(), Error> {
        std::thread::sleep(Duration::from_millis(ms.into()));
        Ok(())
    }
}
#[cfg(windows)]
struct Serial(std::fs::File, Instant);
#[cfg(windows)]
impl Link for Serial {
    fn now_ms(&self) -> u64 {
        self.1.elapsed().as_millis() as u64
    }

    async fn exchange(
        &mut self,
        command: &str,
        reply: &mut [u8],
    ) -> std::result::Result<(), Error> {
        // A short command may leave the loader parser in an unknown state.
        if self
            .0
            .write(command.as_bytes())
            .map_err(|_| Error::Transport)?
            != command.len()
        {
            return Err(Error::Transport);
        }
        self.0.read_exact(reply).map_err(|_| Error::Transport)
    }
    async fn version(&mut self) -> std::result::Result<Vec<u8>, Error> {
        self.exchange("V#", &mut []).await?;
        let mut bytes = [0; 127];
        let mut n = 0;
        while n < bytes.len() {
            match self.0.read(&mut bytes[n..]) {
                Ok(0) => break,
                Ok(count) => n += count,
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => break,
                Err(_) => return Err(Error::Transport),
            }
            if bytes[..n].ends_with(b"\n\r") || bytes[..n].ends_with(b"\r\n") {
                break;
            }
        }
        Ok(bytes[..n].to_vec())
    }
}

fn activity(ui: Ui, label: &'static str, percent: Option<u8>) {
    // An update spans hundreds of pages. Recompose only on visible changes.
    if ui.try_with(|s| (s.files.loader.activity, s.files.loader.percent) != (label, percent))
        == Some(true)
    {
        ui.with_mut(|s| {
            s.files.loader.activity = label;
            s.files.loader.percent = percent;
        });
    }
}

fn preflight_error(error: Error) -> String {
    match error {
        UPLOAD_MISMATCH => {
            "USB transfer failed. Firmware unchanged. Reconnect and try again.".into()
        }
        _ => error.to_string(),
    }
}

pub(super) async fn execute(
    wire: &mut impl Wire,
    job: Job,
    #[cfg(target_family = "wasm")] selection: web::Selection,
) -> Result<String> {
    // Measure the confirmed serial session from identity check to readback.
    // Exclude the chooser, human review time and the later HID reconnect.
    let started = wire.now_ms();
    let mode = job.target.mode;
    let mut ram = if job.approved.is_some() && mode != Mode::Backup {
        Ram::confirmed(wire)
    } else {
        Ram::new(wire)
    };
    let link = &mut ram;
    let id = device::identify(link).await.map_err(|e| e.to_string())?;
    if job.approved.as_ref().is_some_and(|a| a.id != id) {
        return Err("Bootloader changed. Check the target again.".into());
    }
    let ui = job.ui;
    activity(ui, "Checking firmware", None);
    let plan = match mode {
        Mode::Backup => {
            let bundled = [Protocol::Native, Protocol::Via, Protocol::Both]
                .into_iter()
                .filter_map(|protocol| protocol.image().map(|(bytes, _)| bytes))
                .collect::<Vec<_>>();
            let bytes = device::backup_matching(link, id, &bundled)
                .await
                .map_err(preflight_error)?;
            ui.with_mut(|s| s.files.loader.export = Some(Arc::from(bytes)));
            return Ok("Firmware read and verified.".into());
        }
        Mode::Install | Mode::Fallback => if mode == Mode::Fallback {
            device::prepare_fallback(link, id, &job.target.candidate).await
        } else {
            device::prepare_auto(link, id, &job.target.candidate).await
        }
        .map_err(preflight_error)?,
        Mode::Restore => {
            let bytes = backup::load(id.uid).await?;
            device::prepare_recovery(link, id, &bytes)
                .await
                .map_err(preflight_error)?
        }
    };
    let Some(approval) = job.approved else {
        let snapshot = plan.snapshot_digest();
        return ui
            .try_with_mut(|s| {
                if s.files.loader.generation != job.generation {
                    return Err("Selection changed. Check again.".into());
                }
                s.files.loader.approval = Some(Approval {
                    id,
                    target: job.target,
                    record: Arc::from(plan.record()),
                    snapshot,
                    #[cfg(target_family = "wasm")]
                    selection,
                });
                Ok("Checked. No flash writes yet.".into())
            })
            .unwrap_or_else(closed);
    };
    if !plan.matches_review(approval.id, &approval.record, approval.snapshot) {
        return Err("Flash or recovery data changed. Check again.".into());
    }
    let mut progress = |p: Progress| {
        let phase = match p.phase {
            Phase::Erase => "Erasing old firmware",
            Phase::Program => "Writing firmware",
            Phase::Verify => "Verifying firmware",
            Phase::Activate => "Finishing update",
            Phase::Complete => "Firmware verified",
            _ => "Stopped",
        };
        let percent = (100 * p.done / p.total.max(1)).min(100) as u8;
        activity(ui, phase, Some(percent));
    };
    let current = || {
        ui.try_with(|s| {
            s.files.loader.generation == job.generation && s.files.protocol == job.target.protocol
        }) == Some(true)
    };
    if !current() {
        return Err("Selection changed. Check again.".into());
    }
    let result = if mode != Mode::Restore {
        activity(ui, "Saving and checking backup", None);
        let persisted = backup::save_next(id.uid, plan.record()).await?;
        if !current() {
            return Err("Selection changed. Check again.".into());
        }
        plan.install(link, &persisted, &mut progress).await
    } else {
        plan.install(link, &approval.record, &mut progress).await
    };
    result.map_err(|e| {
        format!("{e}. Restart the bootloader before retrying. Keep the saved recovery data.")
    })?;
    let elapsed = link.now_ms().saturating_sub(started);
    ui.with_mut(|s| {
        s.files.loader.verified = Some(match mode {
            Mode::Install => Verified::Installed(job.image_protocol),
            Mode::Restore | Mode::Fallback => Verified::Restored,
            Mode::Backup => unreachable!(),
        })
    });
    // Massdrop mdloader CMD_LOAD_APP. A successful send only requests a
    // restart. Report a successful reconnect only after an actual handshake.
    if link.exchange("X#", &mut []).await.is_err() {
        return Ok("Restart could not be confirmed. Check the USB connection.".into());
    }
    let next = if matches!(mode, Mode::Restore | Mode::Fallback) {
        "Check the restored keyboard."
    } else if job.image_protocol.is_none() {
        "Check the keyboard in its companion app."
    } else if job.image_protocol == Some(Protocol::Via) {
        "Check the keyboard in VIA."
    } else {
        "Connect above to read settings."
    };
    Ok(verified_message(elapsed, next))
}

pub(super) fn verified_message(elapsed_ms: u64, next: &str) -> String {
    format!(
        "{:.1} s · Restart requested. {next}",
        elapsed_ms as f64 / 1000.
    )
}

fn review_active(loader: &Check, generation: u64) -> bool {
    !loader.running && loader.generation == generation
}

#[test]
fn old_review_controls_expire_on_disconnect_or_new_job() {
    let mut loader = Check::default();
    let shown = loader.generation;
    assert!(review_active(&loader, shown));
    loader.keyboard_read();
    assert!(!review_active(&loader, shown));
    loader.running = true;
    assert!(!review_active(&loader, loader.generation));
}

fn start(ui: Ui, mode: Mode, port_name: String, confirm: Option<u64>) {
    let job = ui.with_mut(|s| {
        let f = &mut s.files;
        if s.busy || f.loader.running || s.connected {
            return None;
        }
        #[cfg(windows)]
        if !f.loader.ports.contains(&port_name) {
            return None;
        }
        f.sync(&s.config, s.device.as_deref());
        let approved = if let Some(shown) = confirm {
            // A delayed click must never consume a newer review on the same port.
            if !review_active(&f.loader, shown) {
                return None;
            }
            Some(f.loader.approval.take()?)
        } else {
            None
        };
        f.loader.invalidate();
        let target =
            match Target::selected(f, mode, port_name, approved.as_ref().map(|a| &a.target)) {
                Ok(target) => target,
                Err(error) => {
                    f.loader.status = Some(Err(error));
                    return None;
                }
            };
        f.loader.running = true;
        s.busy = true;
        f.loader.activity = "Connecting to keyboard";
        Some(Job {
            ui,
            target,
            approved,
            generation: f.loader.generation,
            image_protocol: f.flash_protocol(),
        })
    });
    let Some(job) = job else { return };
    let finish = move |result: Result<String>| {
        // The serial session is closed before showing a save dialog.
        let export = ui.try_with_mut(|s| s.files.loader.export.take()).flatten();
        let result = match (result, export) {
            (Ok(_), Some(bytes)) => platform::save(ui, "Drop-CTRL-v1-backup.bin", &bytes),
            (r, _) => r,
        };
        ui.with_mut(|s| {
            let loader = &mut s.files.loader;
            if result.is_err() {
                loader.approval = None;
            }
            loader.running = false;
            loader.status = Some(result.map_err(|e| {
                if loader.verified.is_some() {
                    format!("Check the USB connection after the serial session ended. {e}")
                } else {
                    e
                }
            }));
            s.busy = false;
        })
    };
    #[cfg(windows)]
    run_file_action(move || {
        let result = port::open(&job.target.port)
            .and_then(|link| pollster::block_on(execute(&mut Serial(link, Instant::now()), job)));
        finish(result)
    });
    #[cfg(target_family = "wasm")]
    wasm_bindgen_futures::spawn_local(async move {
        let reviewed = job.approved.as_ref().map(|a| a.selection.clone());
        finish(web::update(job, reviewed).await)
    });
}

pub(super) fn review(ui: Ui, port: String, restore: bool) {
    start(
        ui,
        if restore {
            Mode::Restore
        } else {
            Mode::Install
        },
        port,
        None,
    )
}
pub(super) fn fallback(ui: Ui, port: String) {
    start(ui, Mode::Fallback, port, None)
}
pub(super) fn export(ui: Ui, port: String) {
    start(ui, Mode::Backup, port, None)
}

pub(in super::super) fn controls(ui: Ui, state: &Check) {
    let shown = state.generation;
    if ui.with(|s| s.connected || s.busy) {
        dialog(
            "Review update",
            "Flash and restart",
            || {},
            move || cancel(ui, shown),
        )
        .about("Waiting for the keyboard session to end.")
        .enabled(false);
        return;
    }
    #[cfg(test)]
    if state.review_example {
        compost_ui::key(shown, || {
            review_details(
                ui,
                shown,
                "Install bundled Native HID + VIA with stock defaults".into(),
                0x12345678,
                false,
                false,
                || panic!("fixture only"),
            )
        });
        return;
    }
    if let Some(a) = &state.approval {
        let mode = a.target.mode;
        let name = a.target.port.clone();
        let label = if mode == Mode::Restore {
            "Restore the last backup for this keyboard".into()
        } else if mode == Mode::Fallback {
            format!(
                "Install fallback · {}",
                ui.with(|s| s.files.selected_name(Kind::Recovery))
                    .unwrap_or_default()
            )
        } else {
            ui.with(|s| {
                if let Some(name) = s.files.selected_name(Kind::Firmware) {
                    return format!("Install {name}");
                }
                let defaults = if s.files.defaults.is_some() {
                    "editor defaults"
                } else {
                    "stock defaults"
                };
                format!(
                    "Install bundled {} with {defaults}",
                    s.files.protocol.label()
                )
            })
        };
        compost_ui::key(shown, || {
            review_details(
                ui,
                shown,
                label,
                u32::from_be_bytes(a.id.uid[12..].try_into().unwrap()),
                a.id.hardware_boot_protected(),
                mode == Mode::Restore,
                move || start(ui, mode, name.clone(), Some(shown)),
            )
        });
    }
}

fn review_details(
    ui: Ui,
    shown: u64,
    label: String,
    suffix: u32,
    protected: bool,
    restoring: bool,
    confirm: impl Fn() + 'static,
) {
    // A key that is still held from the press before it must not answer it.
    let stands = remember(|| false);
    compost_ui::launch_once(async move {
        compost_ui::time::sleep_until(
            compost_ui::time::Instant::now() + std::time::Duration::from_millis(600),
        )
        .await;
        stands.set(true);
    });
    dialog(
        format!("Review update · Drop CTRL · {suffix:08X}"),
        "Flash and restart",
        confirm,
        move || cancel(ui, shown),
    )
    .enabled(stands.get())
    .content(move || {
        note(if restoring {
            label.clone()
        } else {
            format!("{label}. The current firmware will be backed up first.")
        });
        #[cfg(target_family = "wasm")]
        note("Recovery needs this site and browser profile.");
        if !protected {
            note(
                "The bootloader has no hardware write protection. dittoKEYS writes only to the firmware area.",
            );
        }
        note(
            "Experimental update. Keep the keyboard plugged in. An interruption can prevent startup.",
        );
    });
}
fn cancel(ui: Ui, shown: u64) {
    ui.with_mut(|s| {
        if review_active(&s.files.loader, shown) {
            s.files.loader.invalidate()
        }
    })
}
