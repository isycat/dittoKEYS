//! A whole update from a server that stands in for GitHub, with throwaway
//! keys. The program is this test's own file, told by the environment to be one.
//! On macOS it is a bundle around a script, as a signed file takes no change.
#![cfg(any(windows, target_os = "linux", target_os = "macos"))]
use p256::{ecdsa::SigningKey, pkcs8::EncodePrivateKey};
use release_updates::{Place, Problem, Source, Updater, sign::Key};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};

const SYSTEM: &str = if cfg!(windows) {
    "windows-x64"
} else if cfg!(target_os = "macos") {
    "macos-arm64"
} else {
    "linux-x64"
};

fn key(seed: u8) -> Key {
    use base64::{Engine, prelude::BASE64_STANDARD};
    let private = SigningKey::from_slice(&[seed; 32]).unwrap();
    let point = private.verifying_key().to_sec1_point(false);
    let public: String = point.as_bytes()[1..]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let der = private.to_pkcs8_der().unwrap();
    Key::read(&format!(
        "{}.{public}",
        BASE64_STANDARD.encode(der.as_bytes())
    ))
    .unwrap()
}

/// A directory of releases, served as GitHub serves them.
struct Hub {
    root: PathBuf,
    site: String,
}
impl Hub {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "release-updates-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("home")).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let files = root.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                let path = first.split(' ').nth(1).unwrap().to_owned();
                let mut range = None;
                for line in lines.map_while(Result::ok).take_while(|l| !l.is_empty()) {
                    if let Some(r) = line.to_lowercase().strip_prefix("range: bytes=") {
                        let (a, b) = r.split_once('-').unwrap();
                        range = Some((a.parse().unwrap(), b.parse::<usize>().unwrap() + 1));
                    }
                }
                let body = if path.starts_with("/repos/") {
                    Some(list(&files))
                } else {
                    let name = path.split("/download/").nth(1).unwrap();
                    fs::read(files.join(name)).ok()
                };
                let (state, body) = match (body, range) {
                    (None, _) => ("404 Not Found", vec![]),
                    (Some(b), Some((from, to))) if to <= b.len() => {
                        ("206 Partial Content", b[from..to].to_vec())
                    }
                    (Some(_), Some(_)) => ("416 Range Not Satisfiable", vec![]),
                    (Some(b), None) => ("200 OK", b),
                };
                let head = format!(
                    "HTTP/1.1 {state}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(&body));
            }
        });
        Self { root, site }
    }

    fn release(&self, key: &Key, version: &str) -> PathBuf {
        let directory = self.root.join(format!("release-{version}"));
        fs::create_dir_all(directory.join(SYSTEM)).unwrap();
        pack(version, &directory.join(SYSTEM).join("program.bin"));
        let json = key.manifest("sample", version, &directory).unwrap();
        fs::write(directory.join("update.json"), json).unwrap();
        fs::rename(
            directory.join(SYSTEM).join("program.bin"),
            directory.join("program.bin"),
        )
        .unwrap();
        directory
    }

    fn program(&self) -> PathBuf {
        self.root.join("home").join(if cfg!(target_os = "macos") {
            "sample.app".into()
        } else {
            format!("sample{}", std::env::consts::EXE_SUFFIX)
        })
    }
    /// The version that is in the program's place.
    fn now(&self) -> String {
        if cfg!(target_os = "macos") {
            let names = fs::read_to_string(self.program().join("Contents/Info.plist")).unwrap();
            let (_, rest) = names.split_once("VersionString</key><string>").unwrap();
            return rest.split_once('<').unwrap().0.into();
        }
        let bytes = fs::read(self.program()).unwrap();
        let end = String::from_utf8_lossy(&bytes[bytes.len().saturating_sub(40)..]).into_owned();
        end.split_once("version=").unwrap().1.into()
    }
    fn installed(&self, version: &str, keys: &[&Key]) -> Updater {
        if !self.program().exists() {
            if cfg!(target_os = "macos") {
                bundle("1.0", &self.program());
            } else {
                fs::write(self.program(), "no program, version=1.0").unwrap();
            }
        }
        let source = Source {
            keys: keys.iter().map(|k| k.public().to_owned()).collect(),
            api: self.site.clone(),
            site: self.site.clone(),
            ..Source::github("someone/sample")
        };
        Updater::new(source, "sample", version, Place::at(self.program())).unwrap()
    }
    fn beside(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.root.join("home"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}
impl Drop for Hub {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// What a release has for this system.
fn pack(version: &str, to: &Path) {
    if cfg!(target_os = "macos") {
        let made = to.with_file_name("made");
        bundle(version, &made.join("sample.app"));
        run(
            "/usr/bin/ditto",
            &["-c", "-k", "--keepParent"],
            &[&made.join("sample.app"), to],
        );
        fs::remove_dir_all(made).unwrap();
        return;
    }
    let mut program = fs::read(std::env::current_exe().unwrap()).unwrap();
    // What follows a program's own bytes is no part of it, so this names the
    // version of this copy.
    program.extend(format!("\nversion={version}").bytes());
    fs::write(to, program).unwrap();
}

fn bundle(version: &str, at: &Path) {
    let programs = at.join("Contents/MacOS");
    fs::create_dir_all(&programs).unwrap();
    let names = [
        ("CFBundleExecutable", "sample"),
        ("CFBundleIdentifier", "someone.sample"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
    ];
    let names: String = names
        .iter()
        .map(|(key, value)| format!("<key>{key}</key><string>{value}</string>"))
        .collect();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>{names}</dict></plist>"#
    );
    fs::write(at.join("Contents/Info.plist"), plist).unwrap();
    let says = if version == "6.6.6" { "no" } else { "sample" };
    let script = programs.join("sample");
    let text = format!(
        "#!/bin/sh\n[ -z \"$DITTO_UPDATE_TRIAL\" ] || printf '{says} {version}' > \"$DITTO_UPDATE_TRIAL\"\n"
    );
    fs::write(&script, text).unwrap();
    run("/bin/chmod", &["755"], &[&script]);
    run("/usr/bin/codesign", &["--force", "--sign", "-"], &[at]);
}

fn run(tool: &str, arguments: &[&str], paths: &[&Path]) {
    let done = std::process::Command::new(tool)
        .args(arguments)
        .args(paths)
        .output()
        .unwrap();
    assert!(done.status.success(), "{tool}: {done:?}");
}

fn list(root: &Path) -> Vec<u8> {
    let tags: Vec<_> = fs::read_dir(root)
        .unwrap()
        .filter_map(|e| e.unwrap().file_name().into_string().ok())
        .filter(|name| name.starts_with("release-"))
        .map(|tag| {
            let draft = root.join(&tag).join("draft").exists();
            format!(r#"{{"tag_name":"{tag}","draft":{draft},"assets":[{{"name":"update.json"}}]}}"#)
        })
        .collect();
    format!("[{}]", tags.join(",")).into_bytes()
}

/// What a copy of this file does when an updater looks whether it starts:
/// the test harness runs this along with the rest, so it ends the run first.
#[ctor::ctor(unsafe)]
fn answers_a_trial() {
    let Some(answer) = std::env::var_os("DITTO_UPDATE_TRIAL") else {
        return;
    };
    let bytes = fs::read(std::env::current_exe().unwrap()).unwrap();
    let end = String::from_utf8_lossy(&bytes[bytes.len() - 40..]).into_owned();
    if let Some((_, version)) = end.split_once("version=")
        && version != "6.6.6"
    {
        fs::write(answer, format!("sample {version}")).unwrap();
    }
    std::process::exit(0);
}

#[test]
fn takes_the_newest_signed_release_and_lets_the_one_before_go() {
    let (hub, a, b) = (Hub::new(), key(1), key(2));
    hub.release(&a, "1.9");
    // The next key signs as well as the one in use.
    hub.release(&b, "1.10");
    fs::write(hub.release(&a, "2.0").join("draft"), "").unwrap();
    let old = hub.installed("1.0", &[&a, &b]);
    assert!(old.start());
    let update = old.check().unwrap().unwrap();
    assert_eq!(update.version(), "1.10");
    let mut told = Vec::new();
    old.install(&update, |share| told.push(share)).unwrap();
    assert!(told.is_sorted() && told.last() == Some(&1.));
    assert_eq!(hub.now(), "1.10");
    // It is there for the next start, and is not offered again meanwhile.
    assert!(old.check().unwrap().is_none());
    assert_eq!(hub.beside().len(), 3, "{:?}", hub.beside());
    let new = hub.installed("1.10", &[&a, &b]);
    assert!(new.start() && new.check().unwrap().is_none());
    new.runs_well();
    assert_eq!(hub.beside().len(), 1, "{:?}", hub.beside());
}

#[test]
fn a_version_that_never_gets_going_is_taken_back() {
    let (hub, a) = (Hub::new(), key(1));
    hub.release(&a, "1.1");
    let old = hub.installed("1.0", &[&a]);
    let update = old.check().unwrap().unwrap();
    old.install(&update, |_| ()).unwrap();
    let new = hub.installed("1.1", &[&a]);
    assert!(new.start() && new.start() && new.start());
    // The fourth start is of the one before, which is no program here.
    let _ = new.start();
    assert_eq!(hub.now(), "1.0");
    assert!(old.check().unwrap().is_none(), "offered again");
}

#[test]
fn nothing_but_the_makers_whole_program_is_taken() {
    let (hub, a, other) = (Hub::new(), key(1), key(9));
    let old = hub.installed("1.0", &[&a]);
    let refused = |version: &str, spoil: &dyn Fn(&Path)| {
        let directory = hub.release(&a, version);
        spoil(&directory);
        let result = match old.check() {
            Ok(Some(update)) => old.install(&update, |_| ()).err(),
            Ok(None) => panic!("{version} was passed over"),
            Err(why) => {
                assert!(why.contains("signed") || why.contains("another"), "{why}");
                None
            }
        };
        assert_eq!(hub.now(), "1.0", "{version}");
        assert_eq!(
            hub.beside().iter().filter(|n| !n.starts_with('.')).count(),
            1
        );
        let _ = fs::remove_dir_all(directory);
        result
    };
    let edit = |directory: &Path, from: &str, to: &str| {
        let file = directory.join("update.json");
        let json = fs::read_to_string(&file).unwrap();
        assert!(json.contains(from));
        fs::write(file, json.replace(from, to)).unwrap();
    };
    // Its bytes changed, with its size as it was.
    let changed = refused("1.1", &|d| {
        let file = d.join("program.bin");
        let mut bytes = fs::read(&file).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(file, bytes).unwrap();
    });
    assert_eq!(changed, Some(Problem::Damaged));
    let gone = refused("1.2", &|d| fs::remove_file(d.join("program.bin")).unwrap());
    assert_eq!(gone, Some(Problem::Offline));
    assert_eq!(refused("6.6.6", &|_| ()), Some(Problem::DoesNotStart));
    // An old release under a new number, one of another program, and one that
    // someone else signed.
    assert_eq!(refused("1.3", &|d| edit(d, "\"1.3\"", "\"1.3.0\"")), None);
    assert_eq!(
        refused("1.4", &|d| edit(d, "\"sample\"", "\"other\"")),
        None
    );
    assert_eq!(
        refused("1.5", &|d| edit(d, "program.bin", "program.exe")),
        None
    );
    let strange = other.manifest("sample", "1.6", &{
        let d = hub.root.join("strange");
        fs::create_dir_all(d.join(SYSTEM)).unwrap();
        fs::write(d.join(SYSTEM).join("program.bin"), "x").unwrap();
        d
    });
    let strange = strange.unwrap();
    assert_eq!(
        refused("1.6", &|d| fs::write(d.join("update.json"), &strange)
            .unwrap()),
        None
    );
}

#[test]
fn a_copy_that_missed_a_change_of_keys_comes_in_steps() {
    let (hub, a, b, c) = (Hub::new(), key(1), key(2), key(3));
    for (key, version) in [
        (&a, "1.1"),
        (&b, "1.2"),
        (&b, "1.3"),
        (&c, "1.4"),
        (&c, "1.5"),
    ] {
        hub.release(key, version);
    }
    let update = hub.installed("1.0", &[&a, &b]).check().unwrap().unwrap();
    assert_eq!(update.version(), "1.3");
}

#[test]
fn only_a_numbered_version_is_updated_and_choices_are_kept() {
    let (hub, a) = (Hub::new(), key(1));
    let source = Source::github("someone/sample");
    assert!(Updater::new(source, "sample", "dev", Place::at(hub.program())).is_none());
    let updater = hub.installed("1.0", &[&a]);
    updater.keep("later", "2026-12-31");
    updater.keep("next", "1.1");
    updater.keep("later", "");
    assert_eq!(updater.kept("later"), None);
    assert_eq!(updater.kept("next").as_deref(), Some("1.1"));
    updater.keep("next", "");
    assert_eq!(hub.beside().len(), 1);
}

/// Over the system's own TLS, to GitHub itself.
#[test]
#[ignore = "Requires the internet and a public repository"]
fn reads_the_releases_on_github() {
    let hub = Hub::new();
    let source = Source::github("isycat/dittoKEYS");
    let place = Place::at(hub.program());
    let updater = Updater::new(source, "dittokeys", "999999", place).unwrap();
    match updater.check() {
        Ok(found) => assert!(found.is_none()),
        // Said over TLS too, to an address that many others ask from.
        Err(why) => assert!(why.contains("403") || why.contains("429"), "{why}"),
    }
}
