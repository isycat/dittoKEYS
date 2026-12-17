//! Shared by the isolated guest and release qualification only. No path or
//! command-line argument is ever taken from an editor request.
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Instant, UNIX_EPOCH},
};

pub const TRACK: &str = "\nconst _: Option<&str> = option_env!(\"DITTOKEYS_EDIT\");\n";
const SOURCE: &str = "isycat/src/game_mode.rs";
const REVISION: &str = ".ditto-edit";

fn next_revision(dir: &Path) -> std::io::Result<u64> {
    let path = dir.join(REVISION);
    let id = fs::read_to_string(&path)?
        .parse::<u64>()
        .ok()
        .and_then(|id| id.checked_add(1))
        .ok_or_else(|| std::io::Error::other("invalid guest edit counter"))?;
    fs::write(path, id.to_string())?;
    Ok(id)
}

#[test]
fn revision_survives_restarts_and_rejects_missing_or_invalid_state() {
    let dir = std::env::temp_dir().join(format!("ditto-guest-edit-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join(REVISION);
    assert!(next_revision(&dir).is_err());
    fs::write(&path, "6").unwrap();
    assert_eq!(next_revision(&dir).unwrap(), 7);
    assert_eq!(next_revision(&dir).unwrap(), 8);
    for bad in ["", "-1", "18446744073709551615"] {
        fs::write(&path, bad).unwrap();
        assert!(next_revision(&dir).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), bad);
    }
    fs::remove_file(path).unwrap();
    fs::remove_dir(dir).unwrap();
}

pub fn compile(dir: &Path, cargo: &mut Command, via: bool) -> Result<Vec<u8>, String> {
    // ext2 and browser overlays can report equal or regressing timestamps.
    // Invalidate only the staged application through rustc's tracked env,
    // even after compiler errors or when switching between warm profiles.
    let id = next_revision(dir).map_err(|e| e.to_string())?;
    let mut child = cargo
        .current_dir(dir)
        .env("DITTOKEYS_EDIT", id.to_string())
        .args([
            "build",
            "--frozen",
            "--release",
            "--target",
            "thumbv7em-none-eabihf",
            "-p",
            "isycat",
            "--bin",
            "isycat",
            "--no-default-features",
            "--features",
            if via { "native,via" } else { "native" },
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut log = Vec::new();
    let mut stderr = child.stderr.take().unwrap();
    stderr
        .by_ref()
        .take(build_guest::LIMIT as u64)
        .read_to_end(&mut log)
        .map_err(|e| e.to_string())?;
    std::io::copy(&mut stderr, &mut std::io::sink()).map_err(|e| e.to_string())?;
    if !child.wait().map_err(|e| e.to_string())?.success() {
        return Err(String::from_utf8_lossy(&log).into_owned());
    }
    let elf = fs::read(dir.join("target/thumbv7em-none-eabihf/release/isycat"))
        .map_err(|e| e.to_string())?;
    firmware_image::drop_ctrl_v1::from_elf(&elf)
        .map(|i| i.bytes)
        .map_err(|e| e.to_string())
}

/// Run only on a fresh copy of the reviewed release workspace. Backdate
/// edits deliberately to catch a stale Cargo hit before packaging the image.
pub fn qualify(dir: &Path, mut command: impl FnMut() -> Command) -> std::io::Result<()> {
    use std::io::{Error, Write};
    let source = dir.join(SOURCE);
    let original = fs::read_to_string(&source)?;
    let edited = original.replacen("(0x3a, self.target)", "(0x3b, self.target)", 1);
    if original == edited || !fs::read_to_string(dir.join("isycat/src/lib.rs"))?.ends_with(TRACK) {
        return Err(Error::other("unexpected staged game mode or edit tracking"));
    }
    fs::File::create_new(dir.join(REVISION))?.write_all(b"0")?;
    let replace = |text: &str| {
        fs::write(&source, text)?;
        fs::File::options()
            .write(true)
            .open(&source)?
            .set_modified(UNIX_EPOCH)
    };
    let mut previous = None;
    for via in [false, true] {
        let mut build = |phase: &str| {
            let start = Instant::now();
            let image = compile(dir, &mut command(), via).map_err(Error::other)?;
            println!(
                "{} {phase}: {} application bytes in {:.3} s",
                if via { "combined" } else { "native" },
                image.len(),
                start.elapsed().as_secs_f64()
            );
            Ok::<_, Error>(image)
        };
        let baseline = build("initial")?;
        if previous.as_ref() == Some(&baseline) {
            return Err(Error::other("protocol switch reused the previous image"));
        }
        replace(&edited)?;
        let changed = build("edit");
        replace(&original)?;
        if changed? == baseline {
            return Err(Error::other("game mode edit returned stale firmware"));
        }
        if build("restore")? != baseline {
            return Err(Error::other("restored firmware did not match"));
        }
        previous = Some(baseline);
    }
    Ok(())
}
