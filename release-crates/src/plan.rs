//! What to publish, decided from what is here and what is on crates.io.

use semver::{Version, VersionReq};
use std::{collections::BTreeMap, fmt, path::PathBuf};

pub type Files = BTreeMap<String, Vec<u8>>;

/// The manifest as written. Cargo.toml in a published crate is Cargo's own rewrite, which differs between its versions.
pub const MANIFEST: &str = "Cargo.toml.orig";

pub struct Package {
    pub name: String,
    pub version: Version,
    pub repository: String,
    pub described: bool,
    pub manifest: PathBuf,
    pub dependencies: Vec<(String, VersionReq)>,
    pub files: Files,
}

pub struct Published {
    pub version: Version,
    pub files: Files,
}

#[derive(Debug, PartialEq)]
pub enum Verdict {
    New,
    Changed(Version),
    Unchanged,
    Problem(String),
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::New => write!(f, "new"),
            Self::Changed(from) => write!(f, "changed since {from}"),
            Self::Unchanged => write!(f, "unchanged"),
            Self::Problem(problem) => write!(f, "{problem}"),
        }
    }
}

/// Files that Cargo adds, which say nothing about the crate.
pub fn generated(name: &str) -> bool {
    matches!(
        name,
        "Cargo.toml" | "Cargo.lock" | ".cargo_vcs_info.json" | ".cargo-ok"
    )
}

pub fn index_path(name: &str) -> String {
    let name = name.to_lowercase();
    match name.len() {
        1 | 2 => format!("{}/{name}", name.len()),
        3 => format!("3/{}/{name}", &name[..1]),
        _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
    }
}

pub fn verdict(package: &Package, published: Option<&Published>) -> Verdict {
    let Some(published) = published else {
        return Verdict::New;
    };
    let manifest = published
        .files
        .get(MANIFEST)
        .map(|file| String::from_utf8_lossy(file));
    if !manifest.is_some_and(|file| file.contains(&format!("\"{}\"", package.repository))) {
        return Verdict::Problem("this name on crates.io is somebody else's".into());
    }
    let (here, there) = (&package.version, &published.version);
    let changed = without_version(&package.files, here) != without_version(&published.files, there);
    match (changed, here > there) {
        (true, true) => Verdict::Changed(there.clone()),
        (true, false) => Verdict::Problem(format!(
            "changed since {there} was published, so raise its version"
        )),
        (false, _) if here == there => Verdict::Unchanged,
        (false, _) => Verdict::Problem(format!(
            "the same as the published {there}, so leave its version at that"
        )),
    }
}

fn without_version(files: &Files, version: &Version) -> Files {
    let mut files = files.clone();
    if let Some(manifest) = files.get_mut(MANIFEST) {
        let line = format!("\nversion = \"{version}\"\n");
        *manifest = String::from_utf8_lossy(manifest)
            .replacen(&line, "\n", 1)
            .into_bytes();
    }
    files
}

/// What crates.io or the crates' users would stumble over, whatever has changed.
pub fn problems(packages: &[Package]) -> Vec<String> {
    let mut problems = Vec::new();
    for package in packages {
        let name = &package.name;
        if !package.described || package.repository.is_empty() {
            problems.push(format!(
                "{name}: needs a description, a license and a repository"
            ));
        }
        let ours = |name: &str| name.starts_with("dittokeys-");
        if !ours(name) && package.dependencies.iter().any(|(needed, _)| ours(needed)) {
            problems.push(format!(
                "{name}: builds on a dittoKEYS library, so its name has to start with dittokeys-"
            ));
        }
        for (dependency, wanted) in &package.dependencies {
            let Some(found) = packages.iter().find(|other| other.name == *dependency) else {
                continue;
            };
            if *wanted == VersionReq::STAR || !wanted.matches(&found.version) {
                problems.push(format!(
                    "{name}: asks for {dependency} {wanted}, which is at {}",
                    found.version
                ));
            }
        }
    }
    problems
}

/// The crates of this repository that this one is built with, directly or not.
pub fn needed<'a>(package: &'a Package, packages: &'a [Package]) -> Vec<&'a Package> {
    let mut needed: Vec<&Package> = Vec::new();
    let mut left = vec![package];
    while let Some(package) = left.pop() {
        for (name, _) in &package.dependencies {
            if needed.iter().any(|known| known.name == *name) {
                continue;
            }
            if let Some(found) = packages.iter().find(|other| other.name == *name) {
                needed.push(found);
                left.push(found);
            }
        }
    }
    needed
}

