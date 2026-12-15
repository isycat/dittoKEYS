//! A single fixed-length slot in application flash for offline configuration.
//! Never used to overwrite a saved keyboard snapshot.
use crate::{Config, SIZE, protocol::digest};

const HEADER: usize = 32;
const LEN: usize = HEADER + SIZE;
const EMPTY: [u8; LEN] = {
    let mut slot = [0; LEN];
    let mut i = 0;
    while i < 16 {
        slot[i] = b"dittoKEYS-init01"[i];
        i += 1;
    }
    let identity = [
        crate::persistence::LAYOUT,
        digest(include_bytes!("../features.yaml")),
        digest(include_bytes!("../keymap.yaml")),
    ];
    i = 0;
    while i < 12 {
        slot[16 + i] = identity[i / 4].to_le_bytes()[i % 4];
        i += 1;
    }
    slot
};

#[cfg(target_os = "none")]
#[unsafe(link_section = ".rodata.ditto_defaults")]
static SLOT: [u8; LEN] = EMPTY;

#[cfg(target_os = "none")]
#[inline(never)]
pub fn initialize(c: &mut Config) -> bool {
    // The slot may have been populated after linking. Read directly from
    // the immutable static so LTO cannot substitute the pre-link initializer.
    let mut slot = [0u8; LEN];
    for (i, dst) in slot.iter_mut().enumerate() {
        // SAFETY: i is bounded by the identically sized byte array.
        *dst = unsafe { SLOT.as_ptr().add(i).read_volatile() };
    }
    load(c, &slot)
}

fn load(c: &mut Config, slot: &[u8]) -> bool {
    // Keep a digest for validation, so the linker stores the slot marker
    // exactly once even with constant merging disabled.
    const EXPECTED: u32 = digest(EMPTY.split_at(28).0);
    if slot.len() != LEN || digest(&slot[..28]) != EXPECTED {
        return false;
    }
    if slot[28..].iter().all(|&b| b == 0) {
        return true;
    }
    let data = &slot[HEADER..];
    slot[28..HEADER] == digest(data).to_le_bytes() && c.restore_or_default(data)
}

/// Call only on a trusted, bundled binary. Never search imported files for
/// writable regions. The slot identity and checksum are not authentication.
#[cfg(not(target_os = "none"))]
pub fn populate(image: &mut [u8], config: &Config) -> Result<(), &'static str> {
    let mut offsets = image
        .windows(LEN)
        .enumerate()
        .filter(|(_, part)| part.starts_with(&EMPTY[..16]));
    let (offset, slot) = offsets
        .next()
        .ok_or("Firmware lacks a first-boot settings slot.")?;
    if offsets.next().is_some() || slot != EMPTY {
        return Err("Firmware has ambiguous, incompatible or populated defaults.");
    }
    let payload = config
        .encode()
        .ok_or("Settings exceed firmware capacity.")?;
    let mut candidate = EMPTY;
    candidate[28..HEADER].copy_from_slice(&digest(&payload).to_le_bytes());
    candidate[HEADER..].copy_from_slice(&payload);
    let mut check = Config::default();
    if !load(&mut check, &candidate) || check.encode() != Some(payload) {
        return Err("Settings failed a firmware round trip.");
    }
    image[offset..offset + LEN].copy_from_slice(&candidate);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_unique_unmodified_slot_can_receive_defaults() {
        let mut image = [0xa5; 2 * LEN + 16];
        image[8..8 + LEN].copy_from_slice(&EMPTY);
        image[8 + LEN..8 + 2 * LEN].copy_from_slice(&EMPTY);
        let mut edited = Config::default();
        edited.fps = 47;
        edited.nkro = true;
        edited.game.active = true;
        let mut c = Config::default();
        assert!(load(&mut c, &EMPTY));
        assert_eq!(c, Config::default());
        assert!(populate(&mut image, &edited).is_err());
        image[8 + LEN..].fill(0xa5);
        populate(&mut image, &edited).unwrap();
        assert!(populate(&mut image, &edited).is_err());
        assert!(
            image[..8]
                .iter()
                .chain(&image[8 + LEN..])
                .all(|&b| b == 0xa5)
        );
        assert!(load(&mut c, &image[8..8 + LEN]));
        assert_eq!(c.fps, 47);
        assert!(c.nkro && !c.game.active);
        image[8 + HEADER + 100] ^= 1;
        assert!(!load(&mut c, &image[8..8 + LEN]));
    }
}
