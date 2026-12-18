//! Offline CLI only. Neither the embedded library nor the Drop CTRL CLI
//! needs a YAML parser to validate images.
use firmware_image::uf2::{Error, Family, Target};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::File,
    io::{Read, Seek, Write},
    ops::Range,
    path::Path,
};
use yaml_rust::{
    Yaml,
    parser::{Event, Parser},
    scanner::TScalarStyle,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const XIP: u32 = 0x1000_0000;
const SECTOR: u32 = 4096;

struct Board {
    target: Target,
    spare: Option<Range<u32>>,
}

fn integer(name: &str, value: &Yaml) -> Result<u32> {
    value
        .as_i64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| format!("{name} must be an unsigned 32-bit integer").into())
}

fn descriptor(text: &str) -> Result<Board> {
    use Event::*;
    if text.trim_end().lines().last() != Some("...") {
        return Err("end the YAML document with ... on its own line".into());
    }
    // YamlLoader silently replaces duplicate keys. Consume yaml-rust's
    // parsed events so a repeated flash limit cannot override an earlier one.
    let mut parser = Parser::new(text.chars());
    let mut next = || parser.next().map(|(event, _)| event);
    if next()? != StreamStart || next()? != DocumentStart || next()? != MappingStart(0) {
        return Err("expected one YAML mapping".into());
    }
    let mut fields = BTreeMap::new();
    loop {
        let name = match next()? {
            MappingEnd => break,
            Scalar(name, _, 0, None) => name,
            _ => return Err("expected a scalar field name".into()),
        };
        let value = match next()? {
            Scalar(text, TScalarStyle::Plain, 0, None) => Yaml::from_str(&text),
            Scalar(text, _, 0, None) => Yaml::String(text),
            _ => return Err(format!("expected a scalar value for {name}").into()),
        };
        if fields.insert(name.clone(), value).is_some() {
            return Err(format!("duplicate field {name}").into());
        }
    }
    if next()? != DocumentEnd || next()? != StreamEnd {
        return Err("expected exactly one YAML document".into());
    }
    let mut required = |key: &str| fields.remove(key).ok_or_else(|| format!("missing {key}"));
    let family = match required("family")?.as_str() {
        Some("rp2040") => Family::Rp2040,
        Some("rp2350-arm-secure") => Family::Rp2350ArmSecure,
        Some("rp2350-arm-nonsecure") => Family::Rp2350ArmNonSecure,
        Some("rp2350-riscv") => Family::Rp2350RiscV,
        _ => return Err("unsupported RP2 family, see firmware-image/README.md".into()),
    };
    let size = integer("flash_bytes", &required("flash_bytes")?)?;
    if !(SECTOR..=0x100_0000).contains(&size) || !size.is_multiple_of(SECTOR) {
        return Err("flash_bytes must describe whole sectors within the first 16 MiB".into());
    }
    let start = integer("application_start", &required("application_start")?)?;
    let end = integer("application_end", &required("application_end")?)?;
    if start < XIP
        || end > XIP + size
        || start >= end
        || !start.is_multiple_of(SECTOR)
        || !end.is_multiple_of(SECTOR)
    {
        return Err("application must occupy whole sectors within the declared flash".into());
    }
    let spare = if family == Family::Rp2040 {
        None
    } else {
        match required("rp2350_e10")? {
            Yaml::Boolean(false) => None,
            value => {
                let address = integer("rp2350_e10 (false or reserved sector address)", &value)?;
                if !(XIP..=XIP + size - SECTOR).contains(&address)
                    || !address.is_multiple_of(SECTOR)
                    || (start..end).contains(&address)
                {
                    return Err(
                        "E10 requires a separate aligned sector within physical flash".into(),
                    );
                }
                Some(address..address + SECTOR)
            }
        }
    };
    if let Some(key) = fields.keys().next() {
        return Err(format!("unexpected field {key}").into());
    }
    Ok(Board {
        target: Target {
            family,
            flash: start..end,
        },
        spare,
    })
}