/// Each crate after those it depends on.
pub fn order(mut left: Vec<Package>) -> Result<Vec<Package>, String> {
    let mut ordered: Vec<Package> = Vec::new();
    while !left.is_empty() {
        let ready = left
            .iter()
            .position(|package| {
                package
                    .dependencies
                    .iter()
                    .all(|(name, _)| left.iter().all(|other| other.name != *name))
            })
            .ok_or("the crates depend on each other in a circle")?;
        ordered.push(left.remove(ready));
    }
    Ok(ordered)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://example.com/keys";

    fn files(version: &str, code: &str) -> Files {
        let manifest =
            format!("[package]\nname = \"a\"\nversion = \"{version}\"\nrepository = \"{HOME}\"\n");
        Files::from([
            (MANIFEST.into(), manifest.into()),
            ("src/lib.rs".into(), code.into()),
        ])
    }

    fn package(name: &str, version: &str, code: &str, dependencies: &[(&str, &str)]) -> Package {
        Package {
            name: name.into(),
            version: version.parse().unwrap(),
            repository: HOME.into(),
            described: true,
            manifest: PathBuf::new(),
            dependencies: dependencies
                .iter()
                .map(|(n, v)| (n.to_string(), v.parse().unwrap()))
                .collect(),
            files: files(version, code),
        }
    }

    fn judge(version: &str, code: &str) -> Verdict {
        let there = Published {
            version: "0.1.0".parse().unwrap(),
            files: files("0.1.0", "old"),
        };
        verdict(&package("a", version, code, &[]), Some(&there))
    }

    #[test]
    fn only_a_changed_crate_with_a_new_version_is_published() {
        assert_eq!(
            verdict(&package("a", "0.1.0", "old", &[]), None),
            Verdict::New
        );
        assert_eq!(judge("0.1.0", "old"), Verdict::Unchanged);
        assert_eq!(
            judge("0.1.1", "new"),
            Verdict::Changed("0.1.0".parse().unwrap())
        );
        assert!(matches!(judge("0.1.0", "new"), Verdict::Problem(_)));
        assert!(matches!(judge("0.0.9", "new"), Verdict::Problem(_)));
        assert!(matches!(judge("0.1.1", "old"), Verdict::Problem(_)));
    }

    #[test]
    fn somebody_elses_crate_is_never_taken_for_ours() {
        let mut theirs = files("0.0.1", "old");
        theirs.insert(
            MANIFEST.into(),
            "repository = \"https://example.com/keys-of-others\"\n".into(),
        );
        let there = Published {
            version: "0.0.1".parse().unwrap(),
            files: theirs,
        };
        assert!(matches!(
            verdict(&package("a", "0.1.0", "new", &[]), Some(&there)),
            Verdict::Problem(_)
        ));
    }

    #[test]
    fn an_incompatible_dependency_has_to_be_asked_for() {
        let board = |wanted| {
            package(
                "board",
                "0.1.0",
                "",
                &[("core", wanted), ("elsewhere", "1")],
            )
        };
        assert!(problems(&[package("core", "0.1.4", "", &[]), board("0.1.0")]).is_empty());
        assert_eq!(
            problems(&[package("core", "0.2.0", "", &[]), board("0.1.0")]).len(),
            1
        );
    }

    #[test]
    fn a_crate_on_a_dittokeys_library_says_so() {
        let on_core = |name| [package(name, "0.1.0", "", &[("dittokeys-core", "0.1")])];
        assert_eq!(problems(&on_core("board")).len(), 1);
        assert!(problems(&on_core("dittokeys-board")).is_empty());
        assert!(problems(&[package("chip", "0.1.0", "", &[("rp2-matrix", "0.1")])]).is_empty());
    }

    #[test]
    fn dependencies_go_first() {
        let names = |packages| {
            order(packages).map(|all| all.into_iter().map(|p| p.name).collect::<Vec<_>>())
        };
        let board = || package("board", "0.1.0", "", &[("core", "0.1")]);
        assert_eq!(
            names(vec![board(), package("core", "0.1.0", "", &[])]).unwrap(),
            ["core", "board"]
        );
        assert!(
            names(vec![
                board(),
                package("core", "0.1.0", "", &[("board", "0.1")])
            ])
            .is_err()
        );
    }

    #[test]
    fn index_paths_are_those_of_cargo() {
        assert_eq!(index_path("abc"), "3/a/abc");
        assert_eq!(index_path("keyboard-core"), "ke/yb/keyboard-core");
    }
}
