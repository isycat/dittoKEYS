use super::*;
use gmmk_pro_rev1::runtime::storage::{Error, Record, Slot, State, Storage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    Cut(usize),
    Read,
    BeforeCommit,
    LostReply,
    WrongStage,
    WrongCommit,
}

#[derive(Clone)]
struct Memory {
    slots: [(State, Record); 2],
    fault: Fault,
    writes: usize,
    commits: usize,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            slots: [(State::Empty, [0; size_of::<Record>()]); 2],
            fault: Fault::None,
            writes: 0,
            commits: 0,
        }
    }
}
impl Storage for Memory {
    type Error = Fault;
    fn read(&mut self, slot: Slot, bytes: &mut Record) -> Result<State, Fault> {
        if self.fault == Fault::Read {
            return Err(self.fault);
        }
        let (state, data) = &self.slots[slot as usize];
        *bytes = *data;
        Ok(*state)
    }
    fn stage(&mut self, slot: Slot, data: &Record) -> Result<(), Fault> {
        self.writes += 1;
        let (status, target) = &mut self.slots[slot as usize];
        *status = State::Staged;
        if let Fault::Cut(n) = self.fault {
            target[..n].copy_from_slice(&data[..n]);
            return Err(self.fault);
        }
        *target = *data;
        if self.fault == Fault::WrongStage {
            target[40] ^= 1;
        }
        Ok(())
    }
    fn commit(&mut self, slot: Slot) -> Result<(), Fault> {
        self.commits += 1;
        let (status, target) = &mut self.slots[slot as usize];
        assert_eq!(*status, State::Staged);
        if self.fault == Fault::BeforeCommit {
            return Err(self.fault);
        }
        *status = State::Committed;
        if self.fault == Fault::WrongCommit {
            target[50] ^= 1;
        }
        if self.fault == Fault::LostReply {
            return Err(self.fault);
        }
        Ok(())
    }
}
fn edit(r: &mut Rig, code: u8) {
    let i = index("a");
    assert_eq!(
        r.via(&[5, 0, (i / COLS) as u8, (i % COLS) as u8, 0, code])[0],
        5
    );
    assert_eq!(r.via(&[0x15, 0, 0, 1, 1, code + 1])[0], 0x15);
    assert!(r.keys.pending_save());
}
fn expect_map(r: &mut Rig, code: u8) {
    let i = index("a");
    assert_eq!(
        &r.via(&[4, 0, (i / COLS) as u8, (i % COLS) as u8])[4..6],
        &[0, code]
    );
    assert_eq!(&r.via(&[0x14, 0, 0, 1])[4..6], &[1, code + 1]);
}
fn boot(store: &mut Memory, code: u8) {
    let mut r = rig();
    assert_eq!(r.keys.restore(store), Ok(true));
    expect_map(&mut r, code);
    assert!(!r.keys.pending_save());
}

#[test]
fn restored_via_map_drives_real_scan_and_knob_reports() {
    let mut store = Memory::default();
    let mut r = rig();
    assert_eq!(r.keys.restore(&mut store), Ok(false));
    edit(&mut r, 5);
    assert!(r.keys.set_parent(1, 2));
    assert_eq!(r.via(&[0x15, 2, 0, 0, 0, 0xab])[0], 0x15);
    let at = (index("esc") * 2 + 1) as u8;
    assert_eq!(r.via(&[0x13, 0, at, 1, 9])[0], 0x13);
    assert_eq!(r.keys.save(&mut store), Ok(true));
    assert!(!r.keys.pending_save());
    let mut r = rig();
    assert_eq!(r.keys.restore(&mut store), Ok(true));
    assert!(!r.keys.set_parent(2, 1)); // restored 1 -> 2, no cycle allowed
    assert_eq!(&r.via(&[0x14, 2, 0, 0])[4..6], &[0, 0xab]);
    assert_eq!(r.via(&[0x12, 0, at, 1])[4], 9);
    assert_eq!(r.via(&[0x15, 1, 0, 1, 0x7c, 0])[0], 255);
    assert_eq!(r.via(&[5, 99, 0, 0, 0, 8])[0], 255);
    assert!(!r.keys.pending_save());
    r.change("a", true);
    r.turn(true);
    r.change("a", false);
    for (n, p) in [
        key(0, 5, 0),
        key(1, 5, 0),
        key(1, 5, 6),
        key(1, 5, 0),
        key(0, 5, 0),
        key(0, 0, 0),
    ]
    .into_iter()
    .enumerate()
    {
        r.expect(100 + 6 * n as u32, p);
    }
    r.idle(150);
    edit(&mut r, 5);
    assert_eq!(r.keys.save(&mut store), Ok(false));
    assert!(!r.keys.pending_save());
    assert_eq!(store.writes, 1);
    assert_eq!(r.via(&[6])[0], 6);
    assert!(r.keys.pending_save());
    assert_eq!(r.keys.save(&mut store), Ok(true));
    let mut reset = rig();
    assert_eq!(reset.keys.restore(&mut store), Ok(true));
    assert_eq!(&reset.via(&[0x14, 0, 0, 1])[4..6], &[0, 0xa9]);
    reset.change("a", true);
    reset.expect(0, key(0, 4, 0));
    assert!(!reset.keys.set_parent(2, 1)); // VIA resets keys and turns only
}

