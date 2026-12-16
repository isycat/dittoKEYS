//! The wire format uses the descriptor's group order. Flash also records the
//! name keys so a rebuilt firmware can safely assign new positions.
use crate::{Config, REMAP_IDS, RENAMES, SETTINGS_SCHEMA, SIZE};
mod fields;

/// Destination schema, setting key, multiplier, divisor, explicit value pairs.
pub type Conversion = (u8, u16, u32, u32, &'static [(u32, u32)]);
const SCHEMA: fields::Schema<'static> = fields::Schema {
    version: SETTINGS_SCHEMA,
    keys: &crate::FIELD_IDS,
    renames: crate::FIELD_RENAMES,
    conversions: crate::CONVERSIONS,
};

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
pub const CAPACITY: usize = SIZE + HEADER + fields::EXTRA + 32 * 2;
#[cfg(target_os = "none")]
const _: () = assert!(CAPACITY <= crate::board::mcu::storage::CAPACITY);

#[inline(never)]
pub fn save(snapshot: &[u8], write: impl FnOnce(&[u8]) -> bool) -> bool {
    if snapshot.len() != SIZE || &snapshot[..3] != b"DK\x01" {
        return false;
    }
    let mut record = [0; CAPACITY];
    if fields::pack(snapshot, &mut record).is_none() {
        return false;
    }
    let meta = &mut record[SIZE..];
    meta[..4].copy_from_slice(&[b'R', 2, SETTINGS_SCHEMA, REMAP_IDS.len() as u8]);
    meta[4..8].copy_from_slice(&LAYOUT.to_le_bytes());
    for (dst, id) in meta[HEADER + fields::EXTRA..]
        .chunks_exact_mut(2)
        .zip(REMAP_IDS)
    {
        dst.copy_from_slice(&id.to_le_bytes());
    }
    write(&record[..SIZE + HEADER + fields::EXTRA + 2 * REMAP_IDS.len()])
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

fn load(c: &mut Config, record: &[u8], schema: &fields::Schema<'_>) -> Option<()> {
    let (snapshot, meta) = record.split_at_checked(SIZE)?;
    let mut unpacked = [0; SIZE];
    let mut field_ids = crate::V1_FIELDS;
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
        if header[0] != b'R'
            || !(1..=schema.version).contains(&header[2])
            || header[4..] != LAYOUT.to_le_bytes()
        {
            return None;
        }
        let bytes = match header[1] {
            1 => bytes,
            2 => {
                field_ids = fields::unpack(record, &mut unpacked)?;
                bytes.get(fields::EXTRA..)?
            }
            _ => return None,
        };
        if bytes.len() != 2 * n {
            return None;
        }
        let keys = ids.get_mut(..n)?;
        for (dst, src) in keys.iter_mut().zip(bytes.chunks_exact(2)) {
            *dst = u16::from_le_bytes([src[0], src[1]]);
        }
        (&*keys, header[2])
    };
    if meta.get(1) != Some(&2) {
        unpacked.copy_from_slice(snapshot);
    }
    if version != schema.version || field_ids != *schema.keys {
        schema.migrate(&mut unpacked, &field_ids, version, c)?;
    }
    c.read_snapshot(&unpacked)?;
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
    if load(c, record, &SCHEMA).is_some() {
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

#[cfg(test)]
mod migration_tests {
    use super::*;
    use crate::{Text, V1_FIELDS, typing::Host};

    fn edited() -> Config {
        let mut c = Config::default();
        c.settings.hold_ms = 400;
        c.settings.groups = 9;
        c.settings.altgr_extra = false;
        c.light.speed = 123;
        c.light.hsv = [43, 177, 190];
        c.light.under_hsv = [74, 10, 95];
        c.light.caps = Some([0, 5, 85]);
        c.light.game = None;
        c.light.scroll = Some([13, 87, 198]);
        c.paint[87] = Some([34, 111, 250]);
        c.paint_slots[87] = 14;
        c.fps = 55;
        c.vbus_at_5v = 2478;
        c.game.led = false;
        c.map.keys[1][12] = crate::binding(0x04);
        c.texts[5] = Text::new("edited", "shifted").unwrap();
        c.macros.replace(2, b"old macro");
        c.timing.host = Host::Mac;
        c
    }

    #[test]
    fn legacy_snapshot_remap_only_record_and_packed_record_migrate_once() {
        let mut current = V1_FIELDS;
        current[1] = crate::protocol::digest(b"tap_hold.delay") as u16;
        let schema = fields::Schema {
            version: 3,
            keys: &current,
            renames: &[(2, V1_FIELDS[1], current[1])],
            conversions: &[
                (2, current[1], 2, 1, &[]),
                (3, current[1], 1, 4, &[]),
                (2, current[31], 1, 1, &[(0, 1), (1, 0)]),
                (3, current[45], 1, 1, &[(55, 65)]),
            ],
        };
        let old = edited();
        let raw = old.encode().unwrap();
        let mut expected = old.clone();
        expected.settings.hold_ms = 200;
        expected.game.led = true;
        expected.fps = 65;
        let check = |bytes: &[u8]| {
            let mut live = Config::default();
            load(&mut live, bytes, &schema).unwrap();
            assert_eq!(live, expected);
        };
        check(&raw);
        let mut r1 = [0; CAPACITY];
        r1[..SIZE].copy_from_slice(&raw);
        let h = &mut r1[SIZE..];
        h[..4].copy_from_slice(&[b'R', 1, 1, REMAP_IDS.len() as u8]);
        h[4..8].copy_from_slice(&LAYOUT.to_le_bytes());
        for (pair, id) in h[HEADER..].chunks_exact_mut(2).zip(REMAP_IDS) {
            pair.copy_from_slice(&id.to_le_bytes());
        }
        check(&r1[..SIZE + HEADER + 2 * REMAP_IDS.len()]);
        assert!(save(&raw, |bytes| {
            check(bytes);
            // Replaying the same record after a failed journal commit must
            // yield exactly the same settings, without compounding scaling.
            check(bytes);
            let mut live = Config::default();
            assert!(restore(&mut live, bytes));
            assert_eq!(live, old);
            true
        }));
        let mut now = expected.encode().unwrap();
        schema
            .migrate(&mut now, &current, 3, &Config::default())
            .unwrap();
        assert_eq!(Config::decode(&now), Some(expected));
    }

    #[test]
    fn absent_fields_inherit_defaults_and_user_edits_follow_names() {
        let old = edited();
        assert!(save(&old.encode().unwrap(), |record| {
            let mut changed = [0; CAPACITY];
            let bytes = &mut changed[..record.len()];
            bytes.copy_from_slice(record);
            let ids = &mut bytes[SIZE - 90..SIZE];
            // Two settings change position, two did not exist.
            for j in 0..2 {
                ids.swap(2 * 1 + j, 2 * 2 + j);
            }
            ids[2 * 31..2 * 32].fill(0);
            bytes[SIZE + HEADER..SIZE + HEADER + 2].fill(0);
            let mut expected = old.clone();
            core::mem::swap(
                &mut expected.settings.hold_ms,
                &mut expected.settings.dance_ms,
            );
            expected.game.led = Config::default().game.led;
            expected.fps = Config::default().fps;
            let mut live = Config::default();
            assert!(restore(&mut live, bytes));
            assert_eq!(live, expected);
            // Ambiguous and unknown IDs make the journal read-only.
            for id in [V1_FIELDS[0], 0xffff] {
                bytes[SIZE - 90 + 2..SIZE - 90 + 4].copy_from_slice(&id.to_le_bytes());
                assert!(!restore(&mut live, bytes));
                assert_eq!(live, Config::default());
            }
            true
        }));
    }

    #[test]
    fn failed_conversion_or_interrupted_upgrade_never_replaces_prior_record() {
        let old = edited().encode().unwrap();
        for change in [
            (2, V1_FIELDS[1], 1000, 1, &[] as &[(u32, u32)]),
            (2, V1_FIELDS[1], 1, 100, &[]),
            (2, V1_FIELDS[45], 1, 1, &[(50, 100)]),
        ] {
            let schema = fields::Schema {
                version: 2,
                keys: &V1_FIELDS,
                renames: &[],
                conversions: &[change],
            };
            assert!(load(&mut Config::default(), &old, &schema).is_none());
        }
        let mut live = Config::default();
        assert!(restore(&mut live, &old));
        assert!(!save(&live.encode().unwrap(), |record| {
            for end in 0..record.len() {
                assert!(!restore(&mut live, &record[..end]));
            }
            false
        }));
        assert!(restore(&mut live, &old));
        assert_eq!(live, edited());
    }
}
