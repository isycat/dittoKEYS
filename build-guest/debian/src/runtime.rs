use crate::{
    Result, Target,
    archive::{Entry, Files},
};
use object::{Object, ObjectSection};

pub fn resolve<'a>(files: &'a Files, path: &str) -> Result<(&'a [u8], bool)> {
    let mut path = path.to_owned();
    for _ in 0..16 {
        match files.get(&path) {
            Some(Entry::File(data, exe)) => return Ok((data, *exe)),
            Some(Entry::Link(link)) => {
                if link.is_empty()
                    || link.contains([':', '\\'])
                    || !link.is_ascii()
                    || link.bytes().any(|b| b.is_ascii_control())
                {
                    return Err("invalid guest link".into());
                }
                let mut parts: Vec<_> = if link.starts_with('/') {
                    Vec::new()
                } else {
                    path.rsplit_once('/')
                        .ok_or("link outside directory")?
                        .0
                        .split('/')
                        .collect()
                };
                for part in link.split('/') {
                    match part {
                        "" | "." => {}
                        ".." => {
                            parts.pop().ok_or("link escapes the runtime")?;
                        }
                        name => parts.push(name),
                    }
                }
                path = parts.join("/");
            }
            None => return Err(format!("missing guest file {path}").into()),
        }
    }
    Err("cyclic guest link".into())
}

#[test]
fn follow_only_links_inside_archive() {
    let files = Files::from([
        ("usr/bin/cc".into(), Entry::Link("gcc".into())),
        ("usr/bin/gcc".into(), Entry::File(vec![1], true)),
        ("lib64/ld".into(), Entry::Link("/usr/bin/cc".into())),
        ("bad/out".into(), Entry::Link("../../usr/bin/cc".into())),
        ("bad/loop".into(), Entry::Link("loop".into())),
    ]);
    assert_eq!(resolve(&files, "lib64/ld").unwrap(), (&[1][..], true));
    for name in ["bad/out", "bad/loop", "bad/missing"] {
        assert!(resolve(&files, name).is_err());
    }
}

pub fn dependencies(t: &Target, files: &Files, data: &[u8]) -> Result<()> {
    with_sysroot(t, files, None, data)
}
pub fn with_sysroot(t: &Target, files: &Files, rust: Option<&Files>, data: &[u8]) -> Result<()> {
    let elf = object::File::parse(data)?;
    if !elf.is_little_endian()
        || elf.is_64() != (t.arch != "i386")
        || data.get(18..20) != Some(&t.machine.to_le_bytes())
    {
        return Err("wrong ELF architecture".into());
    }
    if let Some(interp) = elf.section_by_name(".interp")
        && interp.data()? != format!("/{}\0", t.loader).as_bytes()
    {
        return Err("wrong dynamic loader".into());
    }
    if let Some(dynamic) = elf.section_by_name(".dynamic") {
        let names = elf
            .section_by_name(".dynstr")
            .ok_or("missing dynamic symbol names")?
            .data()?;
        let size = if elf.is_64() { 8 } else { 4 };
        let value = |word: &[u8]| -> u64 {
            let mut raw = [0; 8];
            raw[..size].copy_from_slice(word);
            u64::from_le_bytes(raw)
        };
        for pair in dynamic.data()?.chunks_exact(size * 2) {
            if value(&pair[..size]) != 1 {
                continue;
            }
            let tail = names
                .get(usize::try_from(value(&pair[size..]))?..)
                .ok_or("invalid DT_NEEDED offset")?;
            let name = std::str::from_utf8(tail.split(|&v| v == 0).next().unwrap())?;
            if !rust.is_some_and(|r| r.contains_key(&format!("lib/{name}")))
                && !["lib", "usr/lib"]
                    .iter()
                    .any(|dir| files.contains_key(&format!("{dir}/{}/{name}", t.lib)))
            {
                return Err(format!("missing required shared library {name}").into());
            }
        }
    }
    Ok(())
}

pub fn prepare(t: &Target, files: &mut Files) -> Result<()> {
    for (name, target) in [
        ("cc", "gcc-12"),
        ("gcc", "gcc-12"),
        ("ld", "ld.bfd"),
        ("as", "as"),
    ] {
        files.insert(
            format!("usr/bin/{name}"),
            Entry::Link(format!("{}-{target}", t.gcc)),
        );
    }
    let mut tools = vec![t.loader, "usr/bin/cc", "usr/bin/ld", "usr/bin/as"];
    if t.arch != "i386" {
        files.insert(
            "usr/bin/mount".into(),
            Entry::Link("../../bin/mount".into()),
        );
        tools.push("usr/bin/mount");
    }
    let collect = format!("usr/lib/gcc/{}/12/collect2", t.gcc);
    tools.push(&collect);
    for tool in tools {
        let (data, exe) = resolve(files, tool)?;
        if !exe || !data.starts_with(b"\x7fELF") {
            return Err(format!("non-executable {tool}").into());
        }
    }
    for name in [
        "crtbeginS.o",
        "crtendS.o",
        "libgcc.a",
        "libgcc_s.so",
        "liblto_plugin.so",
    ] {
        resolve(files, &format!("usr/lib/gcc/{}/12/{name}", t.gcc))?;
    }
    for name in [
        "Scrt1.o",
        "crti.o",
        "crtn.o",
        "libc.so",
        "libc_nonshared.a",
        "libdl.a",
        "libpthread.a",
        "librt.a",
        "libutil.a",
        "libstdc++.so.6",
    ] {
        resolve(files, &format!("usr/lib/{}/{name}", t.lib))?;
    }
    let mut checked = 0;
    for (name, item) in files.iter() {
        match item {
            Entry::Link(_) => {
                resolve(files, name)?;
            }
            Entry::File(data, _) if data.starts_with(b"\x7fELF") => {
                dependencies(t, files, data).map_err(|e| format!("{name}: {e}"))?;
                checked += 1;
            }
            _ => {}
        }
    }
    println!("Checked {checked} ELF objects for architecture and dynamic dependencies");
    Ok(())
}
