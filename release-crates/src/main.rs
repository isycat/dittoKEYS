//! Publishes the firmware crates that changed since their last version on crates.io, and no others (README.md).

mod plan;

use plan::{Files, Package, Published, Verdict};
use semver::{Version, VersionReq};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    thread,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// crates.io takes five new crates at once and then one every ten minutes.
const LIMIT_WAIT: Duration = Duration::from_secs(10 * 60 + 15);
const LIMIT_TRIES: usize = 4;

fn main() -> ExitCode {
    let publish = match env::args().nth(1).as_deref() {
        Some("check") => false,
        Some("publish") => true,
        _ => {
            eprintln!("Usage: release-crates check|publish");
            return ExitCode::FAILURE;
        }
    };
    match run(publish) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(publish: bool) -> Result<()> {
    let packages = plan::order(packages()?)?;
    let mut problems = plan::problems(&packages);
    let mut changed = Vec::new();
    for package in &packages {
        let verdict = plan::verdict(package, published(&package.name)?.as_ref());
        println!("{} {}: {verdict}", package.name, package.version);
        match verdict {
            Verdict::New | Verdict::Changed(_) => changed.push(package),
            Verdict::Unchanged => {}
            Verdict::Problem(problem) => problems.push(format!("{}: {problem}", package.name)),
        }
    }
    // Nothing is published unless everything can be.
    if !problems.is_empty() {
        return Err(problems.join("\n").into());
    }
    if !publish {
        for package in &changed {
            build(package, &packages)?;
        }
    } else {
        for package in &changed {
            upload(package)?;
        }
        println!("Published {} of {} crates", changed.len(), packages.len());
    }
    Ok(())
}

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.output()?;
    if !output.status.success() {
        return Err(format!("{command:?}: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    Ok(output.stdout)
}

fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    // Not beside each crate.
    command.env(
        "CARGO_TARGET_DIR",
        Path::new(env!("CARGO_MANIFEST_DIR")).join("target/packages"),
    );
    command
}

/// Every crate of this repository that may be published: those without `publish = false`, outside docs.
fn packages() -> Result<Vec<Package>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let manifests = output(
        Command::new("git")
            .current_dir(&root)
            .args(["ls-files", "*Cargo.toml"]),
    )?;
    let mut packages = BTreeMap::new();
    for manifest in String::from_utf8(manifests)?.lines() {
        if manifest.starts_with("docs/") {
            continue;
        }
        let metadata = output(
            cargo()
                .args([
                    "metadata",
                    "--no-deps",
                    "--format-version",
                    "1",
                    "--manifest-path",
                ])
                .arg(root.join(manifest)),
        )?;
        let metadata: Value = serde_json::from_slice(&metadata)?;
        for package in metadata["packages"].as_array().into_iter().flatten() {
            if package["publish"].is_null() {
                let path = text(&package["manifest_path"]);
                if !packages.contains_key(&path) {
                    packages.insert(path.clone(), read(package, path.into())?);
                }
            }
        }
    }
    Ok(packages.into_values().collect())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn read(package: &Value, manifest: PathBuf) -> Result<Package> {
    let directory = manifest.parent().ok_or("no directory")?;
    let list = output(
        cargo()
            .args(["package", "--list", "--allow-dirty", "--manifest-path"])
            .arg(&manifest),
    )?;
    let mut files = Files::new();
    for name in String::from_utf8(list)?.lines() {
        let name = name.replace('\\', "/");
        if plan::generated(&name) {
            continue;
        }
        let source = if name == plan::MANIFEST {
            "Cargo.toml"
        } else {
            &name
        };
        files.insert(name.clone(), fs::read(directory.join(source))?);
    }
    let mut dependencies = Vec::new();
    for dependency in package["dependencies"].as_array().into_iter().flatten() {
        dependencies.push((
            text(&dependency["name"]),
            VersionReq::parse(&text(&dependency["req"]))?,
        ));
    }
    Ok(Package {
        name: text(&package["name"]),
        version: Version::parse(&text(&package["version"]))?,
        repository: text(&package["repository"]),
        described: ["description", "license"]
            .iter()
            .all(|field| !text(&package[field]).is_empty()),
        manifest,
        dependencies,
        files,
    })
}

/// The newest version on crates.io, or none if the name is free.
fn published(name: &str) -> Result<Option<Published>> {
    let directory = env::temp_dir().join(format!("release-crates-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir(&directory)?;
    let result = download(name, &directory);
    fs::remove_dir_all(&directory)?;
    result
}

fn download(name: &str, directory: &Path) -> Result<Option<Published>> {
    let file = directory.join("file");
    if !fetch(
        &format!("https://index.crates.io/{}", plan::index_path(name)),
        &file,
    )? {
        return Ok(None);
    }
    let mut newest: Option<Version> = None;
    for line in fs::read_to_string(&file)?.lines() {
        let version = Version::parse(&text(&serde_json::from_str::<Value>(line)?["vers"]))?;
        newest = newest.max(Some(version));
    }
    let Some(version) = newest else {
        return Ok(None);
    };
    let stem = format!("{name}-{version}");
    if !fetch(
        &format!("https://static.crates.io/crates/{name}/{stem}.crate"),
        &file,
    )? {
        return Err(format!("crates.io lists {stem} but does not have it").into());
    }
    output(
        Command::new("tar")
            .current_dir(directory)
            .args(["-xzf", "file"]),
    )?;
    let root = directory.join(stem);
    let mut files = Files::new();
    collect(&root, &root, &mut files)?;
    Ok(Some(Published { version, files }))
}

/// False if there is no such file. Any other failure is an error, so that no outage reads as a free name.
fn fetch(url: &str, file: &Path) -> Result<bool> {
    let status = output(
        Command::new("curl")
            .args([
                "-sS",
                "--retry",
                "3",
                "--max-time",
                "60",
                "-w",
                "%{http_code}",
                "-o",
            ])
            .arg(file)
            .arg(url),
    )?;
    match status.as_slice() {
        b"200" => Ok(true),
        b"404" => Ok(false),
        other => Err(format!("{url} answered {}", String::from_utf8_lossy(other)).into()),
    }
}

fn collect(root: &Path, directory: &Path, files: &mut Files) -> Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect(root, &path, files)?;
        } else if entry.file_type()?.is_file() {
            let name = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            if !plan::generated(&name) {
                files.insert(name, fs::read(&path)?);
            }
        }
    }
    Ok(())
}

/// Builds the crate from its package, as people will get it, with this repository's version of the crates it needs.
fn build(package: &Package, packages: &[Package]) -> Result<()> {
    println!("Building {} from its package", package.name);
    let mut command = cargo();
    command
        .args(["package", "--quiet", "--allow-dirty", "--manifest-path"])
        .arg(&package.manifest);
    for needed in plan::needed(package, packages) {
        let directory = needed.manifest.parent().ok_or("no directory")?;
        let directory = Value::from(directory.to_string_lossy());
        command.args([
            "--config",
            &format!("patch.crates-io.{}.path={directory}", needed.name),
        ]);
    }
    output(&mut command).map(drop)
}

/// Uploads the crate and waits until the next one can depend on it. `check` has built it, where no build script could
/// read the token.
fn upload(package: &Package) -> Result<()> {
    for attempt in 1.. {
        println!("Publishing {} {}", package.name, package.version);
        let result = cargo()
            .args(["publish", "--no-verify", "--manifest-path"])
            .arg(&package.manifest)
            .output()?;
        let log = String::from_utf8_lossy(&result.stderr);
        eprint!("{log}");
        if result.status.success() {
            break;
        }
        if attempt == LIMIT_TRIES || !log.contains("429") {
            return Err(format!("{} was not published", package.name).into());
        }
        println!("crates.io takes no more new crates for ten minutes");
        thread::sleep(LIMIT_WAIT);
    }
    Ok(())
}
