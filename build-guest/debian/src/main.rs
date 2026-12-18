//! Produce a minimal Linux linker/runtime tar from an authenticated Debian
//! Bookworm package cache. No installation, scripts or guest execution.
#![forbid(unsafe_code)]
mod archive;
mod kit;
mod runtime;
mod stock;
mod workers;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Target {
    arch: &'static str,
    gcc: &'static str,
    lib: &'static str,
    loader: &'static str,
    machine: u16,
}
impl Target {
    fn new(name: &str) -> Result<Self> {
        let (arch, gcc, lib, loader, machine) = match name {
            "desktop-x86_64" => (
                "amd64",
                "x86_64-linux-gnu",
                "x86_64-linux-gnu",
                "lib64/ld-linux-x86-64.so.2",
                62,
            ),
            "desktop-aarch64" => (
                "arm64",
                "aarch64-linux-gnu",
                "aarch64-linux-gnu",
                "lib/ld-linux-aarch64.so.1",
                183,
            ),
            "web-i686" => (
                "i386",
                "i686-linux-gnu",
                "i386-linux-gnu",
                "lib/ld-linux.so.2",
                3,
            ),
            _ => return Err("unknown guest architecture".into()),
        };
        Ok(Self {
            arch,
            gcc,
            lib,
            loader,
            machine,
        })
    }

    fn packages(&self) -> Vec<String> {
        let mut names = vec![
            "libc6",
            "libc6-dev",
            "libgcc-s1",
            "libatomic1",
            "libgcc-12-dev",
            "libstdc++6",
            "gcc-12",
            "gcc-12-base",
            "libbinutils",
            "libctf0",
            "binutils-common",
            "zlib1g",
            "libzstd1",
            "liblzma5",
            "libtinfo6",
            "libffi8",
            "libjansson4",
        ];
        if self.arch != "i386" {
            names.extend([
                "mount",
                "libmount1",
                "libblkid1",
                "libselinux1",
                "libpcre2-8-0",
                "libsmartcols1",
            ]);
        }
        let mut out: Vec<_> = names.into_iter().map(str::to_string).collect();
        out.push(format!("binutils-{}", self.gcc.replace('_', "-")));
        out
    }
}

fn checked(path: &Path, hash: &str, limit: u64) -> Result<Vec<u8>> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() || m.len() == 0 || m.len() > limit {
        return Err(format!("invalid input {}", path.display()).into());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != m.len()
        || !format!("{:x}", Sha256::digest(&bytes)).eq_ignore_ascii_case(hash)
    {
        return Err(format!("SHA-256 mismatch {}", path.display()).into());
    }
    Ok(bytes)
}

fn packages<'a>(target: &Target, index: &'a str) -> Result<BTreeMap<&'a str, (&'a str, &'a str)>> {
    let names = target.packages();
    let mut found = BTreeMap::new();
    for row in index.split("\n\n") {
        let Some(name) = row
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("Package: "))
        else {
            continue;
        };
        if !names.iter().any(|n| n == name) {
            continue;
        }
        let get = |key: &str| {
            row.lines()
                .find_map(|s| s.strip_prefix(key))
                .ok_or("missing package field")
        };
        let arch = get("Architecture: ")?;
        let filename = get("Filename: ")?;
        let hash = get("SHA256: ")?;
        if !filename.starts_with("pool/main/")
            || !filename.ends_with(".deb")
            || filename.contains("..")
            || !filename
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/+.-_~".contains(&b))
            || hash.len() != 64
            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
            || (arch != target.arch && arch != "all")
            || found.insert(name, (filename, hash)).is_some()
        {
            return Err(format!("invalid or ambiguous package {name}").into());
        }
    }
    for n in names {
        if !found.contains_key(n.as_str()) {
            return Err(format!("missing {n} in Packages").into());
        }
    }
    Ok(found)
}

