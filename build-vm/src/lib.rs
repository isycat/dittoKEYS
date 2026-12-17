//! Transport for the isolated desktop build guest.
#![forbid(unsafe_code)]

pub mod guest;
mod runtime;

use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::Child,
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub const READY: &[u8] = b"DKVM1\n";
pub const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum Backend {
    Whpx,
    Kvm,
    Hvf,
    Tcg,
}
impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Self::Whpx => "whpx",
            Self::Kvm => "kvm",
            Self::Hvf => "hvf",
            Self::Tcg => "tcg",
        }
    }
    fn preferred() -> Result<Self, Error> {
        match std::env::consts::OS {
            "windows" => Ok(Self::Whpx),
            "linux" => Ok(Self::Kvm),
            "macos" => Ok(Self::Hvf),
            _ => Err(Error::Unsupported),
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Unsupported,
    Missing(PathBuf),
    InvalidAsset(PathBuf),
    Timeout,
    Stopped,
    Protocol,
    TooLarge,
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported => f.write_str("unsupported desktop VM platform"),
            Self::Missing(p) => write!(f, "missing build VM file {}", p.display()),
            Self::InvalidAsset(p) => write!(f, "invalid build VM file {}", p.display()),
            Self::Timeout => f.write_str("build VM timed out"),
            Self::Stopped => f.write_str("build VM stopped"),
            Self::Protocol => f.write_str("invalid build VM response"),
            Self::TooLarge => f.write_str("build request exceeds serial frame limit"),
            Self::Io(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for Error {}

/// One isolated system emulator with one outstanding request at a time.
/// Keep it alive for repeated incremental builds in the same trusted project.
/// On a project change discard the entire guest, including its RAM and cache.
pub struct Vm {
    child: Child,
    worker: Option<JoinHandle<()>>,
    requests: Option<SyncSender<Vec<u8>>>,
    replies: Receiver<Result<Vec<u8>, Error>>,
    backend: Backend,
    resumed: bool,
}

impl Vm {
    /// Exercise the software path on a host where acceleration works.
    /// Use the same trusted installation directory as for `launch`.
    pub fn launch_software(
        bundle_dir: impl AsRef<Path>,
        startup_timeout: Duration,
    ) -> Result<Self, Error> {
        Backend::preferred()?;
        if startup_timeout.is_zero() {
            return Err(Error::Timeout);
        }
        let runtime = runtime::Runtime::open(bundle_dir.as_ref())?;
        Self::start(&runtime, Backend::Tcg, startup_timeout)
    }

    /// The bundle directory must be supplied by the trusted installation,
    /// never a project, third-party crate or downloaded workspace.
    pub fn launch(bundle_dir: impl AsRef<Path>, startup_timeout: Duration) -> Result<Self, Error> {
        let preferred = Backend::preferred()?;
        let runtime = runtime::Runtime::open(bundle_dir.as_ref())?;
        if startup_timeout.is_zero() {
            return Err(Error::Timeout);
        }
        let start = Instant::now();
        // Each attempt uses exactly one accelerator. Never infer the active
        // backend from host capabilities or replay work on an alternate VM.
        let first = Self::start(&runtime, preferred, startup_timeout / 2);
        match first {
            Ok(vm) => Ok(vm),
            Err(Error::Protocol | Error::Stopped | Error::Timeout | Error::Io(_)) => {
                let remaining = startup_timeout.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    return Err(Error::Timeout);
                }
                Self::start(&runtime, Backend::Tcg, remaining)
            }
            Err(e) => Err(e),
        }
    }

    fn start(
        runtime: &runtime::Runtime,
        backend: Backend,
        timeout: Duration,
    ) -> Result<Self, Error> {
        let started = Instant::now();
        let (mut command, resumed) = runtime.command(backend)?;
        let child = command.spawn()?;
        let (requests, input) = mpsc::sync_channel::<Vec<u8>>(1);
        let (output, replies) = mpsc::sync_channel(1);
        // Establish ownership before any subsequent fallible operation.
        let mut vm = Self {
            child,
            worker: None,
            requests: Some(requests),
            replies,
            backend,
            resumed,
        };
        let mut writer = vm.child.stdin.take().ok_or(Error::Stopped)?;
        let mut reader = vm.child.stdout.take().ok_or(Error::Stopped)?;
        vm.worker = Some(
            thread::Builder::new()
                .name("build-vm-serial".into())
                .spawn(move || {
                    let mut ready = [0; READY.len()];
                    if reader.read_exact(&mut ready).is_err() {
                        return;
                    }
                    if ready != READY {
                        let _ = output.send(Err(Error::Protocol));
                        return;
                    }
                    if output.send(Ok(Vec::new())).is_err() {
                        return;
                    }
                    for request in input {
                        let response = guest::write_frame(&mut writer, &request)
                            .and_then(|_| guest::read_frame(&mut reader))
                            .map_err(Error::from)
                            .and_then(|bytes| bytes.ok_or(Error::Stopped));
                        let failed = response.is_err();
                        if output.send(response).is_err() || failed {
                            break;
                        }
                    }
                })?,
        );
        vm.receive(timeout.saturating_sub(started.elapsed()))?;
        Ok(vm)
    }

    fn receive(&self, timeout: Duration) -> Result<Vec<u8>, Error> {
        self.replies.recv_timeout(timeout).map_err(|e| match e {
            RecvTimeoutError::Timeout => Error::Timeout,
            RecvTimeoutError::Disconnected => Error::Stopped,
        })?
    }
    pub fn backend(&self) -> Backend {
        self.backend
    }
    pub fn resumed(&self) -> bool {
        self.resumed
    }

    /// Opaque binary request and response. Interpret replies as untrusted
    /// data only. Transport failures discard the VM and never retry a build.
    pub fn exchange(&mut self, request: &[u8], timeout: Duration) -> Result<Vec<u8>, Error> {
        if request.len() > MAX_FRAME {
            return Err(Error::TooLarge);
        }
        if timeout.is_zero() {
            return Err(Error::Timeout);
        }
        let sender = self.requests.as_ref().ok_or(Error::Stopped)?;
        if sender.try_send(request.to_vec()).is_err() {
            self.shutdown();
            return Err(Error::Stopped);
        }
        let result = self.receive(timeout);
        if result.is_err() {
            self.shutdown()
        }
        result
    }

    /// Drop both directions and reap the process even if the guest stopped
    /// reading in the middle of a large request.
    pub fn shutdown(&mut self) {
        if self.requests.take().is_none() {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl Drop for Vm {
    fn drop(&mut self) {
        self.shutdown()
    }
}
