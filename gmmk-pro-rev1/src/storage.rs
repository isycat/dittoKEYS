//! Power-loss recovery for the rev1 ANSI VIA map. The backing store owns
//! placement, erase boundaries and the durable publication marker.
use super::{CELLS, Keyboard, valid_key, valid_tap};
use crate::{COLS, DEFAULT, ENCODER, KEYS, ROWS};

const LAYERS: usize = ENCODER.len();
const MAGIC: &[u8; 4] = b"GP1\x01";
const HEADER: usize = 12;
const TURNS: usize = HEADER + 2 * CELLS * LAYERS;
const PARENTS: usize = TURNS + 4 * LAYERS;
const CHECK: usize = PARENTS + LAYERS;
pub type Record = [u8; CHECK + 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Empty,
    Staged,
    Committed,
}

/// Each slot is independent. A failed operation may leave the target
/// unchanged or staged. Commit may have succeeded despite a lost reply.
/// Reads must return durable bytes, including for a staged record. Treat
/// an interrupted marker as staged and report unreadable media as errors.
pub trait Storage {
    type Error;
    fn read(&mut self, slot: Slot, out: &mut Record) -> Result<State, Self::Error>;
    /// Invalidate the target marker before changing any of its bytes.
    fn stage(&mut self, slot: Slot, data: &Record) -> Result<(), Self::Error>;
    /// Publish the staged bytes without touching the other slot.
    fn commit(&mut self, slot: Slot) -> Result<(), Self::Error>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error<E> {
    Io(E),
    Corrupt,
    Incompatible,
    Ambiguous,
    Readback,
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

// The same identity scheme as the CTRL: electrical order and layer names
// matter, YAML formatting and keycap coordinates do not.
const LAYOUT: u32 = {
    const fn hash(s: &str) -> u32 {
        let bytes = s.as_bytes();
        let mut h = 2166136261u32;
        let mut i = 0;
        while i < bytes.len() {
            h = (h ^ bytes[i] as u32).wrapping_mul(16777619);
            i += 1;
        }
        h
    }
    let mut ids = [0; CELLS];
    let mut i = 0;
    while i < KEYS.len() {
        ids[KEYS[i].index] = hash(KEYS[i].id);
        i += 1;
    }
    let mut id = ((ROWS as u32) << 16) | COLS as u32;
    i = 0;
    while i < CELLS {
        id = (id ^ ids[i]).wrapping_mul(16777619);
        i += 1;
    }
    i = 0;
    while i < LAYERS {
        id = (id ^ hash(DEFAULT.layers[i].name)).wrapping_mul(16777619);
        i += 1;
    }
    id
};

fn word(r: &Record, at: usize) -> u32 {
    u32::from_le_bytes(r[at..at + 4].try_into().unwrap())
}
fn codes(data: &[u8]) -> impl Iterator<Item = u16> + '_ {
    data.as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
}

fn valid(r: &Record) -> bool {
    if !codes(&r[HEADER..TURNS]).all(valid_key)
        || !codes(&r[TURNS..PARENTS]).all(valid_tap)
        || r[PARENTS] != 0
    {
        return false;
    }
    // Validate the complete graph independent of the currently loaded one.
    let mut layers = DEFAULT.layers;
    for layer in &mut layers {
        layer.parent = 0;
    }
    let mut graph = keyboard_core::Keymap::<LAYERS, 0> {
        layers,
        keys: [[]; LAYERS],
    };
    (1..LAYERS).all(|i| graph.set_parent(i, usize::from(r[PARENTS + i])))
}

fn latest<S: Storage>(store: &mut S, out: &mut Record) -> Result<Option<Slot>, Error<S::Error>> {
    let mut selected = None;
    let mut damaged = false;
    for slot in [Slot::A, Slot::B] {
        let mut bytes = [0; CHECK + 4];
        if store.read(slot, &mut bytes).map_err(Error::Io)? != State::Committed {
            continue;
        }
        if checksum(&bytes[..CHECK]) != word(&bytes, CHECK) {
            damaged = true;
            continue;
        }
        if &bytes[..4] != MAGIC || word(&bytes, 4) != LAYOUT || !valid(&bytes) {
            return Err(Error::Incompatible);
        }
        if selected.is_some() {
            // Alternating commits leave precisely adjacent sequence numbers,
            // including the wrap from u32::MAX to zero.
            match word(&bytes, 8).wrapping_sub(word(out, 8)) {
                1 => {}
                u32::MAX => continue,
                _ => return Err(Error::Ambiguous),
            }
        }
        *out = bytes;
        selected = Some(slot);
    }
    if damaged && selected.is_none() {
        return Err(Error::Corrupt);
    }
    Ok(selected)
}

impl Keyboard {
    /// Accepted writes and parent edits schedule a save. Reads and rejected
    /// writes do not. A save compares actual bytes to skip redundant writes.
    pub fn pending_save(&self) -> bool {
        self.pending_save
    }

