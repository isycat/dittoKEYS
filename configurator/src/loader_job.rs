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

#[derive(Clone)]
pub(super) struct Approval {
    id: Identity,
    mode: Mode,
    port: String,
    record: Arc<[u8]>,
}

pub(super) struct Job {
    ui: Ui,
    generation: u64,
    mode: Mode,
    port: String,
    approved: Option<Approval>,
    candidate: Vec<u8>,
    protocol: Protocol,
    image_protocol: Option<Protocol>,
}

use super::ram::{Ram, Wire};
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
#[cfg(target_family = "wasm")]
impl Wire for web::Port {
    async fn send(&mut self, data: &[u8]) -> std::result::Result<(), Error> {
        self.send_bytes(data).await.map_err(|_| Error::Transport)
    }
    async fn pause(&mut self, ms: u32) -> std::result::Result<(), Error> {
        self.pause_ms(ms).await.map_err(|_| Error::Transport)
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

fn status(ui: Ui, message: String) {
    ui.with_mut(|s| s.files.loader.status = Some(Ok(message)));
}

pub(super) async fn execute(wire: &mut impl Wire, job: Job) -> Result<String> {
    let mut ram = if job.approved.is_some() && job.mode != Mode::Backup {
        Ram::confirmed(wire)
    } else {
        Ram::new(wire)
    };
    let link = &mut ram;
    let id = device::identify(link).await.map_err(|e| e.to_string())?;
    if job
        .approved
        .as_ref()
        .is_some_and(|a| a.id != id || a.mode != job.mode || a.port != job.port)
    {
        return Err("Bootloader changed. Check the target again.".into());
    }
    let ui = job.ui;
    status(ui, "Checking application and protected flash…".into());
    let mut prepared = None;
    let record: Arc<[u8]> = match job.mode {
        Mode::Backup => {
            let bytes = device::backup(link, id).await.map_err(|e| e.to_string())?;
            ui.with_mut(|s| s.files.loader.export = Some(Arc::from(bytes)));
            return Ok("Firmware read and verified.".into());
        }
        Mode::Install | Mode::Fallback => {
            let plan = if job.mode == Mode::Fallback {
                device::prepare_fallback(link, id, &job.candidate).await
            } else {
                device::prepare_auto(link, id, &job.candidate).await
            }
            .map_err(|e| e.to_string())?;
            let record = Arc::from(plan.record());
            prepared = Some(plan);
            record
        }
        Mode::Restore => {
            let bytes = backup::load(id.uid).await?;
            device::check_recovery(link, id, &bytes)
                .await
                .map_err(|e| e.to_string())?;
            Arc::from(bytes)
        }
    };
    let Some(approval) = job.approved else {
        return ui.with_mut(|s| {
            if s.files.loader.generation != job.generation {
                return Err("Selection changed. Check again.".into());
            }
            s.files.loader.approval = Some(Approval {
                id,
                mode: job.mode,
                port: job.port,
                record,
            });
            Ok("Checked. No flash writes yet.".into())
        });
    };
    if approval.record != record {
        return Err("Flash or recovery data changed. Check again.".into());
    }
    let mut progress = |p: Progress| {
        let phase = match p.phase {
            Phase::Erase => "Erasing application",
            Phase::Program => "Programming application",
            Phase::Verify => "Verifying application",
            Phase::Activate => "Writing reset vectors",
            Phase::Complete => "Flash verified",
            _ => "Stopped",
        };
        status(ui, format!("{phase} · {}/{}", p.done, p.total));
    };
    let current = || {
        ui.with(|s| s.files.loader.generation == job.generation && s.files.protocol == job.protocol)
    };
    if !current() {
        return Err("Selection changed. Check again.".into());
    }
    let result = if let Some(plan) = prepared {
        status(
            ui,
            "Saving recovery data and checking the saved copy…".into(),
        );
        let persisted = backup::save_next(id.uid, &record).await?;
        if !current() {
            return Err("Selection changed. Check again.".into());
        }
        plan.install(link, &persisted, &mut progress).await
    } else {
        device::recover(link, id, &record, &mut progress).await
    };
    result.map_err(|e| {
        format!("{e}. Restart the bootloader before retrying. Keep the saved recovery data.")
    })?;
    ui.with_mut(|s| {
        s.files.loader.verified = Some(match job.mode {
            Mode::Install => Verified::Installed(job.image_protocol),
            Mode::Restore | Mode::Fallback => Verified::Restored,
            Mode::Backup => unreachable!(),
        })
    });
    // Massdrop mdloader CMD_LOAD_APP. A successful send only requests a
    // restart. Report a successful reconnect only after an actual handshake.
    if link.exchange("X#", &mut []).await.is_err() {
        return Ok("Flash verified. Restart could not be confirmed. Check USB enumeration.".into());
    }
    Ok(if matches!(job.mode, Mode::Restore | Mode::Fallback) {
        "Recovery verified. Restart requested. Check the restored keyboard."
    } else if job.image_protocol.is_none() {
        "Flash verified. Restart requested. Check the keyboard in its companion app."
    } else if job.image_protocol == Some(Protocol::Via) {
        "Flash verified. Restart requested. Check the keyboard in VIA."
    } else {
        "Flash verified. Restart requested. Select Connect keyboard to read back settings."
    }
    .into())
}

fn start(ui: Ui, mode: Mode, port_name: String, confirm: bool) {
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
        let approved = if confirm {
            Some(f.loader.approval.take()?)
        } else {
            None
        };
        let candidate = match mode {
            Mode::Install => f.flash_image().ok()?.to_vec(),
            Mode::Fallback => f.simulation.backup.as_deref()?.to_vec(),
            Mode::Restore | Mode::Backup => Vec::new(),
        };
        f.loader.invalidate();
        f.loader.running = true;
        s.busy = true;
        f.loader.status = Some(Ok("Connecting to the selected bootloader…".into()));
        Some(Job {
            ui,
            mode,
            port: port_name,
            approved,
            candidate,
            generation: f.loader.generation,
            protocol: f.protocol,
            image_protocol: f.flash_protocol(),
        })
    });
    let Some(job) = job else { return };
    let finish = move |result: Result<String>| {
        // The serial session is closed before showing a save dialog.
        let export = ui.with_mut(|s| s.files.loader.export.take());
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
                    format!(
                        "Flash verified. Check USB enumeration after the serial session ended. {e}"
                    )
                } else {
                    e
                }
            }));
            s.busy = false;
        })
    };
    #[cfg(windows)]
    run_file_action(move || {
        let result = port::open(&job.port)
            .and_then(|link| pollster::block_on(execute(&mut Serial(link, Instant::now()), job)));
        finish(result)
    });
    #[cfg(target_family = "wasm")]
    wasm_bindgen_futures::spawn_local(async move { finish(web::update(job).await) });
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
        false,
    )
}
pub(super) fn fallback(ui: Ui, port: String) {
    start(ui, Mode::Fallback, port, false)
}
pub(super) fn export(ui: Ui, port: String) {
    start(ui, Mode::Backup, port, false)
}

