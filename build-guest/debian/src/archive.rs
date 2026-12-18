use crate::{Result, Target};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    str::from_utf8,
};

pub enum Entry {
    File(Vec<u8>, bool),
    Link(String),
}
pub type Files = BTreeMap<String, Entry>;

// Debian binary package format 2.0. Only data.tar.xz is forwarded.
pub fn payload(bytes: &[u8]) -> Result<&[u8]> {
    let mut tail = bytes
        .strip_prefix(b"!<arch>\n")
        .ok_or("invalid Debian archive")?;
    for (i, want) in ["debian-binary", "control.tar.xz", "data.tar.xz"]
        .iter()
        .enumerate()
    {
        let header = tail.get(..60).ok_or("short ar header")?;
        if from_utf8(&header[..16])?.trim_end().trim_end_matches('/') != *want
            || &header[58..] != b"`\n"
        {
            return Err(format!("expected {want}").into());
        }
        let n = from_utf8(&header[48..58])?.trim().parse::<usize>()?;
        let contents = tail[60..].get(..n).ok_or("short ar member")?;
        if i == 0 && contents != b"2.0\n" {
            return Err("unsupported .deb".into());
        }
        if i == 2 {
            return Ok(contents);
        }
        tail = tail.get(60 + n + n % 2..).ok_or("missing padding")?;
    }
    Err("missing data archive".into())
}

pub fn text(bytes: &[u8]) -> Result<&str> {
    Ok(from_utf8(bytes.split(|c| *c == 0).next().unwrap())?)
}
pub fn number(bytes: &[u8]) -> Result<usize> {
    Ok(usize::from_str_radix(text(bytes)?.trim(), 8)?)
}
pub fn sum(header: &[u8]) -> usize {
    header
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if (148..156).contains(&i) {
                32
            } else {
                v as usize
            }
        })
        .sum()
}
fn allowed(path: &str, t: &Target) -> bool {
    if path == t.loader
        || (path.starts_with("usr/share/doc/") && path.ends_with("/copyright"))
        || (t.arch != "i386" && path == "bin/mount")
    {
        return true;
    }
    let Some((dir, name)) = path.rsplit_once('/') else {
        return false;
    };
    if dir == "usr/bin" {
        return ["gcc-12", "ld.bfd", "as"]
            .iter()
            .any(|tool| name == format!("{}-{tool}", t.gcc));
    }
    if dir == format!("usr/lib/gcc/{}/12", t.gcc) {
        return matches!(
            name,
            "collect2"
                | "lto-wrapper"
                | "liblto_plugin.so"
                | "libgcc.a"
                | "libgcc_eh.a"
                | "libgcc_s.so"
        ) || (name.starts_with("crt") && name.ends_with(".o"));
    }
    if dir == format!("usr/lib/{}", t.lib) || dir == format!("lib/{}", t.lib) {
        return assembler_input(path)
            || name.contains(".so")
            || name.ends_with(".o")
            || name.ends_with("_nonshared.a")
            || matches!(name, "libpthread.a" | "librt.a" | "libutil.a" | "libdl.a");
    }
    false
}
// These larger static libraries are needed only when linking the Linux
// release tool. Never add them to the installed compiler filesystem.
pub fn assembler_input(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap();
    matches!(name, "libc.a" | "libresolv.a" | "libm.a" | "libmvec.a")
        || (name.starts_with("libm-") && name.ends_with(".a"))
}
pub fn clean(path: &str) -> bool {
    path.len() <= 256
        && path.is_ascii()
        && !path.contains(['\\', ':'])
        && path.split('/').all(|c| !matches!(c, "" | "." | ".."))
        && !path.bytes().any(|c| c.is_ascii_control())
}

pub fn collect(mut tar: &[u8], target: &Target, files: &mut Files) -> Result<()> {
    while let Some((h, rest)) = tar.split_at_checked(512) {
        if h.iter().all(|&b| b == 0) {
            return Ok(());
        }
        if number(&h[148..156])? != sum(h) || &h[257..262] != b"ustar" {
            return Err("invalid ustar header".into());
        }
        let n = number(&h[124..136])?;
        let bytes = rest.get(..n).ok_or("truncated tar entry")?;
        tar = rest
            .get(n.next_multiple_of(512)..)
            .ok_or("truncated tar padding")?;
        let name = text(&h[..100])?;
        let prefix = text(&h[345..500])?;
        let full = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        let path = full.strip_prefix("./").unwrap_or(&full);
        if !allowed(path, target) {
            continue;
        }
        if !clean(path) {
            return Err(format!("invalid input path {path}").into());
        }
        let item = match h[156] {
            b'0' | 0 => Entry::File(bytes.to_vec(), number(&h[100..108])? & 0o111 != 0),
            b'2' => Entry::Link(text(&h[157..257])?.to_owned()),
            k => return Err(format!("unsupported archive entry type {k} at {path}").into()),
        };
        if files.insert(path.to_owned(), item).is_some() {
            return Err(format!("duplicate guest file {path}").into());
        }
    }
    Err("missing tar terminator".into())
}