    /// Restore at startup before scanning. Returns false for a fresh store.
    /// No map, knob or parent is changed until the entire record validates.
    pub fn restore<S: Storage>(&mut self, store: &mut S) -> Result<bool, Error<S::Error>> {
        let mut r = [0; CHECK + 4];
        if latest(store, &mut r)?.is_none() {
            return Ok(false);
        }
        // Restore binding names and semantics using the same VIA lookup as
        // live edits. Keep the report queue and debounce state out of storage.
        let mut packet = [0; 32];
        packet[0] = 0x13;
        for (i, chunk) in r[HEADER..TURNS].chunks(28).enumerate() {
            packet[1..3].copy_from_slice(&((i * 28) as u16).to_be_bytes());
            packet[3] = chunk.len() as u8;
            packet[4..4 + chunk.len()].copy_from_slice(chunk);
            keyboard_core::via::handle(&mut self.map, &DEFAULT, COLS, &mut packet);
        }
        for (dst, code) in self
            .knob
            .0
            .iter_mut()
            .flatten()
            .zip(codes(&r[TURNS..PARENTS]))
        {
            *dst = code;
        }
        for (i, layer) in self.map.layers.iter_mut().enumerate() {
            layer.parent = usize::from(r[PARENTS + i]);
        }
        self.pending_save = false;
        Ok(true)
    }

    /// Call during an application-selected idle period. Returns true only
    /// for a new verified commit. Retrying after a lost reply is safe.
    pub fn save<S: Storage>(&mut self, store: &mut S) -> Result<bool, Error<S::Error>> {
        let mut previous = [0; CHECK + 4];
        let current = latest(store, &mut previous)?;
        let mut next = [0; CHECK + 4];
        next[..4].copy_from_slice(MAGIC);
        next[4..8].copy_from_slice(&LAYOUT.to_le_bytes());
        next[8..12].copy_from_slice(&word(&previous, 8).wrapping_add(1).to_le_bytes());
        let keys = self.map.keys.iter().flatten().map(|b| b.code);
        let turns = self.knob.0.iter().flatten().copied();
        for (dst, code) in next[HEADER..PARENTS]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(keys.chain(turns))
        {
            *dst = code.to_be_bytes();
        }
        for (i, layer) in self.map.layers.iter().enumerate() {
            next[PARENTS + i] = layer.parent as u8;
        }
        if current.is_some() && next[HEADER..CHECK] == previous[HEADER..CHECK] {
            self.pending_save = false;
            return Ok(false);
        }
        if !valid(&next) {
            return Err(Error::Incompatible);
        }
        let crc = checksum(&next[..CHECK]);
        next[CHECK..].copy_from_slice(&crc.to_le_bytes());
        let target = if current == Some(Slot::A) {
            Slot::B
        } else {
            Slot::A
        };
        store.stage(target, &next).map_err(Error::Io)?;
        for expected in [State::Staged, State::Committed] {
            if expected == State::Committed {
                store.commit(target).map_err(Error::Io)?;
            }
            if store.read(target, &mut previous).map_err(Error::Io)? != expected || previous != next
            {
                return Err(Error::Readback);
            }
        }
        self.pending_save = false;
        Ok(true)
    }
}