pub(super) fn controls(ui: Ui, state: &Check) {
    if ui.with(|s| s.connected || s.busy) {
        note("Waiting for the keyboard session to end.", MUTED);
        return;
    }
    if matches!(state.verified, Some(Verified::Installed(Some(p))) if p != Protocol::Via) {
        button("Reconnect keyboard", true, true, move || {
            crate::transfer(ui, false, false)
        });
    }
    if let Some(a) = &state.approval {
        let mode = a.mode;
        let name = a.port.clone();
        let label = if mode == Mode::Restore {
            "Restore saved application".into()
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
        weighted("Review update", 18., INK, 500);
        note(label, INK);
        note(
            format!(
                "Drop CTRL · device ending {:08X}",
                u32::from_be_bytes(a.id.uid[12..].try_into().unwrap())
            ),
            MUTED,
        );
        if mode != Mode::Restore {
            note(
                "The current firmware will be backed up before flashing.",
                MUTED,
            );
        }
        #[cfg(target_family = "wasm")]
        note(
            "Select the same keyboard again. Recovery needs this site and browser profile.",
            MUTED,
        );
        if !a.id.hardware_boot_protected() {
            note(
                "This keyboard has no hardware bootloader protection. dittoKEYS limits writes to the application area.",
                INK,
            );
        }
        note(
            "Experimental update. Keep the keyboard plugged in. An interruption can prevent startup.",
            INK,
        );
        wrap(move || {
            let name = name.clone();
            button("Cancel", false, true, move || {
                ui.with_mut(|s| s.files.loader.invalidate())
            });
            button("Flash and restart", true, true, move || {
                start(ui, mode, name.clone(), true)
            });
        });
    }
}
