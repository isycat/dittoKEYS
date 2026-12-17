use super::Result;
use std::{
    env, fs,
    path::Path,
    process::{Command, Stdio},
};

const CRATES: &[&str] = &[
    "keyboard-core",
    "keyboard-config",
    "is31fl3733",
    "usb2422",
    "samd51j18a",
    "drop-ctrl-v1",
    "isycat",
];
const OFFLINE: &str = r#"[net]
offline = true

[source.crates-io]
replace-with = "vendored"

[source.vendored]
directory = "vendor"
"#;

fn copy(source: &Path, out: &Path) -> Result<()> {
    let info = fs::symlink_metadata(source)?;
    if info.is_symlink() {
        return Err(format!("unexpected symbolic link {}", source.display()).into());
    }
    if info.is_dir() {
        fs::create_dir(out)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                || entry.path().extension().is_some_and(|ext| ext == "rs")
            {
                copy(&entry.path(), &out.join(entry.file_name()))?;
            }
        }
    } else if info.is_file() {
        fs::copy(source, out)?;
    } else {
        return Err(format!("unexpected input {}", source.display()).into());
    }
    Ok(())
}

fn workspace(manifest: &str) -> Result<String> {
    let profiles = &manifest[manifest
        .find("[profile.dev]")
        .ok_or("missing workspace profiles")?..];
    Ok(format!(
        "[workspace]\nresolver = \"3\"\nmembers = {CRATES:?}\n\n{profiles}"
    ))
}

// Cargo prunes packages unreachable from this firmware-only workspace. No
// registry package/version/checksum may be added while doing so.
fn check_lock(original: &str, pruned: &str) -> Result<()> {
    let records = |lock: &str| {
        lock.split("[[package]]")
            .skip(1)
            .map(|p| {
                p.lines()
                    .filter(|l| {
                        l.starts_with("name = ")
                            || l.starts_with("version = ")
                            || l.starts_with("source = ")
                            || l.starts_with("checksum = ")
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let after = records(pruned);
    if after.is_empty() || !after.is_subset(&records(original)) {
        return Err("guest resolution differs from the release lockfile".into());
    }
    Ok(())
}

fn cargo(dir: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .env("CARGO_NET_OFFLINE", "true")
        .status()?;
    if !status.success() {
        return Err(format!("cargo {args:?} failed ({status})").into());
    }
    Ok(())
}

/// Stage only the trusted release's firmware sources. Neither metadata nor
/// vendor compiles build scripts. Keep the packager's Cargo home out of the image.
pub(super) fn prepare(root: &Path, out: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if CRATES
        .iter()
        .any(|name| parent.starts_with(root.join(name)))
    {
        return Err("stage outside the firmware sources".into());
    }
    fs::create_dir(out)?;
    let out = out.canonicalize()?;
    let lock = fs::read_to_string(root.join("Cargo.lock"))?;
    fs::write(out.join("Cargo.lock"), &lock)?;
    fs::write(
        out.join("Cargo.toml"),
        workspace(&fs::read_to_string(root.join("Cargo.toml"))?)?,
    )?;
    for &name in CRATES {
        let src = root.join(name);
        let dst = out.join(name);
        fs::create_dir(&dst)?;
        for path in ["Cargo.toml", "src"] {
            copy(&src.join(path), &dst.join(path))?
        }
        for path in [
            "build.rs",
            "memory.x",
            "board.yaml",
            "features.yaml",
            "hardware_layout.yaml",
            "keymap.yaml",
        ] {
            if src.join(path).try_exists()? {
                copy(&src.join(path), &dst.join(path))?
            }
        }
    }
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(out.join("isycat/src/lib.rs"))?
        .write_all(super::compiler::TRACK.as_bytes())?;
    cargo(&out, &["metadata", "--offline", "--format-version", "1"])?;
    check_lock(&lock, &fs::read_to_string(out.join("Cargo.lock"))?)?;
    cargo(&out, &["vendor", "--frozen", "--versioned-dirs", "vendor"])?;
    fs::create_dir(out.join(".cargo"))?;
    fs::write(out.join(".cargo/config.toml"), OFFLINE)?;
    cargo(&out, &["metadata", "--frozen", "--format-version", "1"])?;
    println!(
        "Staged {} firmware crates in {}",
        CRATES.len(),
        out.display()
    );
    Ok(())
}

#[test]
fn pruning_cannot_change_registry_checksums() {
    let a = "[[package]]\nname = \"dep\"\nversion = \"1\"\nchecksum = \"123\"\n";
    let original = format!("{a}[[package]]\nname = \"other\"\nversion = \"2\"\n");
    check_lock(&original, a).unwrap();
    assert!(check_lock(&original, &a.replace("123", "124")).is_err());
    assert!(check_lock(&original, &a.replace("dep", "new")).is_err());
    assert!(check_lock(&original, "").is_err());
}
