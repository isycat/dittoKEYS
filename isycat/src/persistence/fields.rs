//! R2 packs the 12 switches and 91 optional-colour flags into 13 bytes.
//! This frees 90 bytes for name keys without shrinking the text/macro pool
//! or changing the native USB and VIA layouts.
use super::*;
use crate::{DEFAULT, FIELD_IDS};

const BASE: usize = 3 + 2 * (DEFAULT.layers.len() + DEFAULT.keys.len() * DEFAULT.keys[0].len()) + 4;
const FLAGS: usize = BASE + 39;
const COLOURS: usize = FLAGS + 12 + 6;
const TEXT: usize = COLOURS + 91 * 4;
const RGB: usize = FLAGS + 13 + 6;
const TAIL: usize = RGB + 91 * 3;
const _: () = assert!(TEXT - TAIL == 90);
const IDS: usize = SIZE - 90;

// The first 45 IDs occupy the freed bytes. The last three follow the
// layout header, immediately before the variable-length remap dictionary.
pub(super) const EXTRA: usize = 6;
pub(super) fn pack(snapshot: &[u8], data: &mut [u8]) -> Option<()> {
    data[..FLAGS].copy_from_slice(&snapshot[..FLAGS]);
    data[..2].copy_from_slice(b"D2");
    for i in 0..103 {
        let v = if i < 12 {
            snapshot[FLAGS + i]
        } else {
            snapshot[COLOURS + 4 * (i - 12)]
        };
        if v > 1 {
            return None;
        }
        data[FLAGS + i / 8] |= v << (i % 8);
    }
    data[FLAGS + 13..RGB].copy_from_slice(&snapshot[FLAGS + 12..COLOURS]);
    for (dest, src) in data[RGB..TAIL]
        .chunks_exact_mut(3)
        .zip(snapshot[COLOURS..TEXT].chunks_exact(4))
    {
        dest.copy_from_slice(&src[1..]);
    }
    data[TAIL..IDS].copy_from_slice(&snapshot[TEXT..]);
    let (main, meta) = data.split_at_mut(SIZE);
    for (dest, id) in main[IDS..]
        .chunks_exact_mut(2)
        .chain(meta[HEADER..HEADER + EXTRA].chunks_exact_mut(2))
        .zip(FIELD_IDS)
    {
        dest.copy_from_slice(&id.to_le_bytes());
    }
    Some(())
}

pub(super) fn unpack(record: &[u8], snapshot: &mut [u8; SIZE]) -> Option<[u16; 48]> {
    let (main, meta) = record.split_at_checked(SIZE)?;
    if main[..2] != *b"D2" || main[FLAGS + 12] & 128 != 0 {
        return None;
    }
    snapshot[..FLAGS].copy_from_slice(&main[..FLAGS]);
    snapshot[..2].copy_from_slice(b"DK");
    for i in 0..103 {
        let pos = if i < 12 {
            FLAGS + i
        } else {
            COLOURS + 4 * (i - 12)
        };
        snapshot[pos] = (main[FLAGS + i / 8] >> (i % 8)) & 1;
    }
    snapshot[FLAGS + 12..COLOURS].copy_from_slice(&main[FLAGS + 13..RGB]);
    for (dest, src) in snapshot[COLOURS..TEXT]
        .chunks_exact_mut(4)
        .zip(main[RGB..TAIL].chunks_exact(3))
    {
        dest[1..].copy_from_slice(src);
    }
    snapshot[TEXT..].copy_from_slice(&main[TAIL..IDS]);
    let mut keys = [0; 48];
    for (dest, src) in keys.iter_mut().zip(
        main[IDS..]
            .chunks_exact(2)
            .chain(meta.get(HEADER..HEADER + EXTRA)?.chunks_exact(2)),
    ) {
        *dest = u16::from_le_bytes([src[0], src[1]]);
    }
    Some(keys)
}

