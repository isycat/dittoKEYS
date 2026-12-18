//! Independent, in-memory Drop loader peer. Implements the normal-mode
//! grammar from Massdrop/mdloader mdloader_common.h and mdloader_win32.c,
//! and manual NVM commands from Microchip DS60001507F §§25.6 and 25.8.
//! No serial port, boot simulation or assumptions about USB write pacing.
use super::*;
use crate::update::tests::image;
use alloc::{vec, vec::Vec};
use core::task::{Context, Poll, Waker};

#[path = "auto_tests.rs"]
mod auto_tests;

const START: usize = 0x4000;
const SECTOR: usize = 8192;
const ROW: usize = 512;
const ORIGINAL: u16 = 0x0534; // Auto page write, nonzero wait states.
const MANUAL: u16 = (ORIGINAL & !0x30) | 0xc000;
const SERIAL: [u8; 16] = *b"test-unit-000001";

fn complete<T>(future: impl Future<Output = T>) -> T {
    let mut future = core::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("memory peer never yields"),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fault {
    None,
    IgnoreManual,
    WrongAddress,
    StuckBusy,
    CacheEnabledAfterErase,
    Flags(u16),
    DropWord(usize),
    StorageChanged,
    ReadEcc,
    Disconnect,
    BadRead(usize),
}

struct Peer {
    flash: Vec<u8>,
    end: usize,
    uid: [u8; 16],
    locks: u32,
    ahbmask: u32,
    cache_status: u32,
    ctrl: u16,
    initial: u16,
    boot: u16,
    see: u32,
    chip: u32,
    wrong_word: Option<usize>,
    stale_chunk: bool,
    flags: u16,
    interrupts: u16,
    polls: u64,
    busy_until: u64,
    frozen: bool,
    addr: usize,
    page: [u8; ROW],
    loaded: Option<usize>,
    busy: bool,
    fault: Fault,
    injected: bool,
    writes: usize,
    erased: Vec<usize>,
    programmed: Vec<usize>,
    reads: Vec<(usize, usize)>,
}

impl Peer {
    fn new(backup: &[u8], span: usize) -> Self {
        let mut flash = vec![0xff; 256 * 1024];
        flash[..START].fill(0xa5);
        flash[START..START + backup.len()].copy_from_slice(backup);
        flash[0x38000..].fill(0x5a);
        Self {
            flash,
            end: START + span,
            uid: SERIAL,
            locks: 0xffff_fffc,
            ahbmask: 0x00ff_ffff,
            cache_status: 0,
            ctrl: ORIGINAL,
            initial: ORIGINAL,
            boot: 0x0d10,
            see: 0x0004_0100,
            chip: 0x6006_0306,
            wrong_word: None,
            stale_chunk: false,
            flags: 1, // DONE is sticky, including before the first command.
            interrupts: 0,
            polls: 0,
            busy_until: 0,
            frozen: false,
            addr: 0,
            page: [0xff; ROW],
            loaded: None,
            busy: false,
            fault: Fault::None,
            injected: false,
            writes: 0,
            erased: Vec::new(),
            programmed: Vec::new(),
            reads: Vec::new(),
        }
    }

    fn owner(backup: &[u8], span: usize) -> Self {
        Self {
            boot: 0x0f10,
            see: 0x0003_0111,
            locks: 0xffff_ffff,
            ctrl: 4,
            initial: 4,
            flags: 0,
            ahbmask: 0x00f8_bfff,
            ..Self::new(backup, span)
        }
    }

    fn manual(&self) -> u16 {
        match self.initial {
            4 => 0xc004,
            ORIGINAL => MANUAL,
            _ => unreachable!(),
        }
    }

    fn half(&mut self, address: usize) -> Result<u16, Error> {
        Ok(match address {
            0x41004000 => self.ctrl,
            0x4100400e => self.interrupts,
            0x41004010 => self.flags,
            0x41004012 => {
                self.polls += 1;
                let ready = !self.busy && self.polls > self.busy_until;
                if self.busy && self.fault == Fault::StuckBusy {
                    self.injected = true;
                } else {
                    self.busy = false;
                }
                self.boot | (u16::from(self.loaded.is_some()) << 2) | u16::from(ready)
            }
            _ => return Err(Error::Transport),
        })
    }

    fn word(&self, address: usize) -> Result<u32, Error> {
        let uid = |i| u32::from_le_bytes(self.uid[i..i + 4].try_into().unwrap());
        Ok(match address {
            0x40000810 => self.ahbmask,
            0x4100600c => {
                assert_ne!(self.ahbmask & 0x100, 0, "access to unclocked CMCC");
                self.cache_status
            }
            0x41002018 => self.chip,
            0x41004008 => 0x8006_0200,
            0x41004014 => self.addr as u32,
            0x41004018 => self.locks,
            0x4100402c => self.see,
            0x008061fc => uid(0),
            0x00806010 => uid(4),
            0x00806014 => uid(8),
            0x00806018 => uid(12),
            0 | 4 | START | 0x4004 => {
                let bytes = self.flash[address..address + 4].try_into().unwrap();
                u32::from_le_bytes(bytes) ^ u32::from(self.wrong_word == Some(address))
            }
            _ => return Err(Error::Transport),
        })
    }

    fn control(&mut self, address: usize, value: u16) -> Result<(), Error> {
        self.writes += 1;
        if address == 0x41004000 {
            assert!(
                value == self.initial || value == self.manual(),
                "unexpected CTRLA {value:04x}"
            );
            if value == self.manual() && self.fault == Fault::IgnoreManual {
                self.injected = true;
            } else {
                self.ctrl = value;
            }
            return Ok(());
        }
        if address != 0x41004004 {
            return Err(Error::Transport);
        }
        assert_eq!(self.ctrl, self.manual());
        assert!(!self.busy, "command before READY");
        match value {
            0xa501 => {
                assert!(self.addr.is_multiple_of(SECTOR));
                assert!((START..self.end).contains(&self.addr));
                self.flash[self.addr..self.addr + SECTOR].fill(0xff);
                self.erased.push(self.addr);
                if self.fault == Fault::CacheEnabledAfterErase {
                    self.injected = true;
                    self.cache_status = 1;
                }
                if let Fault::Flags(bits) = self.fault {
                    self.flags |= bits;
                    self.injected = true;
                }
            }
            0xa515 => {
                self.loaded = None;
                self.page.fill(0xff);
            }
            0xa503 => {
                let start = self.addr / ROW * ROW;
                assert_eq!(self.loaded.take(), Some(start), "WP selected wrong page");
                assert!((START..self.end).contains(&start));
                for (byte, new) in self.flash[start..start + ROW].iter_mut().zip(self.page) {
                    *byte &= new;
                }
                self.page.fill(0xff);
                self.programmed.push(start);
                if self.fault == Fault::StorageChanged && !self.injected {
                    // This is outside the operation's erase span. Only a
                    // second full snapshot notices it before activation.
                    self.flash[0x38000] ^= 1;
                    self.injected = true;
                }
                if self.fault == Fault::Disconnect {
                    self.injected = true;
                    return Err(Error::Transport);
                }
            }
            _ => return Err(Error::Transport),
        }
        self.flags |= 1;
        self.busy = true;
        Ok(())
    }

    fn write_word(&mut self, address: usize, value: u32) -> Result<(), Error> {
        self.writes += 1;
        assert_eq!(self.ctrl, self.manual());
        assert!(!self.busy, "write before READY");
        if address == 0x41004014 {
            self.addr = value as usize;
            if self.fault == Fault::WrongAddress {
                self.addr ^= SECTOR;
                self.injected = true;
            }
            return Ok(());
        }
        if !address.is_multiple_of(4) || !(START..self.end).contains(&address) {
            return Err(Error::Transport);
        }
        if self.fault == Fault::DropWord(address) {
            // The serial write succeeded but the loader never loaded this
            // word. ADDR still names the previous word of the same page.
            self.injected = true;
            return Ok(());
        }
        let start = address / ROW * ROW;
        assert_eq!(*self.loaded.get_or_insert(start), start);
        self.addr = address;
        self.page[address - start..address - start + 4].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }
}

fn hex(field: &str, digits: usize) -> Result<u32, Error> {
    if field.len() != digits || !field.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Transport);
    }
    u32::from_str_radix(field, 16).map_err(|_| Error::Transport)
}

