//! Developer-only build matrix. The checkout and live devices are never modified.
#![forbid(unsafe_code)]
mod timing;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TARGET: &str = "thumbv7em-none-eabihf";
const MODES: [(&str, &str); 3] = [("native", "native"), ("via", "via"), ("both", "native,via")];
const ABANDONED_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

fn checked(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("failed ({status}) {command:?}").into());
    }
    Ok(())
}

fn copy_source(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(format!("unexpected symlink {}", from.display()).into());
        }
        if kind.is_dir() {
            if src.ends_with("isycat") && from.join("Cargo.toml").is_file() {
                continue;
            }
            if entry.file_name() != "target" {
                copy_source(&from, &to)?
            }
        } else if kind.is_file() {
            fs::copy(from, to)?;
        }
    }
    Ok(())
}

/// Delete a run's Cargo output, which is most of its size. The staged source,
/// images, definitions and timings stay for bundling and replays.
fn remove_builds(run: &Path) {
    let modes = MODES.iter().map(|(mode, _)| run.join(mode).join("cargo"));
    for dir in [run.join("tools"), run.join("cargo")]
        .into_iter()
        .chain(modes)
    {
        if dir.is_dir()
            && let Err(e) = fs::remove_dir_all(&dir)
        {
            eprintln!("could not delete {}: {e}", dir.display());
        }
    }
}

/// Clean up after runs that were killed before they could do it themselves.
/// Recent runs are left alone as they may still be building.
fn remove_abandoned_builds(base: &Path, now: Duration) -> Result<()> {
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let name = entry.file_name();
        let started = name
            .to_str()
            .and_then(|name| name.split_once('-'))
            .and_then(|(millis, _)| millis.parse().ok())
            .map(Duration::from_millis);
        if let Some(started) = started
            && entry.file_type()?.is_dir()
            && now.saturating_sub(started) > ABANDONED_AFTER
        {
            remove_builds(&entry.path());
        }
    }
    Ok(())
}

fn stage(root: &Path) -> Result<PathBuf> {
    let base = root.join("target/build-check");
    fs::create_dir_all(&base)?;
    remove_abandoned_builds(&base, SystemTime::now().duration_since(UNIX_EPOCH)?)?;
    let run = base.join(format!(
        "{}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        std::process::id()
    ));
    fs::create_dir(&run)?;
    let src = run.join("source");
    fs::create_dir(&src)?;
    for file in ["Cargo.toml", "Cargo.lock"] {
        fs::copy(root.join(file), src.join(file))?;
    }
    for krate in [
        "keyboard-core",
        "keyboard-config",
        "is31fl3733",
        "usb2422",
        "samd51j18a",
        "drop-ctrl-v1",
        "isycat",
        "firmware-image",
        "build-guest",
        "build-vm",
        "rp2",
        "configurator",
        "release-updates",
    ] {
        copy_source(&root.join(krate), &src.join(krate))?;
    }
    Ok(run)
}

fn cargo(src: &Path, target: &Path) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(src)
        .args(["build", "--offline", "--locked", "--target-dir"])
        .arg(target)
        .env_remove("RUSTC_WRAPPER")
        .env_remove("RUSTC_WORKSPACE_WRAPPER");
    command
}

fn build(src: &Path, target: &Path, features: &str, label: &str) -> Result<f64> {
    let mut command = cargo(src, target);
    command.args([
        "-p",
        "isycat",
        "--bin",
        "isycat",
        "--release",
        "--target",
        TARGET,
        "--no-default-features",
        "--features",
        features,
    ]);
    let start = Instant::now();
    checked(&mut command)?;
    let elapsed = start.elapsed().as_secs_f64();
    println!("{features} {label} {elapsed:.3}s");
    Ok(elapsed)
}

fn collect_via(dir: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        if e.file_type()?.is_dir() {
            collect_via(&e.path(), paths)?
        } else if e.file_name() == "via.json"
            && e.path()
                .components()
                .any(|c| c.as_os_str().to_string_lossy().starts_with("isycat"))
        {
            paths.push(e.path())
        }
    }
    Ok(())
}

