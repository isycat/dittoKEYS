use super::Result;
use std::{fs, io::Read, path::Path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Target {
    DesktopX86,
    DesktopArm,
    Web,
}
impl Target {
    pub(super) fn parse(name: &str) -> Result<Self> {
        match name {
            "desktop-x86_64" => Ok(Self::DesktopX86),
            "desktop-aarch64" => Ok(Self::DesktopArm),
            "web-i686" => Ok(Self::Web),
            _ => Err("unknown guest architecture".into()),
        }
    }
    pub(super) fn triple(self) -> &'static str {
        match self {
            Self::DesktopX86 => "x86_64-unknown-linux-gnu",
            Self::DesktopArm => "aarch64-unknown-linux-gnu",
            Self::Web => "i686-unknown-linux-gnu",
        }
    }
    pub(super) fn check_elf(self, header: &[u8; 20]) -> Result<()> {
        let (class, machine) = match self {
            Self::DesktopX86 => (2, 62),
            Self::DesktopArm => (2, 183),
            Self::Web => (1, 3),
        };
        if &header[..4] != b"\x7fELF"
            || header[4] != class
            || header[5..7] != [1, 1]
            || !matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
            || u16::from_le_bytes([header[18], header[19]]) != machine
        {
            return Err("wrong Linux executable architecture".into());
        }
        Ok(())
    }
    fn check_path(self, path: &Path) -> Result<()> {
        let valid = if self == Self::Web {
            path.extension().is_some_and(|ext| ext == "ext2")
                && path.file_stem().and_then(|s| s.to_str()).is_some_and(|s| {
                    !s.is_empty()
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                })
        } else {
            path.file_name().is_some_and(|name| name == "root.raw")
        };
        if !valid {
            return Err(
                "expected root.raw or a versioned browser name such as ditto-v1.ext2".into(),
            );
        }
        Ok(())
    }
}

pub(super) fn inspect(root: &Path, target: Target, warm: bool) -> Result<()> {
    let contained = |name: &str| -> Result<_> {
        let path = root
            .join(name)
            .canonicalize()
            .map_err(|e| format!("{name} {e}"))?;
        if !path.starts_with(root) {
            return Err(format!("asset escapes root: {name}").into());
        }
        Ok(path)
    };
    for path in [
        "usr/bin/ditto-build",
        "opt/rust/bin/cargo",
        "opt/rust/bin/rustc",
        "opt/rust/lib/rustlib/HOST/bin/rust-lld",
        "sbin/init",
    ] {
        if path == "sbin/init" && target == Target::Web {
            continue;
        }
        let path = path.replace("HOST", target.triple());
        let mut header = [0; 20];
        fs::File::open(contained(&path)?)?.read_exact(&mut header)?;
        target
            .check_elf(&header)
            .map_err(|e| format!("{path} {e}"))?;
    }
    for name in [
        "work",
        "work/cargo",
        "work/dittoKEYS/vendor",
        "opt/rust/lib/rustlib/thumbv7em-none-eabihf/lib",
        "tmp",
        "proc",
        "sys",
        "dev",
        "run",
        "input",
        "output",
    ] {
        if matches!(name, "input" | "output") && target != Target::Web {
            continue;
        }
        if !contained(name)?.is_dir() {
            return Err(format!("missing directory {name}").into());
        }
    }
    for name in [
        "work/dittoKEYS/isycat/src/game_mode.rs",
        "work/dittoKEYS/Cargo.lock",
        "work/dittoKEYS/.cargo/config.toml",
    ] {
        if !contained(name)?.is_file() {
            return Err(format!("missing file {name}").into());
        }
    }
    if !fs::read_to_string(contained("work/dittoKEYS/isycat/src/lib.rs")?)?
        .ends_with(super::compiler::TRACK)
    {
        return Err("guest workspace lacks source edit tracking, run stage again".into());
    }
    let thumb = contained("opt/rust/lib/rustlib/thumbv7em-none-eabihf/lib")?;
    if !fs::read_dir(thumb)?.filter_map(|e| e.ok()).any(|entry| {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        s.starts_with("libcore-") && s.ends_with(".rlib")
    }) {
        return Err("missing thumbv7em-none-eabihf libcore".into());
    }
    for name in ["usr/bin/cc", "usr/bin/ld"] {
        if !fs::symlink_metadata(root.join(name))?.file_type().is_file()
            && !fs::symlink_metadata(root.join(name))?.is_symlink()
        {
            return Err(format!("missing guest linker tool {name}").into());
        }
    }
    if !warm {
        return Ok(());
    }
    if fs::read_to_string(contained("work/.ditto-prepared")?)?
        != build_guest::prepared_marker(target.triple())
    {
        return Err("wrong warm build architecture or compiler protocol".into());
    }
    if fs::read_to_string(contained("work/dittoKEYS/.ditto-edit")?)? != "6" {
        return Err("expected six release builds and no user requests".into());
    }
    for name in [
        "work/cargo/credentials.toml",
        "work/cargo/credentials",
        "work/.ssh",
        "root/.ssh",
        "work/.git-credentials",
    ] {
        if root.join(name).try_exists()? {
            return Err(format!("unexpected private data {name}").into());
        }
    }
    let elf = fs::read(contained(
        "work/dittoKEYS/target/thumbv7em-none-eabihf/release/isycat",
    )?)?;
    firmware_image::drop_ctrl_v1::from_elf(&elf)?;
    Ok(())
}