impl Link for Peer {
    async fn read_flash(&mut self, start: usize, out: &mut [u8]) -> Result<(), Error> {
        self.reads.push((start, out.len()));
        direct_read(self, start, out).await
    }

    fn now_ms(&self) -> u64 {
        if self.frozen { 0 } else { self.polls }
    }

    async fn version(&mut self) -> Result<Vec<u8>, Error> {
        Ok(b"v2.20 Mar 27 2019 10:04:47 [ctrl]\n\r".to_vec())
    }

    async fn exchange(&mut self, command: &str, reply: &mut [u8]) -> Result<(), Error> {
        if command == "N#" && reply.len() == 2 {
            reply.copy_from_slice(b"\n\r");
            return Ok(());
        }
        let (op, body) = command.split_at_checked(1).ok_or(Error::Transport)?;
        let (addr, arg) = body
            .strip_suffix('#')
            .and_then(|s| s.split_once(','))
            .ok_or(Error::Transport)?;
        let addr = hex(addr, 8)? as usize;
        match (op, reply.len()) {
            ("h", 2) if arg.is_empty() => reply.copy_from_slice(&self.half(addr)?.to_le_bytes()),
            ("w", 4) if arg.is_empty() => reply.copy_from_slice(&self.word(addr)?.to_le_bytes()),
            ("H", 0) => self.control(addr, hex(arg, 4)? as u16)?,
            ("W", 0) => self.write_word(addr, hex(arg, 8)?)?,
            ("R", size @ 1..=500) if hex(arg, 8)? as usize == size => {
                assert!(size <= 240 && !size.is_multiple_of(64));
                assert!(addr.is_multiple_of(4) && size.is_multiple_of(4));
                assert_eq!(self.cache_status, 0, "reading cached flash");
                assert!(!self.busy, "flash read before READY");
                let end = addr.checked_add(size).ok_or(Error::Transport)?;
                assert!(end <= 0x3c000, "read SmartEEPROM backing store");
                reply.copy_from_slice(self.flash.get(addr..end).ok_or(Error::Transport)?);
                if self.stale_chunk && addr == START + 8 {
                    reply[0] ^= 1;
                }
                if self.fault == Fault::ReadEcc && !self.programmed.is_empty() {
                    self.flags |= 0x10;
                    self.injected = true;
                }
                if let Fault::BadRead(at) = self.fault
                    && self.programmed.contains(&(at / ROW * ROW))
                    && (addr..end).contains(&at)
                {
                    reply[at - addr] ^= 0x80;
                    self.injected = true;
                }
            }
            _ => return Err(Error::Transport),
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires DITTOKEYS_BUNDLE and the owner's DITTOKEYS_V12 backup"]
fn v12_install_and_recovery_all_protocols() {
    extern crate std;
    let root = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_BUNDLE").unwrap());
    let backup = std::fs::read(std::env::var_os("DITTOKEYS_V12").unwrap()).unwrap();
    assert!(fingerprint::is_v12(&backup));
    for mode in ["native", "both", "via"] {
        let candidate = std::fs::read(root.join(mode).join("isycat.bin")).unwrap();
        let span = candidate.len().next_multiple_of(SECTOR);
        for factory in [Peer::new, Peer::owner] {
            let mut peer = factory(&backup, span);
            let original = peer.flash.clone();
            let id = complete(identify(&mut peer)).unwrap();
            assert_eq!(id.loader, Loader::March2019);
            assert_eq!(id.chip, 0x6006_0306);
            let plan = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
            let record = plan.record().to_vec();
            let mut steps = 0;
            complete(plan.install(&mut peer, &record, |p| {
                assert_eq!(p.done, steps);
                steps += 1;
            }))
            .unwrap();
            assert_eq!(
                &peer.flash[START..START + candidate.len()],
                candidate.as_slice()
            );
            assert_eq!(&peer.flash[peer.end..], &original[peer.end..]);
            assert_eq!(&peer.flash[..START], &original[..START]);
            assert_eq!(peer.programmed.last(), Some(&START));
            let mut cold = factory(&[], span);
            cold.flash = peer.flash;
            let id = complete(identify(&mut cold)).unwrap();
            let p = complete(check_recovery(&mut cold, id, &record)).unwrap();
            assert!(p.recovering);
            assert_eq!(cold.writes, 0);
            complete(recover(&mut cold, id, &record, |_| {})).unwrap();
            assert_eq!(cold.flash, original);
            std::println!(
                "{mode} · STATUS {:#06x} · {} bytes · {} blocks · {} pages · v12 restored",
                cold.boot | 1,
                candidate.len(),
                peer.erased.len(),
                peer.programmed.len()
            );
        }
    }
}

#[test]
fn block_readback_once_per_batch_and_vectors_last() {
    let backup = image(1057, 0x55);
    let candidate = image(2 * SECTOR + ROW + 1, 0x2a);
    let mut peer = Peer::owner(&backup, 3 * SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    let plan = complete(prepare_auto(&mut peer, id, &candidate)).unwrap();
    let record = plan.record().to_vec();
    peer.reads.clear();
    complete(plan.install(&mut peer, &record, |_| {})).unwrap();
    let app = (START, 0x3c000 - START);
    let loader = (0, START);
    assert_eq!(
        peer.reads,
        [
            app,
            loader,
            (START, SECTOR),
            (START + SECTOR, SECTOR),
            (START + 2 * SECTOR, SECTOR),
            (START + ROW, SECTOR - ROW),
            (START + SECTOR, SECTOR),
            (START + 2 * SECTOR, 2 * ROW),
            app,
            loader,
            (START, ROW),
            app,
            loader
        ]
    );
    assert_eq!(peer.programmed.last(), Some(&START));
    assert_eq!(peer.programmed.len(), 34);
}

#[test]
fn failed_batch_does_not_write_next_block_or_activate() {
    let mut peer = Peer::owner(&image(1040, 0x12), 2 * SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    let plan = complete(prepare_auto(&mut peer, id, &image(SECTOR + 42, 0x33))).unwrap();
    let record = plan.record().to_vec();
    let at = START + SECTOR - 1;
    peer.fault = Fault::BadRead(at);
    assert_eq!(
        complete(plan.install(&mut peer, &record, |_| {})),
        Err(Error::Mismatch(at as u32))
    );
    assert_eq!(peer.programmed.len(), 15);
    assert!(
        peer.programmed
            .iter()
            .all(|&addr| (START + ROW..START + SECTOR).contains(&addr))
    );
}

#[test]
fn invalid_batches_fail_before_first_write() {
    let mut peer = Peer::owner(&[], SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    for (addr, len) in [
        (START, ROW),
        (START + 4, ROW),
        (START + ROW, 0),
        (START + ROW, ROW + 1),
        (START + ROW, SECTOR),
        (START + SECTOR - ROW, ROW * 2),
        (0x38000, ROW),
        (usize::MAX, ROW),
    ] {
        assert_eq!(
            complete(peer.program_pages(id, addr, &vec![0; len])),
            Err(Error::Geometry)
        );
        assert_eq!(peer.writes, 0);
    }
}

#[test]
fn vectors_last_and_cold_restore() {
    let candidate = image(SECTOR + 23, 0xcb);
    let backup = image(933, 0x21);
    let mut peer = Peer::new(&backup, 2 * SECTOR);
    let original = peer.flash.clone();
    let id = complete(identify(&mut peer)).unwrap();
    assert_eq!(id.uid, SERIAL);
    assert_eq!(id.sblk, 1);
    let plan = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
    assert_eq!(peer.writes, 0);
    let record = plan.record().to_vec();
    let mut updates = Vec::new();
    complete(plan.install(&mut peer, &record, |p| updates.push(p))).unwrap();
    assert!(!updates.is_empty());
    assert_eq!(peer.erased, [START, START + SECTOR]);
    assert_eq!(peer.programmed.last(), Some(&START));
    assert_eq!(peer.programmed.len(), candidate.len().div_ceil(ROW));
    assert_eq!(peer.ctrl, ORIGINAL);
    let mut expected = original.clone();
    expected[START..peer.end].fill(0xff);
    expected[START..START + candidate.len()].copy_from_slice(&candidate);
    assert_eq!(peer.flash, expected);

    let mut cold = Peer::new(&[], 2 * SECTOR);
    cold.flash = peer.flash;
    let id = complete(identify(&mut cold)).unwrap();
    complete(recover(&mut cold, id, &record, |_| {})).unwrap();
    assert_eq!(cold.programmed.last(), Some(&START));
    assert_eq!(cold.flash, original);
    assert_eq!(cold.ctrl, ORIGINAL);
}

#[test]
fn cache_must_be_observable_and_inactive() {
    let backup = image(960, 0x21);
    for (mask, status) in [(0x00ff_feff, 0), (0x00ff_ffff, 1), (0x00ff_ffff, u32::MAX)] {
        let mut peer = Peer::new(&backup, SECTOR);
        let id = complete(identify(&mut peer)).unwrap();
        peer.ahbmask = mask;
        peer.cache_status = status;
        let expected = Error::Register(if mask & 0x100 == 0 {
            RegisterError::Ahbmask(mask)
        } else {
            RegisterError::Cmcc(status)
        });
        assert_eq!(complete(identify(&mut peer)), Err(expected));
        let candidate = image(1025, 0xcc);
        let result = complete(prepare(&mut peer, id, &candidate, &backup));
        assert_eq!(result.err(), Some(expected));
        assert_eq!(peer.writes, 0);
    }
}

#[test]
fn restore_requires_fresh_review_after_interrupted_update() {
    let candidate = image(2 * SECTOR - 90, 0x53);
    let backup = image(1000, 0x87);
    let mut peer = Peer::owner(&backup, 2 * SECTOR);
    let original = peer.flash.clone();
    let id = complete(identify(&mut peer)).unwrap();
    let record = complete(prepare(&mut peer, id, &candidate, &backup))
        .unwrap()
        .record()
        .to_vec();
    // Review after a power failure with erased vectors.
    peer.flash[START..peer.end].fill(0xff);
    let reviewed = complete(prepare_recovery(&mut peer, id, &record)).unwrap();
    let digest = reviewed.snapshot_digest();
    assert!(reviewed.matches_review(id, &record, digest));
    // An intervening write in the same planned span is deliberately valid
    // for cold recovery, but cannot reuse a previous restore approval.
    peer.flash[START + SECTOR + 1] = 0x42;
    let changed = complete(prepare_recovery(&mut peer, id, &record)).unwrap();
    assert_eq!(changed.record(), record);
    assert!(!changed.matches_review(id, &record, digest));
    assert_eq!(peer.writes, 0);
    // A second change after confirmation is caught by apply's last read.
    peer.flash[START + ROW] = 0x63;
    assert!(complete(changed.install(&mut peer, &record, |_| {})).is_err());
    assert_eq!(peer.writes, 0);
    let fresh = complete(prepare_recovery(&mut peer, id, &record)).unwrap();
    let confirmed = complete(prepare_recovery(&mut peer, id, &record)).unwrap();
    assert!(confirmed.matches_review(id, &record, fresh.snapshot_digest()));
    complete(confirmed.install(&mut peer, &record, |_| {})).unwrap();
    assert_eq!(peer.flash, original);
    assert_eq!(peer.programmed.last(), Some(&START));
}

#[test]
fn stale_preparation_prevents_first_write() {
    let candidate = image(1025, 0xa2);
    let backup = image(960, 0xb7);
    for changed in ["device", "lock", "bootloader", "record", "cache"] {
        let mut peer = Peer::new(&backup, SECTOR);
        let id = complete(identify(&mut peer)).unwrap();
        let plan = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
        let mut record = plan.record().to_vec();
        match changed {
            "device" => peer.uid[0] ^= 1,
            "cache" => peer.cache_status = 1,
            "lock" => peer.locks &= !(1 << 2),
            "bootloader" => peer.flash[0x3fff] ^= 1,
            _ => record[0] ^= 1,
        }
        assert!(complete(plan.install(&mut peer, &record, |_| {})).is_err());
        assert_eq!(peer.writes, 0);
    }
}

#[test]
fn erase_busy_deadline_and_frozen_clock() {
    let mut peer = Peer::owner(&[], SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    peer.busy_until = peer.polls + 200;
    complete(ready(&mut peer, id, false)).unwrap();
    assert_eq!(peer.polls, peer.busy_until + 1);
    peer.busy_until = u64::MAX;
    let before = peer.polls;
    assert!(complete(ready(&mut peer, id, false)).is_err());
    assert_eq!(peer.polls - before, 501);
    peer.frozen = true;
    let before = peer.polls;
    assert!(complete(ready(&mut peer, id, false)).is_err());
    assert_eq!(peer.polls - before, 65_536);
}

#[test]
fn enabled_interrupts_prevent_first_control_write() {
    let backup = image(960, 0x21);
    let mut peer = Peer::owner(&backup, SECTOR);
    let id = complete(identify(&mut peer)).unwrap();
    let plan = complete(prepare(&mut peer, id, &image(1025, 0xcc), &backup)).unwrap();
    let record = plan.record().to_vec();
    peer.interrupts = 1;
    assert_eq!(
        complete(plan.install(&mut peer, &record, |_| {})),
        Err(Error::Register(RegisterError::Intenset(1)))
    );
    assert_eq!(peer.writes, 0);
}

#[test]
fn register_and_readback_faults_stop_installation() {
    use Fault::*;
    let candidate = image(1025, 0xcc);
    let backup = image(960, 0x21);
    for fault in [
        IgnoreManual,
        WrongAddress,
        StuckBusy,
        CacheEnabledAfterErase,
        Flags(2),
        Flags(4),
        Flags(8),
        Flags(16),
        Flags(32),
        Flags(64),
        Flags(128),
        Flags(512),
        DropWord(START + ROW + 44),
        DropWord(START + 4),
        StorageChanged,
        ReadEcc,
        Disconnect,
        BadRead(START + ROW + 321),
        BadRead(START + 13),
    ] {
        let mut peer = Peer::new(&backup, SECTOR);
        let original = peer.flash.clone();
        let id = complete(identify(&mut peer)).unwrap();
        let plan = complete(prepare(&mut peer, id, &candidate, &backup)).unwrap();
        let record = plan.record().to_vec();
        peer.fault = fault;
        let result = complete(plan.install(&mut peer, &record, |_| {}));
        assert!(peer.injected, "fault not exercised: {fault:?}");
        let expected = match fault {
            BadRead(at) => Error::Mismatch(at as u32),
            StorageChanged => Error::Protected,
            Disconnect => Error::Transport,
            IgnoreManual => Error::Register(RegisterError::Ctrla {
                value: ORIGINAL,
                expected: MANUAL,
            }),
            WrongAddress | DropWord(_) => Error::Register(RegisterError::Addr {
                value: peer.addr as u32,
                expected: match fault {
                    DropWord(at) => at as u32,
                    _ => START as u32,
                },
            }),
            StuckBusy => Error::Register(RegisterError::Status {
                value: 0x0d10,
                loading: false,
            }),
            CacheEnabledAfterErase => Error::Register(RegisterError::Cmcc(1)),
            Flags(bits) => Error::Register(RegisterError::Intflag(bits | 1)),
            ReadEcc => Error::Register(RegisterError::Intflag(0x11)),
            None => unreachable!(),
        };
        assert_eq!(result, Err(expected), "{fault:?}");
        if matches!(fault, IgnoreManual | WrongAddress) {
            assert!(peer.erased.is_empty());
        }
        if matches!(fault, StuckBusy | Flags(_) | CacheEnabledAfterErase) {
            assert!(peer.programmed.is_empty());
        }
        assert_eq!(
            peer.programmed.contains(&START),
            fault == BadRead(START + 13),
            "{fault:?}"
        );
        if fault == Disconnect {
            let mut cold = Peer::new(&[], SECTOR);
            cold.flash = peer.flash;
            let id = complete(identify(&mut cold)).unwrap();
            complete(recover(&mut cold, id, &record, |_| {})).unwrap();
            assert_eq!(cold.flash, original);
        }
    }
}

#[test]
fn march_ctrl_unprotected_boot_is_a_distinct_identity() {
    let candidate = image(1025, 0xa2);
    let backup = image(960, 0xb7);
    for changed in [
        "none",
        "revision",
        "geometry",
        "bank",
        "bpdis",
        "protection",
        "loader",
        "locks",
    ] {
        let mut peer = Peer::owner(&backup, SECTOR);
        let original = peer.flash.clone();
        let id = complete(identify(&mut peer)).unwrap();
        assert!(!id.hardware_boot_protected());
        let plan = complete(prepare_auto(&mut peer, id, &candidate)).unwrap();
        let record = plan.record().to_vec();
        match changed {
            "revision" => peer.chip ^= 0x100,
            "geometry" => peer.see ^= 1 << 16,
            "bank" => peer.boot ^= 0x10,
            "bpdis" => peer.boot |= 0x20,
            "protection" => {
                peer.boot = 0x0d10;
                let other = complete(identify(&mut peer)).unwrap();
                assert!(other.hardware_boot_protected());
                assert_ne!(other, id);
            }
            "loader" => peer.flash[START - 1] ^= 1,
            "locks" => peer.locks &= !(1 << 2),
            _ => {}
        }
        let result = complete(plan.install(&mut peer, &record, |_| {}));
        if changed != "none" {
            assert!(result.is_err(), "{changed}");
            assert_eq!(peer.writes, 0);
            continue;
        }
        result.unwrap();
        assert_eq!(&peer.flash[..START], &original[..START]);
        assert_eq!(&peer.flash[peer.end..], &original[peer.end..]);
        assert_eq!(peer.ctrl, 4);
        let mut cold = Peer::owner(&[], SECTOR);
        cold.flash = peer.flash;
        let next = complete(identify(&mut cold)).unwrap();
        assert_eq!(next, id);
        complete(recover(&mut cold, next, &record, |_| {})).unwrap();
        assert_eq!(cold.flash, original);
        assert_eq!(cold.ctrl, 4);
    }
}

#[test]
fn independent_transport_boundaries() {
    let mut peer = Peer::owner(&[], SECTOR);
    let mut id = complete(identify(&mut peer)).unwrap();
    for bad in [
        0,
        START - 4,
        START - ROW,
        START - SECTOR,
        START + 1,
        0x38000,
        0x3c000,
        0x0080_4000,
        0xffff_fffc,
    ] {
        assert_eq!(
            complete(put(&mut peer, id, bad as u32, 0)),
            Err(Error::Geometry)
        );
        assert_eq!(
            complete(put(&mut peer, id, ADDR, bad as u32)),
            Err(Error::Geometry)
        );
        assert_eq!(
            complete(command(&mut peer, id, Command::Erase(bad))),
            Err(Error::Geometry)
        );
        assert_eq!(
            complete(command(&mut peer, id, Command::Write(bad))),
            Err(Error::Geometry)
        );
        assert_eq!(
            complete(program(&mut peer, id, bad, &[0; ROW])),
            Err(Error::Geometry)
        );
    }
    assert_eq!(writable(id, 0x38000 - 4, 4), Ok(()));
    assert_eq!(writable(id, 0x38000 - SECTOR, SECTOR), Ok(()));
    id.sblk = 3;
    assert_eq!(writable(id, 0x34000, 4), Err(Error::Geometry));
    assert_eq!(writable(id, 0x34000 - 4, 4), Ok(()));
    assert_eq!(peer.writes, 0);
}