fn save_definition(build_dir: &Path, out: &Path) -> Result<()> {
    let mut paths = Vec::new();
    collect_via(build_dir, &mut paths)?;
    let first = fs::read(paths.first().ok_or("missing generated VIA definition")?)?;
    if first.is_empty() {
        return Err("empty VIA definition".into());
    }
    for p in paths.iter().skip(1) {
        if fs::read(p)? != first {
            return Err("ambiguous generated VIA definitions".into());
        }
    }
    fs::write(out.join("via.json"), first)?;
    Ok(())
}

fn export(validator: &Path, elf: &Path, out: &Path) -> Result<Vec<u8>> {
    let bin = out.join("isycat.bin");
    let saved = out.join("isycat.elf");
    fs::copy(elf, &saved)?;
    checked(Command::new(validator).arg(&saved).arg(&bin))?;
    Ok(fs::read(bin)?)
}

fn matrix(run: &Path, cold_all: bool) -> Result<()> {
    let src = run.join("source");
    let tool = run.join("tools");
    checked(&mut cargo(&src.join("firmware-image"), &tool))?;
    let validator = tool
        .join("debug")
        .join(format!("firmware-image{}", env::consts::EXE_SUFFIX));
    let path = src.join("isycat/keymap.yaml");
    let original = fs::read_to_string(&path)?;
    let edited = original.replacen("[F24, A,", "[F23, A,", 1);
    if edited == original {
        return Err("expected v12 Caps binding in staged YAML".into());
    }
    let rust_path = src.join("isycat/src/game_mode.rs");
    let rust = fs::read_to_string(&rust_path)?;
    let changed = rust.replacen("(0x3a, self.target)", "(0x3b, self.target)", 1);
    if changed == rust {
        return Err("expected game mode F1 substitution in staged Rust source".into());
    }
    let mut timings = String::from(
        "mode,initial_cache,initial_s,keymap_edit_s,rust_edit_s,restore_s,binary_bytes\n",
    );
    for (mode, features) in MODES {
        let out = run.join(mode);
        fs::create_dir(&out)?;
        let target = if cold_all {
            out.join("cargo")
        } else {
            run.join("cargo")
        };
        let release = target.join(TARGET).join("release");
        let elf = release.join("isycat");
        let cache = if target.exists() { "shared" } else { "cold" };
        let initial = build(&src, &target, features, cache)?;
        let baseline = export(&validator, &elf, &out)?;
        if mode != "native" {
            save_definition(&release.join("build"), &out)?;
        }

        // Change a binding in the staged copy. An unchanged binary is a
        // failed test, even when Cargo reports a very fast elapsed time.
        fs::write(&path, &edited)?;
        let edit_time = build(&src, &target, features, "keymap edit")?;
        let edit = out.join("edit");
        fs::create_dir(&edit)?;
        let keymap_image = export(&validator, &elf, &edit)?;
        if keymap_image == baseline {
            return Err("keymap edit did not change firmware".into());
        }
        // Change just the user's Rust behavior, keeping the previous YAML
        // fixed so the cost of the source edit can be measured separately.
        fs::write(&rust_path, &changed)?;
        let rust_time = build(&src, &target, features, "Rust edit")?;
        let rust_edit = out.join("rust-edit");
        fs::create_dir(&rust_edit)?;
        if export(&validator, &elf, &rust_edit)? == keymap_image {
            return Err("Rust source edit did not change firmware".into());
        }
        fs::write(&rust_path, &rust)?;
        // The compiled v12 map and the reference saved VIA map differ at Esc.
        // Exercise both with the same compiler, linker and application checks.
        if mode == "both" {
            let saved = original.replacen("      esc: Bootloader", "", 1);
            if saved == original {
                return Err("expected Fn+Esc bootloader in staged keymap".into());
            }
            fs::write(&path, saved)?;
            build(&src, &target, features, "saved VIA layout")?;
            let variant = run.join("saved-via");
            fs::create_dir(&variant)?;
            if export(&validator, &elf, &variant)? == baseline {
                return Err("v12 Fn+Esc did not change firmware".into());
            }
        }
        fs::write(&path, &original)?;
        let restore_time = build(&src, &target, features, "restore")?;
        let restored = out.join("restore");
        fs::create_dir(&restored)?;
        if export(&validator, &elf, &restored)? != baseline {
            return Err("restored firmware did not match baseline".into());
        }
        timings.push_str(&format!(
            "{mode},{cache},{initial:.3},{edit_time:.3},{rust_time:.3},{restore_time:.3},{}\n",
            baseline.len()
        ));
        fs::write(run.join("timings.csv"), &timings)?;
    }
    println!("{timings}");
    Ok(())
}

