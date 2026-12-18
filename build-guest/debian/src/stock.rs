//! Assemble an offline Linux sysroot directly from official distribution
//! components. Never invoke install.sh or any program provided by a kit.
use crate::{
    Result, Target,
    archive::{self, Entry, Files},
    checked, runtime, with_tar,
};
use std::{
    fs,
    io::{Read, copy, sink},
    path::Path,
};

const ARM: &str = "thumbv7em-none-eabihf";

#[test]
fn component_is_pinned_to_the_requested_host_and_official_distribution() {
    let host = "i686-unknown-linux-gnu";
    let url = format!("https://static.rust-lang.org/dist/2026-11-27/cargo-1.100.1-{host}.tar.xz");
    let hash = "a".repeat(64);
    let manifest = format!(
        "[pkg.cargo.target.{host}]\navailable = true\nxz_url = \"{url}\"\nxz_hash = \"{hash}\"\n"
    );
    assert_eq!(
        component(&manifest, "cargo", host).unwrap(),
        (url.as_str(), hash.as_str())
    );
    assert!(component(&manifest, "rustc", host).is_err());
    for bad in [
        manifest.replace("static.rust-lang.org", "example.org"),
        manifest.replace("available = true", "available = false"),
        manifest.replace("i686-unknown-linux-gnu.tar", "x86_64-unknown-linux-gnu.tar"),
        manifest.replace(&hash, "bad"),
    ] {
        assert!(component(&bad, "cargo", host).is_err());
    }
}

#[test]
fn toolchain_selection_keeps_only_the_requested_linux_and_arm_tools() {
    let host = "x86_64-unknown-linux-gnu";
    assert!(keep(
        "rustc",
        host,
        &format!("lib/rustlib/{host}/bin/rust-lld")
    ));
    assert!(keep(
        "rust-std",
        ARM,
        &format!("lib/rustlib/{ARM}/lib/libcore-a.rlib")
    ));
    assert!(!keep(
        "rust-std",
        ARM,
        &format!("lib/rustlib/{host}/lib/libcore-a.rlib")
    ));
    assert!(!keep("cargo", host, "install.sh"));
    assert!(!keep("rustc", host, "bin/rust-gdb"));
}

fn component<'a>(manifest: &'a str, tool: &str, triple: &str) -> Result<(&'a str, &'a str)> {
    let section = format!("[pkg.{tool}.target.{triple}]");
    let lines = manifest
        .lines()
        .skip_while(|line| *line != section)
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .collect::<Vec<_>>();
    if !lines.contains(&"available = true") {
        return Err(format!("missing {section}").into());
    }
    let value = |name: &str| {
        lines
            .iter()
            .find_map(|s| s.strip_prefix(name)?.strip_suffix('"'))
            .ok_or("missing release field")
    };
    let url = value("xz_url = \"")?;
    let hash = value("xz_hash = \"")?;
    let name = url.rsplit('/').next().unwrap();
    if !url.starts_with("https://static.rust-lang.org/dist/")
        || !name.starts_with(&format!("{tool}-"))
        || !name.ends_with(&format!("-{triple}.tar.xz"))
        || !archive::clean(name)
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("unsupported release artifact".into());
    }
    Ok((url, hash))
}

fn keep(tool: &str, triple: &str, path: &str) -> bool {
    match tool {
        "cargo" => path == "bin/cargo" || path.starts_with("share/doc/cargo/"),
        "rust-std" => path.starts_with(&format!("lib/rustlib/{triple}/lib/")),
        "rustc" => {
            matches!(path, "bin/rustc" | "bin/rustdoc")
                || path.starts_with("share/doc/rust/")
                || path
                    .strip_prefix("lib/")
                    .is_some_and(|s| !s.contains('/') && s.contains(".so"))
                || path
                    .strip_prefix(&format!("lib/rustlib/{triple}/bin/"))
                    .is_some_and(|s| matches!(s, "rust-lld" | "gcc-ld/ld.lld"))
        }
        _ => false,
    }
}

fn collect(
    reader: &mut dyn Read,
    root: &str,
    tool: &str,
    triple: &str,
    files: &mut Files,
) -> Result<()> {
    let component = if tool == "rust-std" {
        format!("{tool}-{triple}")
    } else {
        tool.to_owned()
    };
    let prefix = format!("{root}/{component}/");
    let mut pipe = reader.take(1024 * 1024 * 1024);
    loop {
        let mut h = [0; 512];
        pipe.read_exact(&mut h)?;
        if h.iter().all(|&b| b == 0) {
            copy(&mut pipe, &mut sink())?;
            if pipe.limit() == 0 {
                return Err("oversized distribution archive".into());
            }
            break;
        }
        if archive::number(&h[148..156])? != archive::sum(&h) || &h[257..262] != b"ustar" {
            return Err("invalid Rust distribution header".into());
        }
        let n = archive::number(&h[124..136])?;
        if n > 512 * 1024 * 1024 {
            return Err("oversized distribution entry".into());
        }
        let base = archive::text(&h[345..500])?;
        let leaf = archive::text(&h[..100])?;
        let full = if base.is_empty() {
            leaf.to_owned()
        } else {
            format!("{base}/{leaf}")
        };
        let mut skip = n.next_multiple_of(512);
        if h[156] != b'5'
            && let Some(path) = full.strip_prefix(&prefix).filter(|p| keep(tool, triple, p))
        {
            if !archive::clean(path) || !matches!(h[156], b'0' | 0) {
                return Err(format!("invalid distribution member {path}").into());
            }
            let mut data = vec![0; n];
            pipe.read_exact(&mut data)?;
            skip -= n;
            let executable = archive::number(&h[100..108])? & 0o111 != 0;
            if files
                .insert(path.into(), Entry::File(data, executable))
                .is_some()
            {
                return Err(format!("duplicate distribution member {path}").into());
            }
        }
        if copy(&mut pipe.by_ref().take(skip as u64), &mut sink())? != skip as u64 {
            return Err("short distribution member".into());
        }
    }
    Ok(())
}

