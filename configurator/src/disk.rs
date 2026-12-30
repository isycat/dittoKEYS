//! The computer's own files, as the ditto file picker looks at them. Nothing
//! here changes a file, except that the picker can make and name directories.
use ditto::{Disk, DittoIcons, FileEntry, FilePlace, Looked, Usual};
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

pub struct System;

/// Looks off the interface's thread: a sleeping disk or a network drive can
/// take seconds.
fn away<T: Send + 'static>(look: impl FnOnce() -> io::Result<T> + Send + 'static) -> Looked<T> {
    let (send, found) = futures_channel::oneshot::channel();
    std::thread::spawn(move || {
        // The picker may have been closed meanwhile.
        let _ = send.send(look().map_err(|e| e.to_string()));
    });
    Box::pin(async move {
        found
            .await
            .unwrap_or_else(|_| Err("The disk could not be read.".into()))
    })
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || match text(path).trim_end_matches(['\\', '/']) {
            "" => "Computer".into(),
            drive => drive.to_owned(),
        },
        |name| name.to_string_lossy().into_owned(),
    )
}

fn entry_of(path: &Path, data: &fs::Metadata) -> FileEntry {
    let name = name_of(path);
    FileEntry {
        path: text(path),
        directory: data.is_dir(),
        size: data.is_file().then(|| data.len()),
        modified: data
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .and_then(|at| i64::try_from(at.as_millis()).ok()),
        // A drive is marked hidden too, but is always there to go to.
        hidden: path.parent().is_some() && system::hidden(&name, data),
        name,
        ..Default::default()
    }
}

/// A path with nothing left in it that goes back up.
fn plain(path: &Path) -> PathBuf {
    let mut whole = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                whole.pop();
            }
            part => whole.push(part),
        }
    }
    whole
}

/// The year, month and day here.
pub fn today() -> Option<[i32; 3]> {
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?;
    system::local_day(i64::try_from(now.as_millis()).ok()?)
}

/// The directory a picker starts in.
pub fn start() -> Option<String> {
    [Usual::Documents, Usual::Home]
        .into_iter()
        .find_map(system::usual)
        .map(|path| text(&path))
}

impl Disk for System {
    fn list(&self, directory: Option<&str>) -> Looked<Vec<FileEntry>> {
        let directory = directory.map(PathBuf::from);
        away(move || {
            let Some(directory) = directory else {
                return Ok(system::drives()
                    .into_iter()
                    .map(|(path, name)| FileEntry {
                        path: text(&path),
                        name,
                        directory: true,
                        icon: Some(DittoIcons::HARD_DRIVE),
                        ..Default::default()
                    })
                    .collect());
            };
            Ok(fs::read_dir(directory)?
                .flatten()
                .filter_map(|one| {
                    // What a link stands for, or the link where that is gone.
                    let data = fs::metadata(one.path()).or_else(|_| one.metadata()).ok()?;
                    Some(entry_of(&one.path(), &data))
                })
                .collect())
        })
    }

