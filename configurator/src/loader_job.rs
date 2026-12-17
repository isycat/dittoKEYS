//! Dedicated test-build controls. Every confirmation opens a fresh session
//! and checks the full UID and immutable recovery record again.
use super::*;
use firmware_image::update::{
    Phase, Progress,
    device::{self, Identity, Link},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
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
    recovery: Option<Arc<[u8]>>,
    protocol: Protocol,
    image_protocol: Option<Protocol>,
}

#[cfg(windows)]
use firmware_image::update::Error;
#[cfg(windows)]
struct Serial(std::fs::File);
#[cfg(windows)]
impl Link for Serial {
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

pub(super) async fn execute(link: &mut impl Link, job: Job) -> Result<String> {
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
        Mode::Install => {
            let backup = job
                .recovery
                .as_deref()
                .ok_or("Choose the installed application first.")?;
            let plan = device::prepare(link, id, &job.candidate, backup)
                .await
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
            Mode::Restore => Verified::Restored,
        })
    });
    // Massdrop mdloader CMD_LOAD_APP. A successful send only requests a
    // restart. Report a successful reconnect only after an actual handshake.
    if link.exchange("X#", &mut []).await.is_err() {
        return Ok("Flash verified. Restart could not be confirmed. Check USB enumeration.".into());
    }
    Ok(if job.mode == Mode::Restore {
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
        let candidate = if mode == Mode::Install {
            f.flash_image().ok()?.to_vec()
        } else {
            Vec::new()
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
            recovery: f.simulation.backup.clone(),
            protocol: f.protocol,
            image_protocol: f.flash_protocol(),
        })
    });
    let Some(job) = job else { return };
    let finish = move |result: Result<String>| {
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
            .and_then(|link| pollster::block_on(execute(&mut Serial(link), job)));
        finish(result)
    });
    #[cfg(target_family = "wasm")]
    wasm_bindgen_futures::spawn_local(async move { finish(web::update(job).await) });
}

pub(super) fn controls(ui: Ui, state: &Check, ready: bool) {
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
        note(
            "Experimental update. Keep the keyboard plugged in. An interruption can prevent startup.",
            WARN,
        );
        #[cfg(target_family = "wasm")]
        note("Select the same bootloader again when confirming.", MUTED);
        let mode = a.mode;
        let name = a.port.clone();
        let label = if mode == Mode::Restore {
            "Restore saved application".into()
        } else {
            note(
                "Only the matching v12 or dittoKEYS backup can be restored. Keep the original .bin separately.",
                MUTED,
            );
            #[cfg(target_family = "wasm")]
            note(
                "Browser recovery needs this site and browser profile.",
                MUTED,
            );
            note(
                format!(
                    "Backup · {}",
                    ui.with(|s| s.files.selected_name(Kind::Recovery))
                        .unwrap_or_default()
                ),
                MUTED,
            );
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
        note(label, INK);
        note(
            format!(
                "Drop CTRL · device ending {:08X}",
                u32::from_be_bytes(a.id.uid[12..].try_into().unwrap())
            ),
            MUTED,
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
        return;
    }
    #[cfg(windows)]
    let ports = state.ports.clone();
    #[cfg(target_family = "wasm")]
    let ports = [String::new()];
    for port in ports {
        wrap(move || {
            let name = port.clone();
            button(
                format!("Review flash {port}").trim(),
                true,
                ready,
                move || start(ui, Mode::Install, name.clone(), false),
            );
            let name = port.clone();
            button(
                format!("Restore backup {port}").trim(),
                false,
                true,
                move || start(ui, Mode::Restore, name.clone(), false),
            );
        })
    }
}
