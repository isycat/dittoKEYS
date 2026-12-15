//! Populate a fresh, offline Linux release tree. This code never starts the
//! compiler or a process from the supplied image.
use super::{
    Result,
    image::{self, Target},
};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, lchown, symlink},
    path::Path,
};

fn copy_tree(from: &Path, to: &Path, worker: bool) -> Result<()> {
    let attr = fs::symlink_metadata(from)?;
    if attr.is_dir() {
        fs::create_dir(to)?;
        for item in fs::read_dir(from)? {
            let entry = item?;
            if entry.metadata()?.dev() != attr.dev() {
                return Err("unexpected mount in kit".into());
            }
            copy_tree(&entry.path(), &to.join(entry.file_name()), worker)?;
        }
    } else if attr.is_file() {
        if fs::symlink_metadata(to).is_ok() {
            return Err(format!("existing asset {}", to.display()).into());
        }
        fs::copy(from, to)?;
    } else if attr.is_symlink() {
        symlink(fs::read_link(from)?, to)?;
    } else {
        return Err("kit contains a special file".into());
    }
    let (uid, gid) = if worker {
        (1000, 1000)
    } else {
        (attr.uid(), attr.gid())
    };
    lchown(to, Some(uid), Some(gid))?;
    if !attr.is_symlink() {
        // Avoid retaining setuid and setgid permissions from the input kit.
        fs::set_permissions(
            to,
            fs::Permissions::from_mode((attr.mode() & 0o1777) | if worker { 0o200 } else { 0 }),
        )?;
    }
    Ok(())
}

pub(super) fn prepare(kind: &str, kit: &Path, root: &Path) -> Result<()> {
    let target = Target::parse(kind)?;
    let kit = kit.canonicalize()?;
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&kit) {
        return Err("output must be outside the kit".into());
    }
    for name in ["base", "rust", "workspace"] {
        if !fs::symlink_metadata(kit.join(name))?.is_dir() {
            return Err(format!("expected kit directory {name}").into());
        }
    }
    if kit.join("workspace/target").try_exists()? {
        return Err("supply a clean staged workspace".into());
    }
    copy_tree(&kit.join("base"), root, false)?;
    let root = root.canonicalize()?;
    let directory = |name: &str| -> Result<_> {
        let candidate = root.join(name);
        if fs::symlink_metadata(&candidate).is_err() {
            fs::create_dir(&candidate)?
        }
        let path = candidate.canonicalize()?;
        if !path.starts_with(&root) || !path.is_dir() {
            return Err(format!("bad guest directory {name}").into());
        }
        Ok(path)
    };
    for dir in ["dev", "proc", "sys", "tmp", "run", "usr"] {
        directory(dir)?;
    }
    fs::set_permissions(directory("tmp")?, fs::Permissions::from_mode(0o1777))?;
    let bin = directory("usr/bin")?;
    let install = |src: &str, to: &Path| -> Result<()> {
        let input = kit.join(src);
        if !fs::symlink_metadata(&input)?.is_file() {
            return Err(format!("expected {src} executable").into());
        }
        copy_tree(&input, to, false)?;
        fs::set_permissions(to, fs::Permissions::from_mode(0o755))?;
        Ok(())
    };
    install("ditto-build", &bin.join("ditto-build"))?;
    if target == Target::Web {
        directory("input")?;
        let output = directory("output")?;
        lchown(&output, Some(1000), Some(1000))?;
    } else {
        install("ditto-init", &directory("sbin")?.join("init"))?;
        if !bin.join("mount").is_file() {
            return Err("missing guest /usr/bin/mount".into());
        }
    }
    copy_tree(&kit.join("rust"), &directory("opt")?.join("rust"), false)?;
    let work = root.join("work");
    fs::create_dir(&work)?;
    fs::create_dir(work.join("cargo"))?;
    for dir in [&work, &work.join("cargo")] {
        lchown(dir, Some(1000), Some(1000))?;
    }
    copy_tree(&kit.join("workspace"), &work.join("dittoKEYS"), true)?;
    image::inspect(&root, target, false)?;
    println!("Prepared {} for isolated --warm", root.display());
    Ok(())
}
