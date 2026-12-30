//! The program's own file, and what lies beside it while a new version comes in.
use crate::{Problem, Version, manifest::ReleaseFile, updater::Failure};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Tells a run that it is only a look at whether this version starts, and
/// names the file it answers in.
pub(crate) const TRIAL: &str = "DITTO_UPDATE_TRIAL";
const TRIAL_TAKES: Duration = Duration::from_secs(120);

/// The one file a program is, under the name it has.
#[derive(Clone, Debug)]
pub struct Place {
    pub(crate) file: PathBuf,
}

impl Place {
    /// The file this run was started from.
    pub fn of_this_run() -> Option<Self> {
        // Linux names the file the run came from, wherever that is now.
        Some(Self::at(std::env::current_exe().ok()?))
    }
    pub fn at(file: PathBuf) -> Self {
        Self { file }
    }

    /// This system as a release's manifest names it.
    pub(crate) fn system() -> Option<&'static str> {
        if cfg!(all(windows, target_arch = "x86_64")) {
            Some("windows-x64")
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some("linux-x64")
        } else {
            None
        }
    }

    fn base(&self) -> String {
        let name = self.file.file_name().unwrap_or_default().to_string_lossy();
        name.strip_suffix(ending()).unwrap_or(&name).to_owned()
    }
    /// A name of this run's own, as several copies can run at once.
    pub(crate) fn beside(&self, what: &str) -> PathBuf {
        let name = format!("{}.{}.{what}{}", self.base(), std::process::id(), ending());
        self.file.with_file_name(name)
    }

    fn notes(&self) -> PathBuf {
        self.file.with_file_name(format!(".{}.update", self.base()))
    }
    /// What one run tells the next.
    pub(crate) fn note(&self) -> String {
        fs::read_to_string(self.notes()).unwrap_or_default()
    }
    pub(crate) fn set_note(&self, text: &str) -> io::Result<()> {
        if text.is_empty() {
            return match fs::remove_file(self.notes()) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
        }
        let whole = self.beside("note");
        fs::write(&whole, text)?;
        fs::rename(&whole, self.notes()).inspect_err(|_| drop(fs::remove_file(&whole)))
    }

    pub(crate) fn writable(&self) -> bool {
        let probe = self.beside("check");
        fs::write(&probe, []).is_ok() && fs::remove_file(probe).is_ok()
    }

    /// Whether another copy of the program put `file` in place already.
    pub(crate) fn holds(&self, file: &ReleaseFile) -> bool {
        fs::metadata(&self.file).is_ok_and(|m| m.len() == file.size)
            && hash(&self.file).is_ok_and(|sha| sha == file.sha256)
    }

    /// Runs the downloaded program once, unseen, and has it say what it is.
    pub(crate) fn try_out(&self, new: &Path, id: &str, version: &Version) -> Result<(), Failure> {
        let no = |why: String| Failure::new(Problem::DoesNotStart, why);
        let answer = self.beside("answer");
        let _ = fs::remove_file(&answer);
        let mut run = retried(|| {
            Command::new(new)
                .env(TRIAL, &answer)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        })
        .map_err(|e| no(e.to_string()))?;
        let since = Instant::now();
        while matches!(run.try_wait(), Ok(None)) {
            if since.elapsed() > TRIAL_TAKES {
                let _ = run.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = run.wait();
        let said = fs::read_to_string(&answer).unwrap_or_default();
        let _ = fs::remove_file(&answer);
        match said.split_once(' ') {
            Some((program, v)) if program == id && Version::parse(v).as_ref() == Some(version) => {
                Ok(())
            }
            _ => Err(no("it did not say what it is".into())),
        }
    }

    /// Gives `new` the program's name, and the program that had it another,
    /// which is returned.
    pub(crate) fn swap(&self, new: &Path) -> io::Result<String> {
        let before = self.beside("prev");
        let _ = fs::remove_file(&before);
        // Windows renames a running program's file but never deletes it.
        retried(|| fs::rename(&self.file, &before))?;
        if let Err(e) = retried(|| fs::rename(new, &self.file)) {
            retried(|| fs::rename(&before, &self.file))?;
            return Err(e);
        }
        let name = before.file_name().unwrap_or_default();
        Ok(name.to_string_lossy().into_owned())
    }

    /// Puts the version kept as `before` back.
    pub(crate) fn go_back(&self, before: &str) -> io::Result<()> {
        let kept = self.file.with_file_name(before);
        if kept.parent() != self.file.parent() || !kept.is_file() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let aside = self.beside("failed");
        retried(|| fs::rename(&self.file, &aside))?;
        if let Err(e) = retried(|| fs::rename(&kept, &self.file)) {
            retried(|| fs::rename(&aside, &self.file))?;
            return Err(e);
        }
        Ok(())
    }

    /// Lets go of earlier versions, and of downloads nobody finished.
    pub(crate) fn tidy(&self) {
        let (Some(directory), base) = (self.file.parent(), self.base()) else {
            return;
        };
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some((id, what)) = name
                .to_str()
                .and_then(|n| {
                    n.strip_prefix(&base)?
                        .strip_prefix('.')?
                        .strip_suffix(ending())
                })
                .and_then(|rest| rest.split_once('.'))
            else {
                continue;
            };
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let old = || {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age.as_secs() > 86_400))
            };
            let gone = match what {
                "prev" | "failed" => true,
                // Another copy may be at its download now.
                "new" | "answer" | "check" | "note" => old(),
                _ => false,
            };
            if gone {
                // One that still runs from its file goes another time.
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    pub(crate) fn start(&self, arguments: &[OsString]) -> io::Result<()> {
        Command::new(&self.file)
            .args(arguments)
            .env_remove(TRIAL)
            .spawn()
            .map(drop)
    }
}

fn ending() -> &'static str {
    std::env::consts::EXE_SUFFIX
}

/// A virus scanner holds a new file for a moment.
fn retried<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match act() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                std::thread::sleep(Duration::from_millis(100));
            }
            result => return result,
        }
    }
    act()
}

pub(crate) fn hash(path: &Path) -> io::Result<String> {
    let mut sha = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buffer = vec![0; 1 << 16];
    loop {
        match io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(crate::manifest::hex(&sha.finalize())),
            n => sha.update(&buffer[..n]),
        }
    }
}

pub(crate) fn runnable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    }
    let _ = path;
    Ok(())
}

/// Waits until the run `id` is gone, which may hold what only one can.
pub(crate) fn wait_for(id: u32, most: Duration) {
    #[cfg(windows)]
    // SAFETY: the handle is checked, waited on and closed here alone.
    unsafe {
        use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
        let run = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        if !run.is_null() {
            WaitForSingleObject(run, most.as_millis() as u32);
            CloseHandle(run);
        }
    }
    #[cfg(not(windows))]
    {
        let (since, run) = (Instant::now(), PathBuf::from(format!("/proc/{id}")));
        while run.exists() && since.elapsed() < most {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