// Count blocks per file, reserving extra metadata and free space for the
// browser's persistent upper layer. Reject live devices and mounted roots.
fn usage(dir: &Path) -> Result<(u64, u64)> {
    let (mut blocks, mut nodes) = (1, 1);
    for item in fs::read_dir(dir)? {
        let item = item?;
        let kind = item.file_type()?;
        if kind.is_dir() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if item.metadata()?.dev() != fs::metadata(dir)?.dev() {
                    return Err("unexpected mounted filesystem".into());
                }
            }
            let (n, i) = usage(&item.path())?;
            blocks += n;
            nodes += i;
        } else if kind.is_symlink() || kind.is_file() {
            blocks += item.metadata()?.len().div_ceil(4096);
            nodes += 1;
        } else {
            return Err(format!("unexpected special file {}", item.path().display()).into());
        }
    }
    Ok((blocks, nodes))
}

fn size(target: Target, blocks: u64, nodes: u64) -> Result<(u64, u64)> {
    let inodes = (nodes + 8192).next_multiple_of(1024);
    let count = (blocks + inodes.div_ceil(16) + blocks / 10 + 16384).next_multiple_of(1024);
    if target == Target::Web && count * 4096 > 2_000_000_000 {
        return Err("CheerpX image exceeds the 2 GB limit".into());
    }
    Ok((count, inodes))
}

pub(super) fn pack(kind: &str, root: &Path, path: &Path) -> Result<()> {
    let target = Target::parse(kind)?;
    target.check_path(path)?;
    let root = root.canonicalize()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&root) || root.parent().is_none() {
        return Err("use a separate offline root tree and output directory".into());
    }
    inspect(&root, target, true)?;
    let (blocks, nodes) = usage(&root)?;
    let (count, inodes) = size(target, blocks, nodes)?;
    let output = parent.join(path.file_name().unwrap());
    make(&root, &output, count, inodes)
}

#[cfg(not(target_os = "linux"))]
fn make(_: &Path, _: &Path, _: u64, _: u64) -> Result<()> {
    Err("ext2 packing requires a Linux release builder".into())
}