fn header(name: &str, kind: u8, mode: u32, size: usize, link: &str) -> Result<[u8; 512]> {
    if !clean(name) || link.len() > 100 {
        return Err("invalid output path".into());
    }
    let mut h = [0; 512];
    let leaf = if name.len() > 100 {
        let split = name
            .match_indices('/')
            .find_map(|(i, _)| (i <= 155 && name.len() - i - 1 <= 100).then_some(i))
            .ok_or("ustar path too long")?;
        h[345..345 + split].copy_from_slice(&name.as_bytes()[..split]);
        &name[split + 1..]
    } else {
        name
    };
    h[..leaf.len()].copy_from_slice(leaf.as_bytes());
    h[100..108].copy_from_slice(format!("{mode:07o}\0").as_bytes());
    h[108..116].copy_from_slice(b"0000000\0");
    h[116..124].copy_from_slice(b"0000000\0");
    h[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    h[136..148].copy_from_slice(b"00000000000\0");
    h[156] = kind;
    h[157..157 + link.len()].copy_from_slice(link.as_bytes());
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let check = sum(&h);
    h[148..156].copy_from_slice(format!("{check:06o}\0 ").as_bytes());
    Ok(h)
}

#[test]
fn malformed_inputs_and_path_escapes_fail() {
    let target = Target::new("web-i686").unwrap();
    assert!(payload(b"!<arch>\n").is_err());
    for path in [
        "../host",
        "usr/../host",
        "/etc/passwd",
        "C:\\work",
        "lib//test",
    ] {
        assert!(header(path, b'0', 0o644, 0, "").is_err());
    }
    let mut h = header("lib/ld-linux.so.2", b'0', 0o755, 128, "").unwrap();
    assert!(collect(&h, &target, &mut Files::new()).is_err());
    h[1] ^= 1;
    let mut broken = h.to_vec();
    broken.extend([0; 1536]);
    assert!(collect(&broken, &target, &mut Files::new()).is_err());
    let files = Files::from([
        ("lib".into(), Entry::Link("usr/lib".into())),
        ("lib/test".into(), Entry::File(vec![], false)),
    ]);
    assert!(write(&mut Vec::new(), &files).is_err());
}

#[test]
fn long_workspace_names_use_the_ustar_prefix_field() {
    let path = format!(
        "workspace/vendor/{}/src/{}.rs",
        "dep".repeat(20),
        "code".repeat(20)
    );
    let h = header(&path, b'0', 0o644, 42, "").unwrap();
    assert_eq!(
        format!(
            "{}/{}",
            text(&h[345..500]).unwrap(),
            text(&h[..100]).unwrap()
        ),
        path
    );
    assert!(header(&"x".repeat(101), b'0', 0o644, 1, "").is_err());
}

#[test]
fn roundtrip_skips_unrelated_payloads_and_preserves_binary_bytes() {
    let files = Files::from([
        ("bin/mount".into(), Entry::File(vec![0xff; 513], true)),
        ("etc/sensitive".into(), Entry::File(vec![0; 5], false)),
    ]);
    let mut archive = Vec::new();
    write(&mut archive, &files).unwrap();
    let mut loaded = Files::new();
    let target = Target::new("desktop-x86_64").unwrap();
    collect(&archive, &target, &mut loaded).unwrap();
    assert_eq!(loaded.len(), 1);
    assert!(matches!(loaded.get("bin/mount"),Some(Entry::File(data,true)) if *data==vec![255;513]));
    assert!(collect(&archive, &target, &mut loaded).is_err());
}

pub fn write(out: &mut impl Write, files: &Files) -> Result<()> {
    let mut dirs = BTreeSet::new();
    for path in files.keys() {
        for (i, _) in path.match_indices('/') {
            let dir = &path[..i];
            if files.contains_key(dir) {
                return Err("output path traverses a non-directory".into());
            }
            dirs.insert(dir);
        }
    }
    for dir in dirs {
        out.write_all(&header(dir, b'5', 0o755, 0, "")?)?;
    }
    for (name, item) in files {
        match item {
            Entry::File(data, exe) => {
                out.write_all(&header(
                    name,
                    b'0',
                    if *exe { 0o755 } else { 0o644 },
                    data.len(),
                    "",
                )?)?;
                out.write_all(data)?;
                out.write_all(&[0; 512][..data.len().next_multiple_of(512) - data.len()])?;
            }
            Entry::Link(link) => out.write_all(&header(name, b'2', 0o777, 0, link)?)?,
        }
    }
    out.write_all(&[0; 1024])?;
    Ok(())
}