fn with_tar<T>(data: &[u8], read: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
    let tool = if cfg!(windows) { "tar.exe" } else { "bsdtar" };
    // Transcode the compressed data member only. @- reads an archive as
    // input. Neither bsdtar nor the assembler extracts to a host directory.
    let mut child = Command::new(tool)
        .args(["-cf", "-", "--format=ustar", "@-"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    std::thread::scope(|s| -> Result<_> {
        // Windows bsdtar warns about missing Unix owner names even though
        // we discard all ownership metadata. Keep diagnostics on failure.
        let errors = s.spawn(move || {
            use std::io::BufRead;
            let mut messages = String::new();
            for line in std::io::BufReader::new(stderr).split(b'\n') {
                let Ok(line) = line else {
                    break;
                };
                let line = String::from_utf8_lossy(&line);
                if messages.len() < 4096 && !line.contains("Can't translate gname '(null)'") {
                    messages.push_str(&line);
                    messages.push('\n');
                }
            }
            messages
        });
        let feed = s.spawn(move || stdin.write_all(data));
        let mut stream = child.stdout.take().unwrap();
        let result = read(&mut stream);
        drop(stream);
        let status = child.wait()?;
        let errors = errors
            .join()
            .map_err(|_| "archive diagnostic thread failed")?;
        let sent = feed.join().map_err(|_| "archive input thread failed")?;
        let value = result?;
        sent?;
        if !status.success() {
            return Err(format!("bsdtar archive transcode failed: {errors}").into());
        }
        if !errors.is_empty() {
            eprint!("{errors}");
        }
        Ok(value)
    })
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "rust") {
        return stock::run(&args[1..]);
    }
    if args.first().is_some_and(|s| s == "kit") {
        return kit::run(&args[1..]);
    }
    let [kind, dir, hash, rest @ ..] = args.as_slice() else {
        return Err("guest-base KIND CACHE PACKAGES_SHA256 [NEW_BASE.tar [NEW_WORKERS]]".into());
    };
    if rest.len() > 2 {
        return Err("supply one new archive path and optionally a worker directory".into());
    }
    let target = Target::new(kind)?;
    let dir = Path::new(dir);
    let mut files = base(&target, dir, hash, rest.is_empty())?;
    if let Some(output) = rest.first() {
        runtime::prepare(&target, &mut files)?;
        if let Some(dir) = rest.get(1) {
            workers::build(&target, &files, Path::new(dir))?;
        }
        files.retain(|name, _| !archive::assembler_input(name));
        let mut file = fs::File::create_new(output)?;
        archive::write(&mut file, &files)?;
        file.sync_all()?;
        println!(
            "Wrote {} files and links, {} bytes to {output}",
            files.len(),
            file.metadata()?.len()
        );
    }
    Ok(())
}

fn base(target: &Target, dir: &Path, hash: &str, list: bool) -> Result<archive::Files> {
    let index = String::from_utf8(checked(&dir.join("Packages"), hash, 128 * 1024 * 1024)?)?;
    let selected = packages(target, &index)?;
    let mut files = BTreeMap::new();
    for (name, (filename, hash)) in selected {
        if list {
            println!("{hash}  {filename}");
            continue;
        }
        let path = dir.join(filename.rsplit('/').next().unwrap());
        let package =
            checked(&path, hash, 64 * 1024 * 1024).map_err(|e| format!("{filename}: {e}"))?;
        let bytes = with_tar(archive::payload(&package)?, |pipe| {
            let mut out = Vec::new();
            pipe.take(128 * 1024 * 1024 + 1).read_to_end(&mut out)?;
            if out.len() > 128 * 1024 * 1024 {
                return Err("archive exceeds size limit".into());
            }
            Ok(out)
        })?;
        archive::collect(&bytes, target, &mut files).map_err(|e| format!("{name}: {e}"))?;
        println!("Verified {name} ({})", package.len());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_selection_is_bound_to_guest_architecture() {
        for (kind, arch, binutils) in [
            ("web-i686", "i386", "binutils-i686-linux-gnu"),
            ("desktop-x86_64", "amd64", "binutils-x86-64-linux-gnu"),
            ("desktop-aarch64", "arm64", "binutils-aarch64-linux-gnu"),
        ] {
            let target = Target::new(kind).unwrap();
            let index:String=target.packages().iter().map(|name|format!(
                "Package: {name}\nArchitecture: {arch}\nFilename: pool/main/p/{name}.deb\nSHA256: {:064x}\n\n", 1
            )).collect();
            let records = packages(&target, &index).unwrap();
            assert!(records.contains_key(binutils));
            assert_eq!(records.contains_key("mount"), arch != "i386");
            for bad in [
                index.replace("pool/main/", "pool/main/../"),
                index.replace(&format!("Architecture: {arch}"), "Architecture: sparc"),
                index.replace("SHA256:", "MD5sum:"),
                index.repeat(2),
            ] {
                assert!(packages(&target, &bad).is_err());
            }
        }
    }

    #[test]
    fn incorrect_hash_and_oversized_input_are_rejected() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let data = fs::read(&file).unwrap();
        let hash = format!("{:x}", Sha256::digest(&data));
        assert_eq!(checked(&file, &hash, 65536).unwrap(), data);
        assert!(checked(&file, &hash, 1).is_err());
        assert!(checked(&file, &"0".repeat(64), 65536).is_err());
    }
}