fn replay(root: &Path, run: &Path, qmk: &Path, compare_remaps: bool) -> Result<()> {
    if !qmk.is_file() {
        return Err(format!("missing v12 reference {}", qmk.display()).into());
    }
    // A previous executable silently treats new scenario flags as the
    // baseline trace. Refresh the snapshot input before every replay.
    checked(
        Command::new(env!("CARGO"))
            .current_dir(root.join("emulator"))
            .args(["build", "--locked", "--offline", "--target-dir", "target"]),
    )?;
    let built = root
        .join("emulator/target/debug")
        .join(format!("ctrl-emulator{}", env::consts::EXE_SUFFIX));
    // Keep an identical emulator for every scenario and leave Cargo's
    // executable unlocked for concurrent Windows builds.
    let cache = root.join("target/build-check");
    fs::create_dir_all(&cache)?;
    let snapshot = cache.join(format!(
        "replay-{}-{}",
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
        std::process::id()
    ));
    fs::create_dir(&snapshot)?;
    let exe = snapshot.join(built.file_name().unwrap());
    fs::copy(built, &exe)?;
    let mut tasks = Vec::new();
    let mut play = |mode: &str, name: &str, compare: bool, flags: &[(&str, &str)]| -> Result<()> {
        let mut command = Command::new(&exe);
        command.arg(run.join(mode).join("isycat.elf"));
        if compare {
            command.arg(qmk);
        }
        // The emulator enables options by presence, including values like "0".
        for (key, _) in env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("CTRL_")
            {
                command.env_remove(key);
            }
        }
        command.envs(flags.iter().copied());
        tasks.push((format!("{mode} {name} {flags:?}"), command));
        Ok(())
    };
    for (mode, _) in MODES {
        play(mode, "baseline", true, &[("CTRL_EXPECT_PROTOCOL", mode)])?;
    }
    let export = qmk.with_file_name("drop_ctrl_v1_isycat.layout.json");
    for (mode, route) in [
        ("native", "native"),
        ("via", "via"),
        ("both", "both-native"),
        ("both", "both-via"),
    ] {
        let mut flags = vec![("CTRL_STORAGE", "shared"), ("CTRL_LIVE_LAYOUT", route)];
        if export.is_file() {
            flags.push((
                "CTRL_VIA_EXPORT",
                export.to_str().ok_or("invalid VIA export path")?,
            ));
        }
        play(mode, "saved layout", true, &flags)?;
    }
    play(
        "both",
        "extended",
        true,
        &[("CTRL_EXTENDED", "1"), ("CTRL_PORT_TWO", "1")],
    )?;
    play("both", "behavior", true, &[("CTRL_BEHAVIOR", "1")])?;
    play("both", "symbols", true, &[("CTRL_SYMBOLS", "1")])?;
    for (mode, _) in MODES {
        play(mode, "bootloader tap", true, &[("CTRL_BOOT_FACTORY", "1")])?;
        play(
            mode,
            "bootloader hold",
            true,
            &[("CTRL_BOOT_FACTORY_HOLD", "1")],
        )?;
        play(mode, "bootloader B", true, &[("CTRL_BOOT_B", "1")])?;
    }
    if run.join("saved-via/isycat.elf").is_file() {
        play(
            "saved-via",
            "bootloader hold",
            true,
            &[("CTRL_BOOT_HOLD", "1")],
        )?;
    }
    play("both", "matrix", true, &[("CTRL_MATRIX", "1")])?;
    play("both", "AltGr", true, &[("CTRL_ALTGR", "1")])?;
    play("both", "power", true, &[("CTRL_POWER", "1")])?;
    play(
        "both",
        "power on port two",
        true,
        &[("CTRL_POWER", "1"), ("CTRL_PORT_TWO", "1")],
    )?;
    play("both", "suspend", true, &[("CTRL_SUSPEND", "1")])?;
    play("both", "remote wake", false, &[("CTRL_REMOTE", "1")])?;
    play("both", "HID", false, &[("CTRL_HID", "1")])?;
    play(
        "both",
        "VIA macro reboot",
        false,
        &[("CTRL_STORAGE", "shared"), ("CTRL_VIA_MACRO", "1")],
    )?;
    play("both", "lighting", true, &[("CTRL_LIGHTING", "1")])?;
    for (from, to) in [("native", "via"), ("via", "native")] {
        let next = run.join(to).join("isycat.elf");
        let mut flags = vec![
            ("CTRL_STORAGE", "shared"),
            (
                "CTRL_REBOOT_ELF",
                next.to_str().ok_or("invalid reboot ELF path")?,
            ),
        ];
        if from == "via" {
            flags.push(("CTRL_VIA_SAVE", "1"));
        }
        play(from, "protocol switch", false, &flags)?;
    }
    for phase in ["0", "250", "500", "750"] {
        play(
            "both",
            "benchmark",
            true,
            &[
                ("CTRL_BENCH", "1"),
                ("CTRL_FRAME_US", phase),
                ("CTRL_COMPARE", "1"),
            ],
        )?;
        // The remap trace also checks intermediate F22 and modifier reports.
        // Keep the normal latency gate above independent of this longer trace.
        let mut flags = vec![
            ("CTRL_BENCH", "1"),
            ("CTRL_BENCH_REMAP", "1"),
            ("CTRL_FRAME_US", phase),
        ];
        if compare_remaps {
            flags.push(("CTRL_COMPARE", "1"));
        }
        for mode in ["both", "via"] {
            play(mode, "held navigation benchmark", true, &flags)?;
        }
    }
    play(
        "both",
        "traffic",
        false,
        &[("CTRL_BENCH", "1"), ("CTRL_TRAFFIC", "1")],
    )?;
    for mode in ["native", "both", "via"] {
        let mut flags = vec![("CTRL_STORAGE", "shared"), ("CTRL_DEFAULTS", "1")];
        if mode == "via" {
            flags.push(("CTRL_VIA_SAVE", "1"));
        }
        play(mode, "embedded defaults", false, &flags)?;
    }
    for layout in ["flash", "shared", "see"] {
        play("native", "reboot", false, &[("CTRL_STORAGE", layout)])?;
        play(
            "via",
            "reboot",
            false,
            &[("CTRL_STORAGE", layout), ("CTRL_VIA_SAVE", "1")],
        )?;
    }
    for (name, mut flags) in [
        (
            "page programming",
            vec![("CTRL_STORAGE", "shared"), ("CTRL_NVM_PAGE_US", "500")],
        ),
        (
            "journal rollover",
            vec![
                ("CTRL_STORAGE", "shared"),
                ("CTRL_NVM_PAGE_US", "500"),
                ("CTRL_NVM_ERASE_US", "12000"),
            ],
        ),
        (
            "buffered EEPROM",
            vec![
                ("CTRL_STORAGE", "see"),
                ("CTRL_NVM_WORD_US", "8"),
                ("CTRL_NVM_FLUSH_US", "1500"),
            ],
        ),
    ] {
        play("native", name, false, &flags)?;
        flags.push(("CTRL_VIA_SAVE", "1"));
        play("via", name, false, &flags)?;
    }
    play(
        "both",
        "repeated navigation",
        true,
        &[("CTRL_NAVIGATION", "1")],
    )?;
    play(
        "both",
        "navigation recovery",
        true,
        &[("CTRL_NAV_RECOVERY", "1")],
    )?;
    play("both", "held modifiers", true, &[("CTRL_HELD", "1")])?;
    play("both", "text overlap", true, &[("CTRL_TEXT_OVERLAP", "1")])?;
    play("both", "text release", true, &[("CTRL_TEXT_RELEASE", "1")])?;
    for (name, flag) in [
        ("March watchdog Esc tap", "CTRL_BOOT_FACTORY"),
        ("March watchdog Esc hold", "CTRL_BOOT_FACTORY_HOLD"),
        ("March watchdog B", "CTRL_BOOT_B"),
    ] {
        play("both", name, true, &[(flag, "1"), ("CTRL_BOOT_MARCH", "1")])?;
    }
    // Independent emulator processes share only read-only inputs. Bound the
    // worker count and keep each trace together, even on assertion failures.
    let workers = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(6);
    let queue = std::sync::Mutex::new(tasks.into_iter().enumerate());
    let failed = std::sync::atomic::AtomicBool::new(false);
    println!("Replay logs in {}", snapshot.display());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let Some((index, (label, mut command))) = queue.lock().unwrap().next() else {
                        break;
                    };
                    let log = snapshot.join(format!("{index:02}.log"));
                    let result = (|| -> std::io::Result<bool> {
                        let output = command.output()?;
                        let trace = [output.stdout, output.stderr].concat();
                        fs::write(&log, &trace)?;
                        println!("Emulating {label}\n{}", String::from_utf8_lossy(&trace));
                        Ok(output.status.success())
                    })();
                    if !matches!(result, Ok(true)) {
                        eprintln!("Failed {label} ({result:?}), see {}", log.display());
                        failed.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        }
    });
    if failed.into_inner() {
        return Err("one or more ARM replays failed".into());
    }
    Ok(())
}

