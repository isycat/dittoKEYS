//! Optional full desktop package. The only process started here is QEMU
//! from an explicitly trusted release kit, using the app's VM launcher.
use super::{EXE, Result, verify};
use build_vm::{Backend, Vm};
use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    time::{Duration, Instant},
};

const GAME: &str = include_str!("../../isycat/src/game_mode.rs");

fn regular(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(format!("Reparse point in release kit: {}", path.display()).into());
        }
    }
    if !m.is_file() && !m.is_dir() {
        return Err(format!("Unexpected release asset: {}", path.display()).into());
    }
    Ok(m)
}

fn present(gui: &[u8], data: &[u8]) -> bool {
    if data.is_empty() || data.len() > gui.len() {
        return false;
    }
    gui[..=gui.len() - data.len()]
        .iter()
        .enumerate()
        .any(|(i, &first)| first == data[0] && gui[i..].starts_with(data))
}

pub(super) fn verify_gui(path: &Path) -> Result<()> {
    if !regular(path)?.is_file() {
        return Err("Missing Windows executable".into());
    }
    let gui = fs::read(path)?;
    verify(&gui)?;
    if !present(&gui, GAME.as_bytes()) {
        return Err("The editor source differs from the release checkout. Rebuild the GUI.".into());
    }
    println!(
        "Verified GUI imports and bundled game mode source ({} bytes)",
        gui.len()
    );
    if let Some(bundle) = env::var_os("DITTOKEYS_BUNDLE") {
        for name in [
            "native/isycat.bin",
            "via/isycat.bin",
            "both/isycat.bin",
            "both/via.json",
        ] {
            let bytes = fs::read(Path::new(&bundle).join(name))?;
            if bytes.is_empty()
                || gui
                    .windows(bytes.len())
                    .filter(|w| *w == bytes)
                    .take(2)
                    .count()
                    != 1
            {
                return Err(format!("Expected one exact copy of {name} in the GUI").into());
            }
            println!("Verified embedded {name} ({} bytes)", bytes.len());
        }
    }
    Ok(())
}

fn emulator() -> Result<&'static str> {
    match env::consts::ARCH {
        "x86_64" => Ok("qemu-system-x86_64.exe"),
        "aarch64" => Ok("qemu-system-aarch64.exe"),
        _ => Err("Unsupported QEMU architecture".into()),
    }
}