    fn entry(&self, path: &str) -> Looked<Option<FileEntry>> {
        let path = PathBuf::from(path);
        away(move || match fs::metadata(&path) {
            Ok(data) => Ok(Some(entry_of(&path, &data))),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(None)
            }
            Err(e) => Err(e),
        })
    }

    fn places(&self) -> Looked<Vec<FilePlace>> {
        away(|| {
            let usual = [
                ("Home", DittoIcons::HOME, Usual::Home),
                ("Desktop", DittoIcons::DESKTOP_WINDOWS, Usual::Desktop),
                ("Documents", DittoIcons::DESCRIPTION, Usual::Documents),
                ("Downloads", DittoIcons::DOWNLOAD, Usual::Downloads),
            ];
            let mut places = Vec::new();
            for (name, icon, which) in usual {
                if let Some(path) = system::usual(which) {
                    places.push(FilePlace::new(name, text(&path), icon, "Places").usual(which));
                }
            }
            for (path, name) in system::drives() {
                places.push(FilePlace::new(
                    name,
                    text(&path),
                    DittoIcons::HARD_DRIVE,
                    "Drives",
                ));
            }
            Ok(places)
        })
    }

    fn make(&self, directory: &str, name: &str) -> Looked<String> {
        let path = Path::new(directory).join(name);
        away(move || fs::create_dir(&path).map(|()| text(&path)))
    }

    fn rename(&self, path: &str, name: &str) -> Looked<String> {
        let from = PathBuf::from(path);
        let to = from.with_file_name(name);
        let name = name.to_owned();
        away(move || {
            // Changing only the case names the same file.
            let same = from.as_os_str().eq_ignore_ascii_case(to.as_os_str());
            if !same && fs::symlink_metadata(&to).is_ok() {
                return Err(io::Error::other(format!("{name} is already there")));
            }
            fs::rename(&from, &to).map(|()| text(&to))
        })
    }

    fn parent(&self, path: &str) -> Option<String> {
        Path::new(path).parent().map(text)
    }

    fn name(&self, path: &str) -> String {
        name_of(Path::new(path))
    }

    fn resolve(&self, directory: Option<&str>, typed: &str) -> Option<String> {
        // A path copied from the file manager has quotes round it.
        let typed = typed.trim().trim_matches('"');
        if typed.is_empty() {
            return None;
        }
        let path = system::whole(typed);
        if path.is_absolute() {
            return Some(text(&plain(&path)));
        }
        directory.map(|directory| text(&plain(&Path::new(directory).join(path))))
    }

    fn refuses(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return Some("Enter a name.".into());
        }
        if matches!(name, "." | "..") {
            return Some(format!("{name} is not a name."));
        }
        system::refuses(name)
    }

    fn written(&self, modified: i64) -> String {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        system::local_day(modified)
            .and_then(|[year, month, day]| {
                let month = MONTHS.get(usize::try_from(month).ok()?.checked_sub(1)?)?;
                Some(format!("{day} {month} {year}"))
            })
            .unwrap_or_default()
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, os::windows::fs::MetadataExt, ptr};
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, GetLogicalDrives, GetVolumeInformationW},
        System::{
            Com::CoTaskMemFree,
            Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        },
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Profile,
            SHGetKnownFolderPath,
        },
    };

    pub fn hidden(_: &str, data: &fs::Metadata) -> bool {
        data.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
    }

    pub fn usual(which: Usual) -> Option<PathBuf> {
        let id = match which {
            Usual::Home => FOLDERID_Profile,
            Usual::Desktop => FOLDERID_Desktop,
            Usual::Documents => FOLDERID_Documents,
            Usual::Downloads => FOLDERID_Downloads,
        };
        let mut found = ptr::null_mut();
        // SAFETY: the id and the out pointer live through the call. The path
        // is NUL-terminated on success, is copied, and is freed either way.
        unsafe {
            let result = SHGetKnownFolderPath(&id, 0, ptr::null_mut(), &mut found);
            let path = (result >= 0 && !found.is_null()).then(|| {
                let len = (0..).take_while(|&i| *found.add(i) != 0).count();
                PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(found, len)))
            });
            CoTaskMemFree(found.cast());
            path
        }
    }

    /// Every drive, by its label where it has one.
    pub fn drives() -> Vec<(PathBuf, String)> {
        // SAFETY: no preconditions.
        let there = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| there & (1 << i) != 0)
            .map(|i| {
                let letter = char::from(b'A' + i);
                let root = format!("{letter}:\\");
                let name = match label(&root) {
                    Some(label) => format!("{label} ({letter}:)"),
                    None => format!("{letter}:"),
                };
                (PathBuf::from(root), name)
            })
            .collect()
    }

    fn label(root: &str) -> Option<String> {
        let root: Vec<u16> = root.encode_utf16().chain([0]).collect();
        let mut name = [0u16; 261];
        // SAFETY: the root is NUL-terminated, the buffer's length is given,
        // and everything not asked for is null.
        let read = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                0,
            )
        };
        let len = name.iter().position(|&c| c == 0)?;
        (read != 0 && len > 0).then(|| String::from_utf16_lossy(&name[..len]))
    }

    /// `D:` alone means the drive, not where a program last was on it.
    pub fn whole(typed: &str) -> PathBuf {
        let typed = typed.replace('/', "\\");
        match typed.as_bytes() {
            [letter, b':'] if letter.is_ascii_alphabetic() => PathBuf::from(typed + "\\"),
            _ => PathBuf::from(typed),
        }
    }

    pub fn refuses(name: &str) -> Option<String> {
        if let Some(c) = name
            .chars()
            .find(|c| c.is_control() || r#"<>:"/\|?*"#.contains(*c))
        {
            return Some(if c.is_control() {
                "A name can’t hold control characters.".into()
            } else {
                format!("A name can’t hold {c}")
            });
        }
        if name.ends_with(['.', ' ']) {
            return Some("A name can’t end with a full stop or a space.".into());
        }
        let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
        let device = matches!(&*stem, "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.ends_with(|c: char| ('1'..='9').contains(&c)));
        device.then(|| format!("Windows keeps the name {stem} for itself."))
    }

    pub fn local_day(modified: i64) -> Option<[i32; 3]> {
        // From 1601 in steps of 100 ns.
        let ticks = u64::try_from(modified.checked_add(11_644_473_600_000)?).ok()? * 10_000;
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        // SAFETY: plain values, all of which live through the calls. No zone
        // given means the person's own.
        unsafe {
            let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = Default::default();
            let done = FileTimeToSystemTime(&file, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(ptr::null(), &utc, &mut local) != 0;
            done.then(|| [local.wYear, local.wMonth, local.wDay].map(i32::from))
        }
    }
}

#[cfg(not(windows))]
mod system {
    use super::*;

    pub fn hidden(name: &str, _: &fs::Metadata) -> bool {
        name.starts_with('.')
    }

    pub fn usual(which: Usual) -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let path = match which {
            Usual::Home => home,
            Usual::Desktop => home.join("Desktop"),
            Usual::Documents => home.join("Documents"),
            Usual::Downloads => home.join("Downloads"),
        };
        (path.is_absolute() && path.is_dir()).then_some(path)
    }

    pub fn drives() -> Vec<(PathBuf, String)> {
        vec![("/".into(), "Computer".into())]
    }

    pub fn whole(typed: &str) -> PathBuf {
        match (typed.strip_prefix('~'), usual(Usual::Home)) {
            (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                home.join(rest.trim_start_matches('/'))
            }
            _ => typed.into(),
        }
    }

    pub fn refuses(name: &str) -> Option<String> {
        name.contains(['/', '\0'])
            .then(|| "A name can’t hold /".into())
    }

    pub fn local_day(modified: i64) -> Option<[i32; 3]> {
        let seconds = libc::time_t::try_from(modified.div_euclid(1000)).ok()?;
        // SAFETY: `tm` is plain data, and both pointers live through the call.
        unsafe {
            let mut day: libc::tm = std::mem::zeroed();
            (!libc::localtime_r(&seconds, &mut day).is_null())
                .then(|| [day.tm_year + 1900, day.tm_mon + 1, day.tm_mday])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait<T>(looked: Looked<T>) -> Result<T, String> {
        pollster::block_on(looked)
    }

    #[test]
    fn lists_makes_and_names_without_writing_over_anything() {
        let at = std::env::temp_dir().join(format!("dittokeys-disk-{}", std::process::id()));
        fs::create_dir_all(&at).unwrap();
        fs::write(at.join("a.bin"), [1, 2, 3]).unwrap();
        fs::write(at.join("b.bin"), []).unwrap();
        let here = text(&at);
        let made = wait(System.make(&here, "firmware")).unwrap();
        assert_eq!(System.parent(&made).as_deref(), Some(&*here));
        let mut all = wait(System.list(Some(&here))).unwrap();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(
            all.iter()
                .map(|e| (&*e.name, e.directory, e.size))
                .collect::<Vec<_>>(),
            [
                ("a.bin", false, Some(3)),
                ("b.bin", false, Some(0)),
                ("firmware", true, None)
            ]
        );
        assert!(!System.written(all[0].modified.unwrap()).is_empty());
        let a = &all[0].path;
        assert!(wait(System.rename(a, "b.bin")).is_err());
        assert!(wait(System.make(&here, "firmware")).is_err());
        let c = wait(System.rename(a, "c.bin")).unwrap();
        assert_eq!(wait(System.entry(&c)).unwrap().unwrap().size, Some(3));
        assert!(wait(System.entry(a)).unwrap().is_none());
        fs::remove_dir_all(at).unwrap();
    }

    #[test]
    fn typed_paths_are_whole_and_plain() {
        let here = text(&std::env::temp_dir());
        let at = |typed: &str| System.resolve(Some(&here), typed);
        let file = text(&Path::new(&here).join("a.bin"));
        assert_eq!(at("a.bin").as_deref(), Some(&*file));
        assert_eq!(at("x/../a.bin").as_deref(), Some(&*file));
        assert_eq!(at(&format!("\"{file}\"")).as_deref(), Some(&*file));
        assert_eq!(at(" "), None);
        assert_eq!(System.resolve(None, "a.bin"), None);
        assert!(System.refuses("").is_some() && System.refuses("..").is_some());
        assert!(System.refuses("a/b").is_some() && System.refuses("a.bin").is_none());
    }
}
