//! Build and check the Windows GUI without executing it.
mod compiler;
use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::Command,
};

const EXE: &str = "dittoKEYS.exe";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> Result<()> {
    if !cfg!(all(
        windows,
        target_env = "msvc",
        target_pointer_width = "64"
    )) {
        return Err("Use a 64-bit Windows MSVC Rust toolchain.".into());
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let target = root.join("target");
    let dist = root.join("dist/windows");
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {}
        [arg] if arg == "--verify-gui" => {
            return compiler::verify_gui(&dist.join(EXE));
        }
        [arg, runtime] if arg == "--compiler" => {
            return compiler::package(root, Path::new(runtime));
        }
        _ => {
            return Err(
                "Usage: windows-package [--verify-gui | --compiler TRUSTED_VM_DIRECTORY]".into(),
            );
        }
    }
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(root)
        .env("CARGO_PROFILE_RELEASE_OPT_LEVEL", "3")
        .args([
            "rustc",
            "--offline",
            "--locked",
            "--release",
            "-p",
            "configurator",
            "--bin",
            "dittoKEYS",
            "--target-dir",
        ])
        .arg(&target);
    let status = cargo
        .args(["--", "-C", "target-feature=+crt-static"])
        .status()?;
    if !status.success() {
        return Err(format!("Configurator build failed ({status}).").into());
    }
    let bytes = fs::read(target.join("release").join(EXE))?;
    verify(&bytes)?;
    publish(&dist, &bytes)?;
    println!(
        "Verified static CRT imports and packaged {} ({} bytes)",
        dist.join(EXE).display(),
        bytes.len()
    );
    Ok(())
}

fn publish(dist: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dist)?;
    if !fs::symlink_metadata(dist)?.is_dir() {
        return Err("Expected a regular output directory.".into());
    }
    for entry in fs::read_dir(dist)? {
        let entry = entry?;
        // A portable installation can already have a local pairing. Leave
        // that record untouched when replacing the executable in place.
        let name = entry.file_name();
        if (name != EXE && name != "dittoKEYS.paired") || !entry.file_type()?.is_file() {
            return Err(format!(
                "Unexpected {}. Use an empty packaging directory.",
                entry.path().display()
            )
            .into());
        }
    }
    let tmp = dist.join(format!(".dittoKEYS-{}.tmp", std::process::id()));
    let mut out = fs::File::create_new(&tmp)?;
    let result = out.write_all(bytes).and_then(|_| out.sync_all());
    drop(out);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, dist.join(EXE))) {
        let _ = fs::remove_file(tmp);
        return Err(e.into());
    }
    Ok(())
}

#[test]
fn updating_a_portable_install_preserves_pairing() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("portable-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let pair = dir.join("dittoKEYS.paired");
    fs::write(&pair, b"example").unwrap();
    publish(&dir, b"first").unwrap();
    publish(&dir, b"second").unwrap();
    assert_eq!(fs::read(&pair).unwrap(), b"example");
    assert_eq!(fs::read(dir.join(EXE)).unwrap(), b"second");
    fs::remove_file(pair).unwrap();
    fs::remove_file(dir.join(EXE)).unwrap();
    fs::remove_dir(dir).unwrap();
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "Invalid 64-bit Windows PE import table",
    )
}

// Inspect the linked import descriptors rather than searching arbitrary
// strings in the executable. DLL names and descriptors use virtual addresses
// relative to the image base, mapped to on-disk bytes via the section table.
fn verify(image: &[u8]) -> Result<()> {
    let word = |at: usize| -> io::Result<usize> {
        let bytes = image.get(at..at + 2).ok_or_else(invalid)?;
        Ok(u16::from_le_bytes(bytes.try_into().unwrap()) as usize)
    };
    let dword = |at: usize| -> io::Result<usize> {
        let bytes = image.get(at..at + 4).ok_or_else(invalid)?;
        Ok(u32::from_le_bytes(bytes.try_into().unwrap()) as usize)
    };
    let pe = dword(0x3c)?;
    let optional = pe + 24;
    let count = word(pe + 6)?;
    let size = word(pe + 20)?;
    let sections = optional + size;
    let directories = optional + 112;
    if word(0)? != 0x5a4d
        || dword(pe)? != 0x4550
        || word(pe + 4)?
            != if cfg!(target_arch = "aarch64") {
                0xaa64
            } else {
                0x8664
            }
        || word(optional)? != 0x20b
        || word(optional + 68)? != 2
        || size < 112 + 14 * 8
        || dword(optional + 108)? < 14
        || sections + count * 40 > image.len()
    {
        return Err(invalid().into());
    }
    let resolve = |rva: usize| -> io::Result<&[u8]> {
        for i in 0..count {
            let section = sections + i * 40;
            let start = dword(section + 12)?;
            let len = dword(section + 16)?;
            if let Some(delta) = rva.checked_sub(start).filter(|&n| n < len) {
                let offset = dword(section + 20)?;
                return image.get(offset + delta..offset + len).ok_or_else(invalid);
            }
        }
        Err(invalid())
    };
    for (index, stride, name_offset) in [(1, 20, 12), (13, 32, 4)] {
        let directory = directories + index * 8;
        let rva = dword(directory)?;
        let len = dword(directory + 4)?;
        if index == 13 && rva == 0 && len == 0 {
            continue;
        }
        let entries = resolve(rva)?.get(..len).ok_or_else(invalid)?;
        let mut terminated = false;
        for (i, entry) in entries.chunks_exact(stride).enumerate() {
            if entry.iter().all(|&b| b == 0) {
                if i == 0 && index == 1 {
                    return Err(invalid().into());
                }
                terminated = true;
                break;
            }
            // Delay descriptors must use RVA addressing, not legacy VAs.
            if index == 13 && entry[0] & 1 == 0 {
                return Err(invalid().into());
            }
            let name_rva =
                u32::from_le_bytes(entry[name_offset..name_offset + 4].try_into().unwrap());
            let data = resolve(name_rva as usize)?;
            let end = data.iter().position(|&b| b == 0).ok_or_else(invalid)?;
            if end == 0 {
                return Err(invalid().into());
            }
            let name = std::str::from_utf8(&data[..end])?.to_ascii_lowercase();
            if ["vcruntime", "msvcp", "msvcr", "ucrtbase", "api-ms-win-crt-"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                return Err(format!("Unexpected dynamic C runtime import {name}.").into());
            }
        }
        if !terminated {
            return Err(invalid().into());
        }
    }
    Ok(())
}
