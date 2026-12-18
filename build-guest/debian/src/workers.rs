//! Cross-link the release's Linux worker with the host's bundled rust-lld.
//! Never execute a tool or script from a Debian package.
use crate::{Result, Target, archive::Files, runtime};
use object::{Object, ObjectSymbol};
use std::{env, fs, io::Write, path::Path, process::Command};

pub fn build(t: &Target, files: &Files, dir: &Path) -> Result<()> {
    let triple = match t.arch {
        "amd64" => "x86_64-unknown-linux-gnu",
        "i386" => "i686-unknown-linux-gnu",
        "arm64" => "aarch64-unknown-linux-gnu",
        _ => return Err("unknown Linux ABI".into()),
    };
    fs::create_dir(dir)?;
    let dir = std::path::absolute(dir)?;
    let sysroot = dir.join("sysroot");
    // Materialize only native link inputs, with symlinks resolved entirely
    // in the in-memory file map. Never unpack the runtime over the host.
    for path in files.keys() {
        if path != t.loader && !(path.starts_with("lib/") || path.starts_with("usr/lib/")) {
            continue;
        }
        let (_, name) = path.rsplit_once('/').ok_or("invalid library name")?;
        if path != t.loader
            && !name.contains(".so")
            && !name.ends_with(".o")
            && !name.ends_with(".a")
        {
            continue;
        }
        let out = sysroot.join(path);
        fs::create_dir_all(out.parent().unwrap())?;
        fs::File::create_new(out)?.write_all(runtime::resolve(files, path)?.0)?;
    }
    let root = sysroot
        .to_str()
        .ok_or("expected UTF-8 staging path")?
        .replace('\\', "/");
    let libc = format!("{root}/usr/lib/{}", t.lib);
    let gcc = format!("{root}/usr/lib/gcc/{}/12", t.gcc);
    let flags = [
        "-Clinker=rust-lld".into(),
        "-Clinker-flavor=ld.lld".into(),
        format!("-Lnative={root}/lib/{}", t.lib),
        format!("-Lnative={libc}"),
        format!("-Lnative={gcc}"),
        format!("-Clink-arg=--sysroot={root}"),
        format!("-Clink-arg=--dynamic-linker=/{}", t.loader),
        format!("-Clink-arg={libc}/Scrt1.o"),
        format!("-Clink-arg={libc}/crti.o"),
        format!("-Clink-arg={gcc}/crtbeginS.o"),
        format!("-Clink-arg={gcc}/crtendS.o"),
        format!("-Clink-arg={libc}/crtn.o"),
    ];
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(sources)
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"))
        .args([
            "build",
            "--offline",
            "--locked",
            "--release",
            "--target",
            triple,
            "--bin",
            "build-guest",
            "--target-dir",
        ])
        .arg(dir.join("target"));
    let mut bins = vec![("build-guest", "ditto-build")];
    if t.arch != "i386" {
        cargo.args(["--bin", "ditto-init"]);
        bins.push(("ditto-init", "ditto-init"));
    }
    if !cargo.status()?.success() {
        return Err("worker build failed".into());
    }
    fs::create_dir(dir.join("kit"))?;
    for (binary, name) in bins {
        let data = fs::read(dir.join("target").join(triple).join("release").join(binary))?;
        runtime::dependencies(t, files, &data)?;
        let elf = object::File::parse(&*data)?;
        if elf.entry() == 0
            || elf.section_by_name(".interp").is_none()
            || !elf
                .symbols()
                .any(|sym| sym.address() == elf.entry() && sym.name() == Ok("_start"))
        {
            return Err("missing Linux startup entry or interpreter".into());
        }
        fs::File::create_new(dir.join("kit").join(name))?.write_all(&data)?;
        println!("Checked {name}: {triple}, {} bytes", data.len());
    }
    Ok(())
}