// Ranges of the scalar settings within one v1 wire snapshot. Texts and
// macros have variable lengths. Earlier firmware omitted later extensions.
fn offsets(bytes: &[u8; SIZE]) -> Option<[core::ops::Range<usize>; 48]> {
    let mut fields = core::array::from_fn(|_| 0..0);
    let mut pos = BASE;
    for (i, dest) in fields.iter_mut().enumerate().take(41) {
        let width = match i {
            0..=16 | 34 | 36 => 2,
            38..=40 => 4,
            _ => 1,
        };
        *dest = pos..pos + width;
        pos += width;
    }
    debug_assert_eq!(pos, COLOURS + 12);
    pos = TEXT;
    for _ in 0..32 {
        pos += 1 + usize::from(*bytes.get(pos)?);
    }
    if *bytes.get(pos)? == 0 {
        return Some(fields);
    }
    pos += 1 + 45 + 44 + 3;
    if *bytes.get(pos)? == 0 {
        return Some(fields);
    }
    pos += 1;
    for field in &mut fields[41..45] {
        *field = pos..pos + 1;
        pos += 1;
    }
    pos += 2 + usize::from(u16::from_le_bytes(
        bytes.get(pos..pos + 2)?.try_into().ok()?,
    ));
    if *bytes.get(pos)? != 0 {
        fields[45] = pos..pos + 1;
    }
    if *bytes.get(pos + 1)? != 0 {
        fields[46] = pos + 1..pos + 2;
    }
    bytes.get(pos + 2..pos + 4)?;
    fields[47] = pos + 2..pos + 4;
    Some(fields)
}

pub(super) struct Schema<'a> {
    pub version: u8,
    pub keys: &'a [u16; 48],
    pub renames: &'a [(u8, u16, u16)],
    pub conversions: &'a [Conversion],
}

impl Schema<'_> {
    fn convert(&self, mut key: u16, mut value: u32, version: u8) -> Option<(u16, u32)> {
        for step in (version..self.version).map(|v| v + 1) {
            if let Some(&(_, _, to)) = self
                .renames
                .iter()
                .find(|&&(v, id, _)| v == step && id == key)
            {
                key = to;
            }
            if let Some(&(_, _, mul, div, map)) = self
                .conversions
                .iter()
                .find(|&&(v, id, ..)| v == step && id == key)
            {
                value = if map.is_empty() {
                    u32::try_from((u64::from(value) * u64::from(mul)).checked_div(u64::from(div))?)
                        .ok()?
                } else {
                    map.iter().find(|&&(from, _)| from == value)?.1
                };
            }
        }
        Some((key, value))
    }

    #[inline(never)]
    pub(super) fn migrate(
        &self,
        snapshot: &mut [u8; SIZE],
        keys: &[u16; 48],
        version: u8,
        c: &Config,
    ) -> Option<()> {
        let fields = offsets(snapshot)?;
        let mut values = [None; 48];
        for (&key, range) in keys.iter().zip(&fields) {
            if key == 0 || range.is_empty() {
                continue;
            }
            let mut raw = [0; 4];
            raw[..range.len()].copy_from_slice(&snapshot[range.clone()]);
            let (id, n) = self.convert(key, u32::from_le_bytes(raw), version)?;
            let index = self.keys.iter().position(|&k| k == id)?;
            if values[index].replace(n).is_some() {
                return None;
            }
        }
        let defaults = c.encode()?;
        let initial = offsets(&defaults)?;
        for (i, range) in fields.into_iter().enumerate() {
            if range.is_empty() {
                if values[i].is_some() {
                    return None;
                }
                continue;
            }
            if let Some(value) = values[i] {
                let bytes = value.to_le_bytes();
                if bytes[range.len()..].iter().any(|&v| v != 0)
                    || (i == 45 || i == 46) && value == 0
                {
                    return None;
                }
                let n = range.len();
                snapshot[range].copy_from_slice(&bytes[..n]);
            } else {
                let value = &defaults[initial[i].clone()];
                if value.len() != range.len() {
                    return None;
                }
                snapshot[range].copy_from_slice(value);
            }
        }
        Some(())
    }
}