fn run() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut cold_all = false;
    let mut emulate = false;
    let mut compare_remaps = false;
    let mut existing = None;
    let mut qmk = root.join("../keyboard-firmware/isycat/massdrop_ctrl_isycat_v12_emdash.bin");
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str().ok_or("invalid option")? {
            "--cold-all" => cold_all = true,
            "--check-times" => {
                let path = PathBuf::from(args.next().ok_or("expected timings.csv")?);
                let mut limit = || -> Result<u32> {
                    Ok(args
                        .next()
                        .ok_or("expected time limit in seconds")?
                        .to_str()
                        .ok_or("invalid limit")?
                        .parse()?)
                };
                let (cold, warm) = (limit()?, limit()?);
                if args.next().is_some() || emulate || cold_all {
                    return Err("use --check-times separately".into());
                }
                return timing::check(&fs::read_to_string(path)?, cold, warm);
            }
            "--emulate" => emulate = true,
            "--compare-remaps" => {
                emulate = true;
                compare_remaps = true;
            }
            "--reference" => {
                qmk = PathBuf::from(args.next().ok_or("expected v12 path")?);
                emulate = true;
            }
            "--replay" => {
                existing = Some(PathBuf::from(
                    args.next().ok_or("expected build directory")?,
                ));
                emulate = true;
            }
            "--help" | "-h" => {
                println!(
                    "build-check [--cold-all] [--emulate] [--compare-remaps] [--reference v12.bin] [--replay existing-run]\nbuild-check --check-times timings.csv cold_seconds warm_seconds"
                );
                return Ok(());
            }
            _ => return Err(format!("unknown option {arg:?}").into()),
        }
    }
    let run = if let Some(existing) = existing {
        if cold_all {
            return Err("--cold-all and --replay are mutually exclusive".into());
        }
        existing
    } else {
        let run = stage(root)?;
        println!("Staged workspace and artifacts in {}", run.display());
        let result = matrix(&run, cold_all);
        remove_builds(&run);
        result?;
        run
    };
    if emulate {
        replay(root, &run, &qmk, compare_remaps)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    if let Err(e) = run() {
        eprintln!("build-check: {e}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_run(base: &Path, name: &str) -> PathBuf {
        let run = base.join(name);
        for dir in [
            "tools/debug",
            "cargo/release",
            "both/cargo/release",
            "source",
        ] {
            fs::create_dir_all(run.join(dir)).unwrap();
            fs::write(run.join(dir).join("file"), "x").unwrap();
        }
        fs::write(run.join("both/isycat.elf"), "elf").unwrap();
        fs::write(run.join("timings.csv"), "csv").unwrap();
        run
    }

    fn has_builds(run: &Path) -> bool {
        ["tools", "cargo", "both/cargo"]
            .iter()
            .any(|dir| run.join(dir).exists())
    }

    #[test]
    fn only_old_runs_lose_their_builds_and_all_keep_their_artifacts() {
        let base = env::temp_dir().join(format!("build-check-test-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let day = ABANDONED_AFTER.as_millis();
        let old = fake_run(&base, "1000-1");
        let recent = fake_run(&base, &format!("{}-2", day + 1000));
        let replay = fake_run(&base, "replay-1000-3");
        let now = ABANDONED_AFTER + Duration::from_secs(2);

        remove_abandoned_builds(&base, now).unwrap();
        assert!(!has_builds(&old));
        assert!(has_builds(&recent) && has_builds(&replay));

        remove_builds(&recent);
        assert!(!has_builds(&recent));
        for run in [&old, &recent] {
            for kept in ["source/file", "both/isycat.elf", "timings.csv"] {
                assert!(run.join(kept).is_file(), "{kept}");
            }
        }
        fs::remove_dir_all(&base).unwrap();
    }
}