fn read(mut file: File, max: usize) -> Result<Vec<u8>> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err(format!("expected a regular file of at most {max} bytes").into());
    }
    let mut bytes = Vec::new();
    file.rewind()?;
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 != metadata.len() {
        return Err("empty file or file changed size during read".into());
    }
    Ok(bytes)
}

fn extension(path: &Path, ext: &str) -> Result<()> {
    if path
        .extension()
        .is_none_or(|value| !value.eq_ignore_ascii_case(ext))
    {
        return Err(format!("expected a .{ext} file").into());
    }
    Ok(())
}

fn explain(error: Error) -> String {
    match error {
        Error::AbsoluteBlock => "missing or incorrect RP2350-E10 workaround block".into(),
        Error::FileLength => "UF2 length differs from the expected block count".into(),
        Error::Family(i) => format!("wrong family on application block {i}"),
        Error::Address(i) => format!("wrong address on application block {i}"),
        Error::Sequence(i) => format!("wrong sequence on application block {i}"),
        Error::Header(i) => format!("invalid header on application block {i}"),
        Error::Contents(i) => format!("wrong data or padding on application block {i}"),
        other => format!("UF2 error {other:?}"),
    }
}

pub(super) fn run(verify: bool, args: &[OsString]) -> Result<()> {
    let [yaml, bin, origin, tail @ ..] = args else {
        return Err(super::USAGE.into());
    };
    let path = match tail {
        [path] => {
            extension(Path::new(path), "uf2")?;
            Some(Path::new(path))
        }
        [] if !verify => None,
        _ => return Err(super::USAGE.into()),
    };
    extension(Path::new(yaml), "yaml")?;
    extension(Path::new(bin), "bin")?;
    let Board { target, spare } =
        descriptor(std::str::from_utf8(&read(File::open(yaml)?, 8192)?)?)?;
    let origin = integer(
        "link-origin",
        &Yaml::from_str(origin.to_str().ok_or("invalid link-origin")?),
    )?;
    if origin != target.flash.start {
        return Err(format!(
            "link-origin {origin:#x} differs from application_start {:#x}",
            target.flash.start
        )
        .into());
    }
    let bytes = read(File::open(bin)?, target.flash.len())?;
    if bytes.starts_with(b"\x7fELF") || bytes.starts_with(b"UF2\nWQ]\x9e") {
        return Err("expected a raw linked flash binary, received ELF or UF2".into());
    }
    if bytes.iter().all(|&b| b == 0) || bytes.iter().all(|&b| b == 0xff) {
        return Err("refusing a blank application binary".into());
    }
    let check = |file: &[u8]| {
        match &spare {
            Some(range) => target.verify_rp2350_e10(&bytes, file, range.clone()),
            None => target.verify(&bytes, file),
        }
        .map_err(explain)
    };
    let blocks = bytes.len().div_ceil(256) + usize::from(spare.is_some());
    let check_disk = |file| -> Result<()> {
        check(&read(file, blocks * 512)?)?;
        Ok(())
    };
    let action = if verify {
        check_disk(File::open(path.unwrap())?)?;
        "Verified"
    } else {
        let output = match &spare {
            Some(range) => target.encode_rp2350_e10(&bytes, range.clone()),
            None => target.encode(&bytes),
        }
        .map_err(explain)?;
        check(&output)?;
        if let Some(path) = path {
            let mut file = File::options()
                .create_new(true)
                .read(true)
                .write(true)
                .open(path)?;
            file.write_all(&output)?;
            file.sync_all()?;
            drop(output);
            check_disk(file)?;
            "Exported and verified"
        } else {
            "Validated in memory"
        }
    };
    println!(
        "{action} {:?}, {} bytes at {origin:#010x}, {blocks} UF2 blocks",
        target.family,
        bytes.len()
    );
    if let Some(range) = spare {
        println!(
            "RP2350-E10 uses reserved erase sector {:#010x}..{:#010x}",
            range.start, range.end
        );
    }
    Ok(())
}