fn validate(target: &Target, host: &str, base: &Files, files: &Files) -> Result<()> {
    for path in [
        "bin/cargo",
        "bin/rustc",
        &format!("lib/rustlib/{host}/bin/rust-lld"),
    ] {
        let (bytes, exec) = runtime::resolve(files, path)?;
        if !exec || !bytes.starts_with(b"\x7fELF") {
            return Err(format!("invalid Linux tool {path}").into());
        }
    }
    for triple in [host, ARM] {
        for lib in ["core", "alloc", "compiler_builtins", "std"] {
            if triple == ARM && lib == "std" {
                continue;
            }
            let prefix = format!("lib/rustlib/{triple}/lib/lib{lib}-");
            let mut matching = files
                .keys()
                .filter(|s| s.starts_with(&prefix) && s.ends_with(".rlib"));
            let archive = matching
                .next()
                .ok_or_else(|| format!("missing {lib} for {triple}"))?;
            if matching.next().is_some()
                || !runtime::resolve(files, archive)?
                    .0
                    .starts_with(b"!<arch>\n")
            {
                return Err(format!("invalid library {archive}").into());
            }
        }
    }
    let mut errors = Vec::new();
    for (name, item) in files {
        if let Entry::File(bytes, _) = item
            && bytes.starts_with(b"\x7fELF")
            && let Err(e) = runtime::with_sysroot(target, base, Some(files), bytes)
        {
            errors.push(format!("{name}: {e}"));
        }
    }
    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<()> {
    let [kind, manifest, hash, extras @ ..] = args else {
        return Err(
            "guest-base rust KIND CHANNEL_MANIFEST MANIFEST_SHA256 [BASE.tar NEW_RUST.tar]".into(),
        );
    };
    if !matches!(extras.len(), 0 | 2) {
        return Err("supply both base and output paths".into());
    }
    let t = Target::new(kind)?;
    let mut system = Files::new();
    if let [base, _] = extras {
        if fs::metadata(base)?.len() > 128 * 1024 * 1024 {
            return Err("oversized Debian base".into());
        }
        archive::collect(&fs::read(base)?, &t, &mut system)?;
        runtime::prepare(&t, &mut system)?;
    }
    let files = load(
        &t,
        Path::new(manifest),
        hash,
        (!extras.is_empty()).then_some(&system),
    )?;
    if let [_, output] = extras {
        let mut out = fs::File::create_new(output)?;
        archive::write(&mut out, &files)?;
        out.sync_all()?;
        println!(
            "Wrote {} files ({} bytes) to {output}",
            files.len(),
            out.metadata()?.len()
        );
    }
    Ok(())
}

pub fn load(t: &Target, path: &Path, hash: &str, system: Option<&Files>) -> Result<Files> {
    let host = match t.arch {
        "amd64" => "x86_64-unknown-linux-gnu",
        "i386" => "i686-unknown-linux-gnu",
        "arm64" => "aarch64-unknown-linux-gnu",
        _ => return Err("unknown Linux ABI".into()),
    };
    let manifest = String::from_utf8(checked(path, hash, 8 * 1024 * 1024)?)?;
    if !manifest.starts_with("manifest-version = \"2\"\n") {
        return Err("expected Rust distribution manifest v2".into());
    }
    let mut files = Files::new();
    for (tool, triple) in [
        ("cargo", host),
        ("rustc", host),
        ("rust-std", host),
        ("rust-std", ARM),
    ] {
        let (url, hash) = component(&manifest, tool, triple)?;
        if system.is_none() {
            println!("{hash}  {url}");
            continue;
        }
        let name = url.rsplit('/').next().unwrap();
        let bytes = checked(&path.with_file_name(name), hash, 192 * 1024 * 1024)?;
        with_tar(&bytes, |input| {
            collect(
                input,
                name.strip_suffix(".tar.xz").unwrap(),
                tool,
                triple,
                &mut files,
            )
        })?;
        println!("Verified {name}");
    }
    if let Some(base) = system {
        validate(t, host, base, &files)?;
    }
    Ok(files)
}
