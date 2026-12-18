//! Board flash limits shared by the editor, matrix compiler and UF2 tools.
//! These declarations never authorize writes or imply a bootable binary.
use std::{collections::BTreeMap, ops::Range};
use yaml_rust::Yaml;

type Result<T> = std::result::Result<T, String>;
const XIP: u32 = 0x1000_0000;
const SECTOR: u32 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Rp2040,
    Rp2350ArmSecure,
    Rp2350ArmNonSecure,
    Rp2350RiscV,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Flash {
    pub family: Family,
    pub application: Range<u32>,
    pub spare: Option<Range<u32>>,
}

const FIELDS: [&str; 5] = [
    "family",
    "flash_bytes",
    "application_start",
    "application_end",
    "rp2350_e10",
];

/// Accept a complete board or a legacy standalone UF2 mapping.
pub fn parse(source: &str) -> Result<Flash> {
    let board = crate::build::document(source)?;
    if board["chip"].is_badvalue() && board["uf2"].is_badvalue() {
        return geometry(&board);
    }
    let flash = for_board(&board)?.ok_or("missing uf2 section in board.yaml")?;
    crate::available_pins(&board)?;
    Ok(flash)
}

/// Scanner-only boards need no flash geometry. If present, UF2 must be
/// complete, unambiguous and consistent with the physical chip.
pub(super) fn for_board(board: &Yaml) -> Result<Option<Flash>> {
    if FIELDS.iter().any(|key| !board[*key].is_badvalue()) {
        return Err("keep all flash settings together under uf2".into());
    }
    if board["uf2"].is_badvalue() {
        return Ok(None);
    }
    let flash = geometry(&board["uf2"])?;
    let expected = if flash.family == Family::Rp2040 {
        "rp2040"
    } else {
        "rp2350"
    };
    if board["chip"].as_str() != Some(expected) {
        return Err(format!("UF2 family requires chip {expected}"));
    }
    Ok(Some(flash))
}

fn integer(name: &str, value: &Yaml) -> Result<u32> {
    value
        .as_i64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(|| format!("{name} must be an unsigned 32-bit integer"))
}

fn geometry(node: &Yaml) -> Result<Flash> {
    let mut fields = BTreeMap::new();
    for (key, value) in node.as_hash().ok_or("expected UF2 mapping")? {
        let name = key.as_str().ok_or("expected a scalar field name")?;
        if matches!(value, Yaml::Array(_) | Yaml::Hash(_)) {
            return Err(format!("expected a scalar value for {name}"));
        }
        fields.insert(name, value.clone());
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
        return Err(format!("unexpected field {key}"));
    }
    Ok(Flash {
        family,
        application: start..end,
        spare,
    })
}