fn inspect(dir: &Path) -> Result<()> {
    if !regular(dir)?.is_dir() {
        return Err("Expected a VM kit directory".into());
    }
    for name in [emulator()?, "kernel", "root.raw"] {
        let m = regular(&dir.join(name)).map_err(|e| format!("Invalid VM asset {name}: {e}"))?;
        if !m.is_file() || m.len() == 0 {
            return Err(format!("Expected nonempty {name}").into());
        }
    }
    let data = dir.join("firmware");
    if !regular(&data)?.is_dir() || fs::read_dir(data)?.next().transpose()?.is_none() {
        return Err("QEMU firmware data is missing".into());
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<()> {
    let m = regular(from)?;
    if !m.is_file() {
        return Err("Expected a regular release file".into());
    }
    let input = fs::File::open(from)?;
    let mut output = fs::File::create_new(to)?;
    if io::copy(&mut input.take(m.len().saturating_add(1)), &mut output)? != m.len() {
        return Err("Release file changed while being copied".into());
    }
    output.flush()?;
    output.sync_all()?;
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let path = entry.path();
        let dest = to.join(entry.file_name());
        if regular(&path)?.is_dir() {
            copy_tree(&path, &dest)?;
        } else {
            copy_file(&path, &dest)?;
        }
    }
    Ok(())
}

fn edit() -> Result<String> {
    let edited = GAME.replacen("(0x3a, self.target)", "(0x3b, self.target)", 1);
    if edited == GAME {
        return Err("The release source no longer matches the qualification edit".into());
    }
    Ok(edited)
}

fn check_builds(dir: &Path) -> Result<()> {
    const START: Duration = Duration::from_secs(30);
    let start = Instant::now();
    let vm = Vm::launch(dir, START)?;
    let backend = vm.backend();
    let first = qualify(vm, start)?;
    if backend != Backend::Tcg {
        let start = Instant::now();
        let fallback = qualify(Vm::launch_software(dir, START)?, start)?;
        if first != fallback {
            return Err("Guest firmware differs between accelerated and software builds".into());
        }
    }
    Ok(())
}

fn qualify(mut vm: Vm, start: Instant) -> Result<Vec<Vec<u8>>> {
    println!(
        "{} startup {:.3} s (resumed: {})",
        vm.backend().name(),
        start.elapsed().as_secs_f64(),
        vm.resumed()
    );
    let edited = edit()?;
    let mut images = Vec::new();
    for via in [false, true] {
        let mut build = |phase: &str, source: &str| -> Result<Vec<u8>> {
            let request = build_guest::request(source, via)?;
            let start = Instant::now();
            let response = vm.exchange(&request, Duration::from_secs(60))?;
            let image = build_guest::verify(&response)?;
            println!(
                "{} {phase} {:.3} s, {} application bytes",
                if via { "combined" } else { "native" },
                start.elapsed().as_secs_f64(),
                image.len()
            );
            Ok(image)
        };
        let baseline = build("initial", GAME)?;
        if images.first() == Some(&baseline) {
            return Err("Guest returned identical firmware after a protocol change".into());
        }
        let change = build("edit", &edited)?;
        if baseline == change || baseline != build("restore", GAME)? {
            return Err("Guest failed to apply or restore a source edit".into());
        }
        images.extend([baseline, change]);
    }
    vm.shutdown();
    Ok(images)
}

pub(super) fn package(root: &Path, runtime: &Path) -> Result<()> {
    let dist = root.join("dist");
    let gui = dist.join("windows").join(EXE);
    let dest = dist.join("windows-compiler");
    if dest.try_exists()? {
        return Err(
            "Move the previous dist/windows-compiler package before creating another.".into(),
        );
    }
    inspect(runtime)?;
    regular(&dist)?;
    regular(&dist.join("windows"))?;
    verify_gui(&gui)?;
    let target = root.join("target");
    regular(&target)?;
    if target.canonicalize()?.starts_with(runtime.canonicalize()?) {
        return Err("The runtime directory must not contain the staging directory".into());
    }
    let staging = target.join(format!("windows-compiler-{}", std::process::id()));
    fs::create_dir(&staging)?;
    println!("Staging {}", staging.display());
    let vm = staging.join("build-vm");
    copy_tree(runtime, &vm)?;
    copy_file(&gui, &staging.join(EXE))?;
    inspect(&vm)?;
    verify_gui(&staging.join(EXE))?;
    check_builds(&vm)?;
    // Keep an incomplete kit outside dist on every error.
    fs::rename(staging, &dest)?;
    println!("Packaged {}", dest.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> Result<std::path::PathBuf> {
        let parent = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
        fs::create_dir_all(&parent)?;
        let dir = parent.join(format!("{name}-{}", std::process::id()));
        fs::create_dir(&dir)?;
        Ok(dir)
    }

    #[test]
    fn incomplete_runtime_cannot_start_or_publish() -> Result<()> {
        let root = scratch("missing-runtime")?;
        let error = package(&root, &root).unwrap_err();
        assert!(error.to_string().contains(emulator()?));
        assert!(!root.join("dist").exists());
        fs::remove_dir(root)?;
        Ok(())
    }

    #[test]
    fn release_copy_is_exact_and_never_replaces_files() -> Result<()> {
        let root = scratch("release-copy")?;
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let to = root.join("copy");
        copy_tree(&from, &to)?;
        assert!(copy_tree(&from, &to).is_err());
        assert!(copy_file(&from.join("main.rs"), &to.join("compiler.rs")).is_err());
        for file in fs::read_dir(&to)? {
            let file = file?;
            assert_eq!(
                fs::read(from.join(file.file_name()))?,
                fs::read(file.path())?
            );
            fs::remove_file(file.path())?;
        }
        fs::remove_dir(to)?;
        fs::remove_dir(root)?;
        Ok(())
    }

    #[test]
    fn qualification_edit_is_valid_for_both_profiles() -> Result<()> {
        let edited = edit()?;
        assert!(!present(GAME.as_bytes(), edited.as_bytes()));
        for via in [false, true] {
            let request = build_guest::request(&edited, via)?;
            assert_eq!(build_guest::parse(&request)?, (edited.as_str(), via));
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires dist/windows/dittoKEYS.exe and DITTOKEYS_BUNDLE"]
    fn packaged_gui_and_firmware() -> Result<()> {
        env::var_os("DITTOKEYS_BUNDLE").ok_or("missing bundle")?;
        let gui = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("dist/windows")
            .join(EXE);
        verify_gui(&gui)?;
        let mut bytes = fs::read(gui)?;
        let pe = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
        bytes[pe + 4..pe + 6].fill(0);
        assert!(verify(&bytes).is_err());
        Ok(())
    }
}
