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

/// The one file a program is, or on macOS its bundle, under the name it has.
#[derive(Clone, Debug)]
pub struct Place {
    pub(crate) file: PathBuf,
}

impl Place {
    /// What this run was started from. None on macOS outside a bundle, as
    /// releases for it are bundles.
    pub fn of_this_run() -> Option<Self> {
        // Linux names the file the run came from, wherever that is now.
        let file = std::env::current_exe().ok()?;
        if cfg!(target_os = "macos") {
            return bundle(&file).map(|bundle| Self::at(bundle.into()));
        }
        Some(Self::at(file))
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
        } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            Some("macos-arm64")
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
        if cfg!(target_os = "macos") {
            // What was downloaded was packed, so it is told by its version.
            return property(&self.file, "CFBundleShortVersionString")
                .and_then(|v| Version::parse(&v))
                == Some(file.version.clone());
        }
        fs::metadata(&self.file).is_ok_and(|m| m.len() == file.size)
            && hash(&self.file).is_ok_and(|sha| sha == file.sha256)
    }

    /// The program that was downloaded as `new`, ready to run.
    pub(crate) fn unpack(&self, new: PathBuf) -> Result<PathBuf, Failure> {
        if !cfg!(target_os = "macos") {
            runnable(&new)?;
            return Ok(new);
        }
        // By the system's own tool, which keeps links, permissions and the
        // bundle's signature.
        let to = self.beside("unpacked");
        remove(&to);
        if !ran(Command::new("/usr/bin/ditto").arg("-xk").args([&new, &to])) {
            return Err(Failure::new(Problem::Damaged, "it could not be unpacked"));
        }
        let mut inside = fs::read_dir(&to)?.flatten().map(|entry| entry.path());
        let whole = inside
            .find(|path| path.extension().is_some_and(|e| e == "app"))
            .filter(|bundle| {
                ran(Command::new("/usr/bin/codesign")
                    .args(["--verify", "--deep", "--strict"])
                    .arg(bundle))
            });
        whole.ok_or_else(|| Failure::new(Problem::DoesNotStart, "it holds no whole program"))
    }
    /// Lets go of a download.
    pub(crate) fn clear(&self) {
        remove(&self.beside("new"));
        if cfg!(target_os = "macos") {
            remove(&self.beside("unpacked"));
        }
    }

    /// Runs the downloaded program once, unseen, and has it say what it is.
    pub(crate) fn try_out(&self, new: &Path, id: &str, version: &Version) -> Result<(), Failure> {
        let no = |why: String| Failure::new(Problem::DoesNotStart, why);
        let answer = self.beside("answer");
        let _ = fs::remove_file(&answer);
        let mut run = retried(|| {
            Command::new(executable(new))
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
        remove(&before);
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
        if kept.parent() != self.file.parent() || !kept.exists() {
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
                "new" | "unpacked" | "answer" | "check" | "note" => old(),
                _ => false,
            };
            if gone {
                // One that still runs from its file goes another time.
                remove(&entry.path());
            }
        }
    }

    pub(crate) fn start(&self, arguments: &[OsString]) -> io::Result<()> {
        Command::new(executable(&self.file))
            .args(arguments)
            .env_remove(TRIAL)
            .spawn()
            .map(drop)
    }
}

fn ending() -> &'static str {
    if cfg!(target_os = "macos") {
        ".app"
    } else {
        std::env::consts::EXE_SUFFIX
    }
}

/// The directory a program is in, where it keeps what is its own. A macOS
/// bundle is one thing, and replaced whole, so that is beside it.
pub fn directory() -> io::Result<PathBuf> {
    let file = std::env::current_exe()?;
    let program = bundle(&file).unwrap_or(&file);
    let directory = program.parent().ok_or(io::ErrorKind::NotFound)?;
    Ok(directory.into())
}

/// The bundle that `file` is the executable of: `Contents/MacOS/<name>` in it.
fn bundle(file: &Path) -> Option<&Path> {
    let bundle = file.ancestors().nth(3)?;
    let named = |path: &Path, name: &str| path.file_name().is_some_and(|n| n == name);
    let (programs, contents) = (file.parent()?, file.ancestors().nth(2)?);
    (named(programs, "MacOS")
        && named(contents, "Contents")
        && bundle.extension().is_some_and(|e| e == "app"))
    .then_some(bundle)
}

fn executable(program: &Path) -> PathBuf {
    if !cfg!(target_os = "macos") {
        return program.into();
    }
    let name = property(program, "CFBundleExecutable").unwrap_or_default();
    program.join("Contents/MacOS").join(name)
}

/// What a bundle says of itself.
fn property(bundle: &Path, key: &str) -> Option<String> {
    let told = Command::new("/usr/libexec/PlistBuddy")
        .args(["-c", &format!("Print :{key}")])
        .arg(bundle.join("Contents/Info.plist"))
        .stdin(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    Some(String::from_utf8(told.stdout).ok()?.trim().to_owned())
}

fn ran(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// A file, or a bundle with all in it.
fn remove(path: &Path) {
    let _ = match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(_) => Ok(()),
    };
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

fn runnable(path: &Path) -> io::Result<()> {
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
        #[cfg(target_os = "macos")]
        // SAFETY: signal 0 asks whether the run is there, and sends nothing.
        let runs = || unsafe { libc::kill(id as libc::pid_t, 0) == 0 };
        #[cfg(not(target_os = "macos"))]
        let runs = || Path::new(&format!("/proc/{id}")).exists();
        let since = Instant::now();
        while runs() && since.elapsed() < most {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_bundle_is_found_from_its_executable() {
    let found = |path: &str| bundle(Path::new(path)).map(|p| p.to_str().unwrap().to_owned());
    assert_eq!(
        found("/Applications/dittoKEYS.app/Contents/MacOS/dittoKEYS").as_deref(),
        Some("/Applications/dittoKEYS.app")
    );
    assert_eq!(found("/somewhere.app/target/release/configurator"), None);
    assert_eq!(found("/configurator"), None);
}
