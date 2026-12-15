//! The wire format uses the descriptor's group order. Flash also records the
//! name keys so a rebuilt firmware can safely assign new positions.
use crate::{Config, REMAP_IDS, RENAMES, SETTINGS_SCHEMA, SIZE};

// Hash switch IDs in electrical order. YAML formatting, key order and
// geometry edits should never invalidate saved settings.
pub const LAYOUT: u32 = {
    let mut ids = [0u32; crate::ROWS * crate::COLS];
    let mut i = 0;
    while i < crate::KEYS.len() {
        let key = crate::KEYS[i];
        ids[key.index] = crate::protocol::digest(key.id.as_bytes());
        i += 1;
    }
    let mut hash = crate::COLS as u32;
    i = 0;
    while i < ids.len() {
        hash = (hash ^ ids[i]).wrapping_mul(16777619);
        i += 1;
    }
    i = 0;
    while i < crate::DEFAULT.layers.len() {
        hash = (hash ^ crate::protocol::digest(crate::DEFAULT.layers[i].name.as_bytes()))
            .wrapping_mul(16777619);
        i += 1;
    }
    hash
};
const HEADER: usize = 8;
pub const CAPACITY: usize = SIZE + HEADER + 32 * 2;
#[cfg(target_os = "none")]
const _: () = assert!(CAPACITY <= crate::board::mcu::storage::CAPACITY);

#[inline(never)]
pub fn save(snapshot: &[u8], write: impl FnOnce(&[u8]) -> bool) -> bool {
    if snapshot.len() != SIZE {
        return false;
    }
    let mut record = [0; CAPACITY];
    record[..SIZE].copy_from_slice(snapshot);
    let meta = &mut record[SIZE..];
    meta[..4].copy_from_slice(&[b'R', 1, SETTINGS_SCHEMA, REMAP_IDS.len() as u8]);
    meta[4..8].copy_from_slice(&LAYOUT.to_le_bytes());
    for (dst, id) in meta[HEADER..].chunks_exact_mut(2).zip(REMAP_IDS) {
        dst.copy_from_slice(&id.to_le_bytes());
    }
    write(&record[..SIZE + HEADER + 2 * REMAP_IDS.len()])
}

fn remap(
    old: u32,
    keys: &[u16],
    schema: u8,
    moves: &[(u8, u16, u16)],
    current: &[u16],
    mut defaults: u32,
) -> Option<u32> {
    let mut seen = 0;
    for (i, &key) in keys.iter().enumerate() {
        let mut id = key;
        for &(version, from, to) in moves {
            if version > schema && id == from {
                id = to;
            }
        }
        if let Some(index) = current.iter().position(|&k| k == id) {
            let bit = 1u32 << index;
            if seen & bit != 0 {
                return None;
            }
            seen |= bit;
            defaults = (defaults & !bit) | (((old >> i) & 1) << index);
        }
    }
    Some(defaults)
}

fn load(c: &mut Config, record: &[u8]) -> Option<()> {
    let (snapshot, meta) = record.split_at_checked(SIZE)?;
    let mut ids = [0u16; 32];
    let (keys, version) = if meta.is_empty() {
        // Original v1 packed snapshots used this exact YAML order.
        let legacy = [
            "ctrl_pgup_pgdn",
            "home_end",
            "ctrl_arrows",
            "alt_arrows",
            "tab_arrows",
        ];
        for (dst, name) in ids.iter_mut().zip(legacy) {
            *dst = crate::protocol::digest(name.as_bytes()) as u16;
        }
        (&ids[..legacy.len()], 1)
    } else {
        let (header, bytes) = meta.split_at_checked(HEADER)?;
        let n = usize::from(header[3]);
        if header[..2] != [b'R', 1]
            || !(1..=SETTINGS_SCHEMA).contains(&header[2])
            || header[4..] != LAYOUT.to_le_bytes()
            || bytes.len() != 2 * n
        {
            return None;
        }
        let keys = ids.get_mut(..n)?;
        for (dst, src) in keys.iter_mut().zip(bytes.chunks_exact(2)) {
            *dst = u16::from_le_bytes([src[0], src[1]]);
        }
        (&*keys, header[2])
    };
    c.read_snapshot(snapshot)?;
    c.settings.groups = remap(
        c.settings.groups,
        keys,
        version,
        RENAMES,
        REMAP_IDS,
        crate::SETTINGS.groups,
    )?;
    Some(())
}
#[inline(never)]
pub fn restore(c: &mut Config, record: &[u8]) -> bool {
    *c = Config::default();
    if load(c, record).is_some() {
        true
    } else {
        *c = Config::default();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reorder_add_remove_and_rename() {
        let moves = [(2, 11, 12), (3, 12, 13)];
        assert_eq!(
            remap(5, &[11, 22, 33], 1, &moves, &[22, 13, 44], 5),
            Some(6)
        );
        assert_eq!(remap(1, &[11, 13], 1, &moves, &[13], 0), None);
        assert_eq!(remap(1, &[11], 3, &moves, &[13], 0), Some(0));
    }
    #[test]
    fn upgrade_round_trip_and_refuse_unknown_records() {
        let mut c = Config::default();
        c.settings.groups = 10;
        c.vbus_at_5v = 2500;
        let old = c.encode().unwrap();
        let mut live = Config::default();
        assert!(restore(&mut live, &old));
        assert_eq!(live, c);
        assert!(save(&old, |record| {
            assert!(restore(&mut live, record));
            assert_eq!(live, c);
            for end in SIZE + 1..record.len() {
                assert!(!restore(&mut live, &record[..end]));
            }
            let mut other = [0; CAPACITY];
            let data = &mut other[..record.len()];
            for index in [SIZE + 2, SIZE + 4] {
                data.copy_from_slice(record);
                data[index] = data[index].wrapping_add(1);
                assert!(!restore(&mut live, data));
                assert_eq!(live, Config::default());
            }
            true
        }));
    }
}
