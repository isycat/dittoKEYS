use crate::{
    KEYS, Version,
    manifest::{self, ReleaseFile},
    place::{self, Place, TRIAL},
    web::Web,
};
use std::{
    ffi::OsString,
    fs,
    io::Write,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

const PAGE: usize = 100;
const MOST_PAGES: usize = 5;
const MOST_STARTS: u32 = 3;
const PIECE: u64 = 4 << 20;
/// Between tries at a piece of a download, ms.
const PAUSES: [u64; 4] = [500, 2_000, 5_000, 0];

/// Where releases are, and whose signature they carry.
#[derive(Clone, Debug)]
pub struct Source {
    /// The public GitHub repository, `owner/name`. They are read without
    /// signing in, so nothing is ever found in a private one.
    pub repository: String,
    pub keys: Vec<String>,
    /// Where GitHub's API and its repositories are.
    pub api: String,
    pub site: String,
}

impl Source {
    pub fn github(repository: &str) -> Self {
        Self {
            repository: repository.into(),
            keys: KEYS.map(str::to_owned).into(),
            api: "https://api.github.com".into(),
            site: "https://github.com".into(),
        }
    }
    fn address(&self, tag: &str, file: &str) -> String {
        let Self {
            site, repository, ..
        } = self;
        format!("{site}/{repository}/releases/download/{tag}/{file}")
    }
}

/// Why a new version was not put in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The download stopped.
    Offline,
    /// It is not what the program's maker released.
    Damaged,
    /// It does not start here, and is not offered again.
    DoesNotStart,
    /// The disk is full, or something holds the program's file.
    NotInPlace,
}

#[derive(Debug)]
pub(crate) struct Failure {
    pub problem: Problem,
    pub why: String,
}
impl Failure {
    pub fn new(problem: Problem, why: impl Into<String>) -> Self {
        Self {
            problem,
            why: why.into(),
        }
    }
}
impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Self::new(Problem::NotInPlace, e.to_string())
    }
}

/// A newer version, known to be the program's maker's.
#[derive(Clone, Debug)]
pub struct Update(ReleaseFile);
impl Update {
    /// One that is nowhere, to draw what is shown of it.
    pub fn drawn(version: &str) -> Option<Self> {
        Some(Self(ReleaseFile {
            version: Version::parse(version)?,
            tag: String::new(),
            name: String::new(),
            size: 0,
            sha256: String::new(),
        }))
    }
    pub fn version(&self) -> String {
        self.0.version.to_string()
    }
}

/// Finds a program's newer version, brings it in and starts it. Whether to
/// ask, when, and in what words is the program's.
pub struct Updater {
    source: Source,
    /// The id its releases are signed for.
    program: String,
    running: Version,
    place: Place,
    /// Held while a new version comes in.
    one: Mutex<()>,
    /// Held while the program's file has no name of its own.
    swapping: Mutex<()>,
    /// Held while what is kept for a later run changes.
    keeping: Mutex<()>,
}

