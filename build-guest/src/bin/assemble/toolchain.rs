//! Prepare kit/rust without invoking installers, rustup or guest binaries.
use super::{Result, image::Target};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const ARM: &str = "thumbv7em-none-eabihf";
type Files = BTreeMap<String, PathBuf>;
#[cfg(test)]
mod tests;

fn source(root: &Path, relative: &str) -> Result<PathBuf> {
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|e| format!("{relative}: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("invalid or external sysroot file {relative}").into());
    }
    Ok(path)
}

fn component(
    root: &Path,
    name: &str,
    select: impl Fn(&str) -> bool,
    files: &mut Files,
) -> Result<()> {
    let manifest = source(root, &format!("lib/rustlib/manifest-{name}"))?;
    for line in fs::read_to_string(manifest)?.lines() {
        let relative = line
            .strip_prefix("file:")
            .ok_or_else(|| format!("unexpected entry in {name}"))?;
        if relative.contains(['\\', ':', '\0'])
            || relative
                .split('/')
                .any(|p| matches!(p, "" | "." | "..") || p.ends_with(['.', ' ']))
        {
            return Err(format!("invalid path in {name}").into());
        }
        if select(relative) {
            let path = source(root, relative)?;
            if files.insert(relative.to_owned(), path).is_some() {
                return Err(format!("duplicate component file {relative}").into());
            }
        }
    }
    Ok(())
}

fn elf(target: Target, path: &Path) -> Result<()> {
    let mut header = [0; 20];
    fs::File::open(path)?.read_exact(&mut header)?;
    target
        .check_elf(&header)
        .map_err(|e| format!("{}: {e}", path.display()).into())
}

fn libraries(root: &Path, target: Target, files: &mut Files) -> Result<()> {
    for triple in [target.triple(), ARM] {
        let prefix = format!("lib/rustlib/{triple}/lib/");
        component(
            root,
            &format!("rust-std-{triple}"),
            |s| s.starts_with(&prefix),
            files,
        )?;
        for lib in ["core", "alloc", "compiler_builtins", "std"] {
            if triple == ARM && lib == "std" {
                continue;
            }
            let name = format!("{prefix}lib{lib}-");
            let mut archives = files
                .iter()
                .filter(|(p, _)| p.starts_with(&name) && p.ends_with(".rlib"));
            let (_, path) = archives
                .next()
                .ok_or_else(|| format!("missing {triple} {lib}"))?;
            let mut magic = [0; 8];
            fs::File::open(path)?.read_exact(&mut magic)?;
            if &magic != b"!<arch>\n" || archives.next().is_some() {
                return Err(format!("invalid or ambiguous {triple} {lib}").into());
            }
        }
        if triple != ARM {
            let name = format!("{prefix}libstd-");
            for (_, path) in files
                .iter()
                .filter(|(p, _)| p.starts_with(&name) && p.ends_with(".so"))
            {
                elf(target, path)?;
            }
        }
    }
    Ok(())
}

fn collect(root: &Path, target: Target) -> Result<Files> {
    if fs::read_to_string(source(root, "lib/rustlib/rust-installer-version")?)?.trim() != "3" {
        return Err("expected stock Rust component manifests version 3".into());
    }
    let host = target.triple();
    let mut files = Files::new();
    libraries(root, target, &mut files)?;
    let host_bin = format!("lib/rustlib/{host}/bin/");
    let lld = format!("{host_bin}rust-lld");
    for tool in ["cargo", "rustc"] {
        let qualified = format!("{tool}-{host}");
        let name = if root
            .join(format!("lib/rustlib/manifest-{qualified}"))
            .try_exists()?
        {
            &qualified
        } else if root
            .join(format!("lib/rustlib/manifest-{tool}"))
            .try_exists()?
        {
            tool
        } else {
            return Err(format!("missing {tool} for {host}, supply the Linux host sysroot").into());
        };
        component(
            root,
            name,
            |path| {
                if tool == "cargo" {
                    return path == "bin/cargo" || path.starts_with("share/doc/cargo/");
                }
                matches!(path, "bin/rustc" | "bin/rustdoc")
                    || path.starts_with("share/doc/rust/")
                    || path.starts_with(&host_bin)
                    || path
                        .strip_prefix("lib/")
                        .is_some_and(|p| !p.contains('/') && p.contains(".so"))
            },
            &mut files,
        )?;
    }
    for name in ["bin/cargo", "bin/rustc", lld.as_str()] {
        let path = files.get(name).ok_or_else(|| format!("missing {name}"))?;
        elf(target, path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if path.metadata()?.permissions().mode() & 0o001 == 0 {
                return Err(format!("{name} must be executable by the guest user").into());
            }
        }
    }
    Ok(files)
}

pub(super) fn prepare(kind: &str, sysroot: &Path, destination: &Path) -> Result<()> {
    let target = Target::parse(kind)?;
    let root = sysroot.canonicalize()?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&root) {
        return Err("place the kit outside the source toolchain".into());
    }
    let files = collect(&root, target)?;
    fs::create_dir(destination)?;
    let mut total = 0;
    for (name, src) in &files {
        let dst = destination.join(name);
        fs::create_dir_all(dst.parent().unwrap())?;
        let mut output = fs::File::create_new(&dst)?;
        let mut input = fs::File::open(src)?;
        total += std::io::copy(&mut input, &mut output)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if input.metadata()?.permissions().mode() & 0o111 != 0 {
                0o755
            } else {
                0o644
            };
            output.set_permissions(fs::Permissions::from_mode(mode))?;
        }
    }
    println!(
        "Prepared {} and {ARM} in {} ({} files, {total} bytes)",
        target.triple(),
        destination.display(),
        files.len()
    );
    Ok(())
}