fn saved() -> (Rig, Memory) {
    let mut r = rig();
    let mut store = Memory::default();
    for code in [5, 7] {
        edit(&mut r, code);
        assert_eq!(r.keys.save(&mut store), Ok(true));
    }
    edit(&mut r, 9);
    (r, store)
}

#[test]
fn every_interrupted_prefix_keeps_the_previous_generation() {
    let (mut r, base) = saved();
    for n in 0..=size_of::<Record>() {
        let mut store = base.clone();
        store.fault = Fault::Cut(n);
        assert_eq!(r.keys.save(&mut store), Err(Error::Io(Fault::Cut(n))));
        assert!(r.keys.pending_save());
        assert_eq!(store.slots[1], base.slots[1]);
        boot(&mut store, 7);
    }
    let mut fresh = Memory {
        fault: Fault::Cut(10),
        ..Memory::default()
    };
    assert!(r.keys.save(&mut fresh).is_err());
    assert_eq!(rig().keys.restore(&mut fresh), Ok(false));
    fresh.fault = Fault::None;
    assert_eq!(r.keys.save(&mut fresh), Ok(true));
    boot(&mut fresh, 9);
}

#[test]
fn readback_faults_and_lost_replies_are_retryable() {
    for fault in [
        Fault::Read,
        Fault::WrongStage,
        Fault::BeforeCommit,
        Fault::WrongCommit,
        Fault::LostReply,
    ] {
        let (mut r, mut store) = saved();
        store.fault = fault;
        let expected = match fault {
            Fault::WrongStage | Fault::WrongCommit => Error::Readback,
            _ => Error::Io(fault),
        };
        assert_eq!(r.keys.save(&mut store), Err(expected));
        assert!(r.keys.pending_save());
        if fault == Fault::Read {
            assert_eq!(store.writes, 2);
        }
        if fault == Fault::WrongStage {
            assert_eq!(store.commits, 2);
        }
        store.fault = Fault::None;
        let published = fault == Fault::LostReply;
        boot(&mut store, if published { 9 } else { 7 });
        assert_eq!(r.keys.save(&mut store), Ok(!published));
        assert!(!r.keys.pending_save());
        boot(&mut store, 9);
    }
}

#[test]
fn every_corrupted_byte_falls_back_and_two_damaged_copies_stop_writes() {
    let (mut r, base) = saved();
    for i in 0..size_of::<Record>() {
        let mut store = base.clone();
        store.slots[1].1[i] ^= 1;
        boot(&mut store, 5);
    }
    let mut store = base;
    for (_, data) in &mut store.slots {
        data[4] ^= 1;
    }
    assert_eq!(r.keys.restore(&mut store), Err(Error::Corrupt));
    expect_map(&mut r, 9);
    assert!(r.keys.pending_save());
    assert_eq!(r.keys.save(&mut store), Err(Error::Corrupt));
    assert_eq!(store.writes, 2);
}

// Recompute CRC independently so invalid payloads reach semantic checks.
fn seal(bytes: &mut Record) {
    let at = bytes.len() - 4;
    let mut crc = u32::MAX;
    for byte in &bytes[..at] {
        for bit in 0..8 {
            let flip = (crc ^ (u32::from(*byte) >> bit)) & 1 != 0;
            crc >>= 1;
            if flip {
                crc ^= 0xedb88320;
            }
        }
    }
    bytes[at..].copy_from_slice(&(!crc).to_le_bytes());
}
#[test]
fn incompatible_records_never_partially_apply_or_get_overwritten() {
    let (mut r, base) = saved();
    let parents = size_of::<Record>() - 7;
    for (at, bad) in [
        (0, 0),
        (3, 2),
        (4, base.slots[1].1[4] ^ 1),
        (12, 0xff),
        (parents - 2, 0x7c),
        (parents, 1),
        (parents + 1, 1),
        (parents + 2, 3),
    ] {
        let mut store = base.clone();
        let data = &mut store.slots[1].1;
        data[at] = bad;
        seal(data);
        assert_eq!(r.keys.restore(&mut store), Err(Error::Incompatible));
        expect_map(&mut r, 9);
        assert!(r.keys.pending_save());
        assert_eq!(r.keys.save(&mut store), Err(Error::Incompatible));
        assert_eq!(store.writes, 2);
    }
}
#[test]
fn generation_wrap_selects_the_latest_and_unrelated_pairs_fail_closed() {
    let (mut r, mut store) = saved();
    for (slot, generation) in store.slots.iter_mut().zip([u32::MAX, 0]) {
        slot.1[8..12].copy_from_slice(&generation.to_le_bytes());
        seal(&mut slot.1);
    }
    boot(&mut store, 7);
    assert_eq!(r.keys.save(&mut store), Ok(true));
    boot(&mut store, 9);
    for generation in [1u32, 77] {
        store.slots[1].1[8..12].copy_from_slice(&generation.to_le_bytes());
        seal(&mut store.slots[1].1);
        assert_eq!(r.keys.restore(&mut store), Err(Error::Ambiguous));
        assert_eq!(r.keys.save(&mut store), Err(Error::Ambiguous));
    }
}