fn held(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

impl Updater {
    /// None where the version is no number, as a build from source has none.
    pub fn new(source: Source, program: &str, version: &str, place: Place) -> Option<Self> {
        Place::system()?;
        Some(Self {
            source,
            program: program.into(),
            running: Version::parse(version)?,
            place,
            one: Mutex::new(()),
            swapping: Mutex::new(()),
            keeping: Mutex::new(()),
        })
    }

    pub fn version(&self) -> String {
        self.running.to_string()
    }

    /// The first thing a program does. False where this run is to end at once:
    /// it was only a look at whether this version starts, or this version
    /// never got going and the one before it was started in its place.
    #[must_use]
    pub fn start(&self) -> bool {
        if let Some(answer) = std::env::var_os(TRIAL) {
            let _ = fs::write(answer, format!("{} {}", self.program, self.running));
            return false;
        }
        if let Some(before) = self.kept("ends").and_then(|id| id.parse().ok()) {
            place::wait_for(before, Duration::from_secs(10));
            self.keep("ends", "");
        }
        !self.goes_back()
    }

    /// Counts this start of a version just put in place. After three that
    /// never came to `runs_well`, the one before is put back.
    fn goes_back(&self) -> bool {
        let Some((version, starts, before)) = self.trying() else {
            return false;
        };
        if version != self.running {
            return false;
        }
        if starts < MOST_STARTS {
            self.keep("trying", &format!("{version} {} {before}", starts + 1));
            return false;
        }
        self.keep("trying", "");
        self.keep("broken", &version.to_string());
        self.place.go_back(&before).is_ok()
            && self
                .place
                .start(&std::env::args_os().skip(1).collect::<Vec<_>>())
                .is_ok()
    }

    fn trying(&self) -> Option<(Version, u32, String)> {
        let kept = self.kept("trying")?;
        let mut parts = kept.splitn(3, ' ');
        Some((
            Version::parse(parts.next()?)?,
            parts.next()?.parse().ok()?,
            parts.next()?.into(),
        ))
    }

    /// This version got going, so the one before it can go.
    pub fn runs_well(&self) {
        // Another copy put a version in place that has not run yet: what it
        // would go back to stays.
        if self.trying().is_some_and(|(v, ..)| v != self.running) {
            return;
        }
        self.keep("trying", "");
        self.place.tidy();
    }

    /// Looks for a newer version. Downloads nothing of it.
    pub fn check(&self) -> Result<Option<Update>, String> {
        if !self.place.writable() {
            return Err("the program's directory cannot be written to".into());
        }
        let Some(file) = self.newest().map_err(|f| f.why)? else {
            return Ok(None);
        };
        let left = self.kept("broken").and_then(|v| Version::parse(&v))
            == Some(file.version.clone())
            || self.place.holds(&file);
        Ok((!left).then_some(Update(file)))
    }

    fn newest(&self) -> Result<Option<ReleaseFile>, Failure> {
        let web = Web::new();
        let Source {
            api, repository, ..
        } = &self.source;
        let mut newer = Vec::new();
        for page in 1..=MOST_PAGES {
            let list = web
                .whole(&format!(
                    "{api}/repos/{repository}/releases?per_page={PAGE}&page={page}"
                ))
                .map_err(|e| Failure::new(Problem::Offline, e))?;
            let (found, count) = manifest::newer(&list, &self.running)
                .ok_or_else(|| Failure::new(Problem::Damaged, "the releases cannot be read"))?;
            newer.extend(found);
            if count < PAGE {
                break;
            }
        }
        newer.sort_by(|a, b| a.0.cmp(&b.0));
        let Some(last) = newer.pop() else {
            return Ok(None);
        };
        let failure = match self.signed(&web, &last) {
            Err(f) if f.problem == Problem::Damaged => f,
            result => return result,
        };
        // Signed with a key this version doesn't know. Its keys were changed
        // more than once since, and the last release it does know has the later
        // ones. A key signs from one release up to another, so halving finds it.
        let broken = self.kept("broken").and_then(|v| Version::parse(&v));
        newer.retain(|(v, _)| Some(v) != broken.as_ref());
        let (mut from, mut until, mut found) = (0, newer.len(), None);
        while from < until {
            let at = (from + until) / 2;
            match self.signed(&web, &newer[at]) {
                Ok(Some(file)) => {
                    found = Some(file);
                    from = at + 1;
                }
                Err(f) if f.problem != Problem::Damaged => return Err(f),
                _ => until = at,
            }
        }
        found.map(Some).ok_or(failure)
    }

    /// This system's file of a release, its signature checked.
    fn signed(
        &self,
        web: &Web,
        (version, tag): &(Version, String),
    ) -> Result<Option<ReleaseFile>, Failure> {
        let json = web
            .whole(&self.source.address(tag, manifest::NAME))
            .map_err(|e| Failure::new(Problem::Offline, e))?;
        let system = Place::system().unwrap_or_default();
        manifest::file(
            &json,
            &self.program,
            version,
            tag,
            system,
            &self.source.keys,
        )
    }

    /// Downloads `update`, checks it, tries it out and puts it in the
    /// program's place, telling how much is there, from 0 to 1. The next
    /// start is the new version.
    pub fn install(&self, update: &Update, told: impl FnMut(f32)) -> Result<(), Problem> {
        let _one = held(&self.one);
        self.bring(&update.0, told).map_err(|failure| {
            if failure.problem == Problem::DoesNotStart {
                self.keep("broken", &update.version());
            }
            failure.problem
        })
    }

    fn bring(&self, file: &ReleaseFile, mut told: impl FnMut(f32)) -> Result<(), Failure> {
        if self.place.holds(file) {
            return Ok(());
        }
        let new = self.place.beside("new");
        let result = self.download(file, &new, &mut told).and_then(|()| {
            let new = self.place.unpack(new.clone())?;
            self.place.try_out(&new, &self.program, &file.version)?;
            let _swapping = held(&self.swapping);
            let before = self.place.swap(&new)?;
            self.keep("trying", &format!("{} 0 {before}", file.version));
            Ok(())
        });
        self.place.clear();
        result
    }

    fn download(
        &self,
        file: &ReleaseFile,
        to: &std::path::Path,
        told: &mut impl FnMut(f32),
    ) -> Result<(), Failure> {
        let web = Web::new();
        let url = self.source.address(&file.tag, &file.name);
        let mut out = fs::File::create(to)?;
        let mut at = 0;
        while at < file.size {
            let length = PIECE.min(file.size - at);
            let mut tries = PAUSES.iter();
            let bytes = loop {
                match (web.part(&url, at, length), tries.next()) {
                    (Ok(bytes), _) => break bytes,
                    (Err(_), Some(&pause)) if pause > 0 => {
                        std::thread::sleep(Duration::from_millis(pause));
                    }
                    (Err(e), _) => return Err(Failure::new(Problem::Offline, e)),
                }
            };
            out.write_all(&bytes)?;
            at += length;
            told(at as f32 / file.size as f32);
        }
        out.sync_all()?;
        drop(out);
        // Of what the disk gives back, not of what was sent to it.
        if place::hash(to)? != file.sha256 {
            return Err(Failure::new(
                Problem::Damaged,
                "it is not the file that was released",
            ));
        }
        Ok(())
    }

    /// Starts the version now in the program's place, which waits until this
    /// run is gone. The last thing a program does.
    pub fn start_anew(&self) -> bool {
        self.keep("ends", &std::process::id().to_string());
        let started = self.place.start(&[] as &[OsString]).is_ok();
        if !started {
            self.keep("ends", "");
        }
        started
    }

    /// Waits until the program's file has its name. Called before a run ends.
    pub fn settle(&self) {
        // The process ends with this held, so no swap begins after it.
        std::mem::forget(held(&self.swapping));
    }

    /// What was kept under `key` for a later run, beside the program.
    pub fn kept(&self, key: &str) -> Option<String> {
        self.place.note().lines().find_map(|line| {
            let (name, value) = line.split_once(' ')?;
            (name == key && !value.is_empty()).then(|| value.to_owned())
        })
    }

    /// Keeps one line under `key`; an empty one is let go.
    pub fn keep(&self, key: &str, value: &str) {
        let _keeping = held(&self.keeping);
        let note = self.place.note();
        let mut next: String = note
            .lines()
            .filter(|line| line.split_once(' ').is_none_or(|(name, _)| name != key))
            .flat_map(|line| [line, "\n"])
            .collect();
        if !value.is_empty() {
            next.push_str(&format!("{key} {value}\n"));
        }
        if next != note {
            let _ = self.place.set_note(&next);
        }
    }
}
