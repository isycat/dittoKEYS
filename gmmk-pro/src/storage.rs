//! Power-loss recovery for a board-specific VIA map. The backing store owns
//! placement, erase boundaries and the durable publication marker.
use super::{CELLS, Keyboard, valid_key, valid_tap};
use crate::{Board, COLS, ROWS};

const HEADER: usize = 12;
const fn magic(revision: u8) -> [u8; 4] {
    [b'G', b'P', b'0' + revision, 1]
}
const fn turns(layers: usize) -> usize {
    HEADER + 2 * CELLS * layers
}
const fn parents(layers: usize) -> usize {
    turns(layers) + 4 * layers
}
const fn check(layers: usize) -> usize {
    parents(layers) + layers
}
/// Slot size in bytes for a particular layer count.
pub const fn record_len(layers: usize) -> usize {
    check(layers) + 4
}
pub type Record<const N: usize = { record_len(3) }> = [u8; N];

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
pub trait Storage<const N: usize = { record_len(3) }> {
    type Error;
    fn read(&mut self, slot: Slot, out: &mut Record<N>) -> Result<State, Self::Error>;
    /// Invalidate the target marker before changing any of its bytes.
    fn stage(&mut self, slot: Slot, data: &Record<N>) -> Result<(), Self::Error>;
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
const fn layout<B: Board<L>, const L: usize>() -> u32 {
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
    while i < B::KEYS.len() {
        ids[B::KEYS[i].index] = hash(B::KEYS[i].id);
        i += 1;
    }
    let mut id = ((ROWS as u32) << 16) | COLS as u32;
    i = 0;
    while i < CELLS {
        id = (id ^ ids[i]).wrapping_mul(16777619);
        i += 1;
    }
    i = 0;
    while i < L {
        id = (id ^ hash(B::DEFAULT.layers[i].name)).wrapping_mul(16777619);
        i += 1;
    }
    id
}

fn word(r: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(r[at..at + 4].try_into().unwrap())
}
fn codes(data: &[u8]) -> impl Iterator<Item = u16> + '_ {
    data.as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_be_bytes)
}

fn valid<B: Board<L>, const L: usize>(r: &[u8]) -> bool {
    if !codes(&r[HEADER..turns(L)]).all(valid_key::<B, L>)
        || !codes(&r[turns(L)..parents(L)]).all(valid_tap)
        || r[parents(L)] != 0
    {
        return false;
    }
    // Validate the complete graph independent of the currently loaded one.
    let mut layers = B::DEFAULT.layers;
    for layer in &mut layers {
        layer.parent = 0;
    }
    let mut graph = keyboard_core::Keymap::<L, 0> {
        layers,
        keys: [[]; L],
    };
    (1..L).all(|i| graph.set_parent(i, usize::from(r[parents(L) + i])))
}

fn latest<B: Board<L>, const L: usize, const N: usize, S: Storage<N>>(
    store: &mut S,
    out: &mut Record<N>,
) -> Result<Option<Slot>, Error<S::Error>> {
    const {
        assert!(N == record_len(L));
    }
    let mut selected = None;
    let mut damaged = false;
    for slot in [Slot::A, Slot::B] {
        let mut bytes = [0; N];
        if store.read(slot, &mut bytes).map_err(Error::Io)? != State::Committed {
            continue;
        }
        if checksum(&bytes[..check(L)]) != word(&bytes, check(L)) {
            damaged = true;
            continue;
        }
        if bytes[..4] != magic(B::REVISION)
            || word(&bytes, 4) != const { layout::<B, L>() }
            || !valid::<B, L>(&bytes)
        {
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

impl<B: Board<L>, const L: usize> Keyboard<B, L> {
    /// Accepted writes and parent edits schedule a save. Reads and rejected
    /// writes do not. A save compares actual bytes to skip redundant writes.
    pub fn pending_save(&self) -> bool {
        self.pending_save
    }

    /// Restore at startup before scanning. Returns false for a fresh store.
    /// No map, knob or parent is changed until the entire record validates.
    pub fn restore<const N: usize, S: Storage<N>>(
        &mut self,
        store: &mut S,
    ) -> Result<bool, Error<S::Error>> {
        let mut r = [0; N];
        if latest::<B, L, N, S>(store, &mut r)?.is_none() {
            return Ok(false);
        }
        // Restore binding names and semantics using the same VIA lookup as
        // live edits. Keep the report queue and debounce state out of storage.
        let mut packet = [0; 32];
        packet[0] = 0x13;
        for (i, chunk) in r[HEADER..turns(L)].chunks(28).enumerate() {
            packet[1..3].copy_from_slice(&((i * 28) as u16).to_be_bytes());
            packet[3] = chunk.len() as u8;
            packet[4..4 + chunk.len()].copy_from_slice(chunk);
            keyboard_core::via::handle(&mut self.map, &B::DEFAULT, COLS, &mut packet);
        }
        for (dst, code) in self
            .knob
            .0
            .iter_mut()
            .flatten()
            .zip(codes(&r[turns(L)..parents(L)]))
        {
            *dst = code;
        }
        for (i, layer) in self.map.layers.iter_mut().enumerate() {
            layer.parent = usize::from(r[parents(L) + i]);
        }
        self.pending_save = false;
        Ok(true)
    }

    /// Call during an application-selected idle period. Returns true only
    /// for a new verified commit. Retrying after a lost reply is safe.
    pub fn save<const N: usize, S: Storage<N>>(
        &mut self,
        store: &mut S,
    ) -> Result<bool, Error<S::Error>> {
        let mut previous = [0; N];
        let current = latest::<B, L, N, S>(store, &mut previous)?;
        let mut next = [0; N];
        next[..4].copy_from_slice(&magic(B::REVISION));
        next[4..8].copy_from_slice(&const { layout::<B, L>() }.to_le_bytes());
        next[8..12].copy_from_slice(&word(&previous, 8).wrapping_add(1).to_le_bytes());
        let keys = self.map.keys.iter().flatten().map(|b| b.code);
        let turn_codes = self.knob.0.iter().flatten().copied();
        for (dst, code) in next[HEADER..parents(L)]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(keys.chain(turn_codes))
        {
            *dst = code.to_be_bytes();
        }
        for (i, layer) in self.map.layers.iter().enumerate() {
            next[parents(L) + i] = layer.parent as u8;
        }
        if current.is_some() && next[HEADER..check(L)] == previous[HEADER..check(L)] {
            self.pending_save = false;
            return Ok(false);
        }
        if !valid::<B, L>(&next) {
            return Err(Error::Incompatible);
        }
        let crc = checksum(&next[..check(L)]);
        next[check(L)..].copy_from_slice(&crc.to_le_bytes());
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