#[cfg(target_os = "linux")]
fn make(root: &Path, output: &Path, blocks: u64, inodes: u64) -> Result<()> {
    use std::{
        os::unix::fs::MetadataExt,
        process::{Command, Stdio},
    };
    let epoch = std::env::var("SOURCE_DATE_EPOCH")?.parse::<u32>()?;
    if epoch == 0 {
        return Err("use a nonzero release timestamp".into());
    }
    for path in [
        "work",
        "work/dittoKEYS",
        "work/dittoKEYS/target",
        "work/dittoKEYS/.ditto-edit",
        "work/dittoKEYS/isycat/src/game_mode.rs",
    ] {
        let metadata = fs::metadata(root.join(path))?;
        if metadata.uid() != 1000 || metadata.gid() != 1000 || metadata.mode() & 0o200 == 0 {
            return Err(format!("{path} must be writable by 1000:1000").into());
        }
    }
    for path in ["dev", "proc", "sys", "run", "tmp"] {
        if fs::read_dir(root.join(path))?.next().is_some() {
            return Err(format!("expected empty mount point {path}").into());
        }
    }
    fs::File::create_new(output)?.set_len(blocks * 4096)?;
    // GNU tar controls traversal and timestamps. Preserve Linux executable
    // bits, ownership and symlinks, with no privileged mount or host chroot.
    let mut tar = Command::new("/usr/bin/tar")
        .env_clear()
        .env("LC_ALL", "C")
        .args([
            "--sort=name",
            "--format=gnu",
            "--numeric-owner",
            "--one-file-system",
        ])
        .arg(format!("--mtime=@{epoch}"))
        .arg("-C")
        .arg(root)
        .args(["-cf", "-", "."])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let archive = tar.stdout.take().unwrap();
    let packed = Command::new("/usr/sbin/mke2fs")
        .env_clear()
        .env("E2FSPROGS_FAKE_TIME", epoch.to_string())
        .args([
            "-t",
            "ext2",
            "-b",
            "4096",
            "-I",
            "256",
            "-m",
            "0",
            "-L",
            "ditto-build",
            "-U",
            "5349481d-1e4b-499a-b639-b5399492f947",
            "-E",
            "lazy_itable_init=0,hash_seed=92589ad9-5b13-46a4-9ac8-a028573c98e0",
            "-N",
        ])
        .arg(inodes.to_string())
        .args(["-d", "-"])
        .arg(output)
        .stdin(archive)
        .status();
    let archived = tar.wait()?;
    if !packed?.success() || !archived.success() {
        return Err("ext2 assembly failed".into());
    }
    let verified = Command::new("/usr/sbin/e2fsck")
        .args(["-f", "-n"])
        .arg(output)
        .stdin(Stdio::null())
        .status()?;
    if !verified.success() || fs::metadata(output)?.len() != blocks * 4096 {
        return Err("ext2 verification failed".into());
    }
    println!("Verified {} ({} bytes)", output.display(), blocks * 4096);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_binaries_are_architecture_specific() {
        let mut header = [0; 20];
        header[..7].copy_from_slice(b"\x7fELF\x01\x01\x01");
        header[16] = 3;
        header[18] = 3;
        Target::Web.check_elf(&header).unwrap();
        assert!(Target::DesktopX86.check_elf(&header).is_err());
        header[4] = 2;
        header[18] = 62;
        Target::DesktopX86.check_elf(&header).unwrap();
        assert!(Target::Web.check_elf(&header).is_err());
        header[18] = 183;
        Target::DesktopArm.check_elf(&header).unwrap();
        header[5] = 2;
        assert!(Target::DesktopArm.check_elf(&header).is_err());
        assert!(Target::parse("linux").is_err());
    }
    #[test]
    fn browser_size_and_names_match_the_configurator() {
        let (blocks, nodes) = size(Target::Web, 100000, 5000).unwrap();
        assert!(blocks > 100000 && nodes > 5000);
        assert!(size(Target::Web, 490000, 5000).is_err());
        assert!(size(Target::DesktopArm, 490000, 5000).is_ok());
        Target::Web
            .check_path(Path::new("rust_100-v1.ext2"))
            .unwrap();
        for bad in ["root.raw", "rust.v1.ext2", "rust+image.ext2", ".ext2"] {
            assert!(Target::Web.check_path(Path::new(bad)).is_err())
        }
        Target::DesktopX86
            .check_path(Path::new("root.raw"))
            .unwrap();
        assert!(
            Target::DesktopX86
                .check_path(Path::new("web.ext2"))
                .is_err()
        );
    }
}
