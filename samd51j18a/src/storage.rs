//! SAM D5x/E5x data sheet sections 25.6.6 and 25.6.8.
//!
//! Never expose the user page, fuses, boot section, or arbitrary address
//! commands. Keep QMK's first 1024 SmartEEPROM bytes intact. Two independent
//! snapshots are required even when SmartEEPROM handles wear levelling.
//! A 4 KiB virtual EEPROM therefore does not suffice on a CTRL. In that case
//! the log is in the last two *accessible* blocks, below the two SEE sectors.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    TooLarge,
    Unsupported,
    Locked,
    ForeignData,
    Busy,
    Hardware,
    Verification,
}

const HEADER: usize = 16;
const SLOT: usize = 2048;
pub const CAPACITY: usize = SLOT - HEADER;
const PAGE: usize = 512;
const SEE_CHUNK: usize = 64;
const BLOCK: usize = 8192;
const MAGIC: [u8; 4] = *b"DKS1";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backend {
    SmartEeprom,
    PageLog,
}
impl Backend {
    fn chunk(self) -> usize {
        match self {
            Self::PageLog => PAGE,
            Self::SmartEeprom => SEE_CHUNK,
        }
    }
}

#[derive(Clone, Copy)]
struct Layout {
    backend: Backend,
    base: usize,
}

impl Layout {
    fn detect(blocks: u8, page: u8, image_end: usize) -> Result<Self, Error> {
        // A sector needs SBLK * 8 KiB. Hardware owns two sectors, including
        // the inactive one. Never probe their main-array aliases.
        if blocks > 7 || page > 7 {
            return Err(Error::Unsupported);
        }
        let available = crate::FLASH_BYTES as usize - usize::from(blocks) * 2 * BLOCK;
        if image_end > available {
            return Err(Error::Unsupported);
        }
        // Table 25-6: the first combination giving at least 8 KiB is (2,4).
        if blocks >= 2 && page >= 4 {
            return Ok(Self {
                backend: Backend::SmartEeprom,
                base: 0x4400_0000 + 1024,
            });
        }
        if blocks > 1 || image_end > available - 2 * BLOCK {
            return Err(Error::Unsupported);
        }
        Ok(Self {
            backend: Backend::PageLog,
            base: available - 2 * BLOCK,
        })
    }

    fn slots(self) -> usize {
        match self.backend {
            Backend::SmartEeprom => 2,
            Backend::PageLog => 2 * BLOCK / SLOT,
        }
    }

    fn address(self, slot: usize) -> Result<usize, Error> {
        if slot >= self.slots() {
            return Err(Error::Unsupported);
        }
        Ok(self.base + slot * SLOT)
    }
}

// Bytes 4..12 (sequence and checked length) and payload are covered by
// CRC-32/ISO-HDLC. Interrupted writes cannot promote an unchecked sequence.
fn crc(input: &[u8]) -> u32 {
    // At most eight 2 KiB records are checked on each journal scan.
    // Spend 1 KiB of read-only flash to avoid eight rounds per byte.
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut value = i as u32;
            let mut bits = 8;
            while bits > 0 {
                value = (value >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(value & 1)));
                bits -= 1;
            }
            table[i] = value;
            i += 1;
        }
        table
    };
    let mut value = !0u32;
    for &byte in input {
        value = (value >> 8) ^ TABLE[usize::from((value as u8) ^ byte)];
    }
    !value
}

fn record(data: &[u8], seq: u32) -> Result<[u8; SLOT], Error> {
    if data.len() > CAPACITY {
        return Err(Error::TooLarge);
    }
    let mut bytes = [0xff; SLOT];
    bytes[..4].copy_from_slice(&MAGIC);
    bytes[4..8].copy_from_slice(&seq.to_le_bytes());
    bytes[8..12].copy_from_slice(&(data.len() as u32).to_le_bytes());
    bytes[12..12 + data.len()].copy_from_slice(data);
    let sum = crc(&bytes[4..SLOT - 4]);
    bytes[SLOT - 4..].copy_from_slice(&sum.to_le_bytes());
    Ok(bytes)
}

fn decode(bytes: &[u8; SLOT]) -> Option<(u32, &[u8])> {
    let word = |at| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let len = word(8) as usize;
    if bytes[..4] != MAGIC || len > CAPACITY || word(SLOT - 4) != crc(&bytes[4..SLOT - 4]) {
        return None;
    }
    Some((word(4), &bytes[12..12 + len]))
}

trait Medium {
    fn read(&self, slot: usize, buf: &mut [u8; SLOT]) -> Result<(), Error>;
    fn erase(&mut self, slot: usize) -> Result<(), Error>;
    fn program(&mut self, slot: usize, offset: usize, data: &[u8]) -> Result<(), Error>;
    fn flush(&mut self, slot: usize) -> Result<(), Error>;
}

struct Journal<M> {
    layout: Layout,
    medium: M,
}

#[derive(Default)]
struct Scan {
    newest: Option<(usize, u32)>,
    blank: u8,
    unknown: u8,
}

#[derive(Default, Clone, Copy)]
enum Step {
    #[default]
    Idle,
    Inspect(usize),
    Compare,
    Prepare,
    Erase(usize),
    Program(usize, usize),
    Flush(usize),
    Verify(usize),
}

struct Pending {
    step: Step,
    scan: Scan,
    bytes: [u8; SLOT],
    len: usize,
}
impl Pending {
    fn new() -> Self {
        Self {
            step: Step::Idle,
            scan: Scan::default(),
            bytes: [0; SLOT],
            len: 0,
        }
    }
    fn begin(&mut self, data: &[u8]) -> Result<(), Error> {
        if !matches!(self.step, Step::Idle) {
            return Err(Error::Busy);
        }
        if data.len() > CAPACITY {
            return Err(Error::TooLarge);
        }
        self.bytes[..data.len()].copy_from_slice(data);
        self.len = data.len();
        self.scan = Scan::default();
        self.step = Step::Inspect(0);
        Ok(())
    }
}

impl<M: Medium> Journal<M> {
    fn scan(&self) -> Result<Scan, Error> {
        let mut state = Scan::default();
        for slot in 0..self.layout.slots() {
            self.inspect(&mut state, slot)?;
        }
        Ok(state)
    }

    fn inspect(&self, state: &mut Scan, slot: usize) -> Result<(), Error> {
        let mut bytes = [0; SLOT];
        self.medium.read(slot, &mut bytes)?;
        if let Some((seq, _)) = decode(&bytes) {
            if state
                .newest
                .is_none_or(|(_, old)| (seq.wrapping_sub(old) as i32) > 0)
            {
                state.newest = Some((slot, seq));
            }
        } else if bytes
            .as_chunks::<4>()
            .0
            .iter()
            .all(|word| *word == [0xff; 4])
        {
            state.blank |= 1 << slot;
        } else if bytes[..4] != MAGIC {
            // Never erase a block containing an unrecognized record.
            state.unknown |= 1 << slot;
        }
        Ok(())
    }

    fn load(&self, out: &mut [u8]) -> Result<Option<usize>, Error> {
        let scan = self.scan()?;
        let Some((slot, _)) = scan.newest else {
            return if scan.unknown != 0 {
                Err(Error::ForeignData)
            } else {
                Ok(None)
            };
        };
        let mut bytes = [0; SLOT];
        self.medium.read(slot, &mut bytes)?;
        let (_, data) = decode(&bytes).ok_or(Error::Verification)?;
        out.get_mut(..data.len())
            .ok_or(Error::TooLarge)?
            .copy_from_slice(data);
        Ok(Some(data.len()))
    }

    // At most one slot read, block erase, program chunk or flush per call.
    // On failure return to idle so a retry starts with a fresh scan.
    fn advance(&mut self, pending: &mut Pending) -> Result<(), Error> {
        use Step::*;
        let step = core::mem::take(&mut pending.step);
        let scan = &mut pending.scan;
        pending.step = match step {
            Idle => Idle,
            Inspect(i) => {
                self.inspect(scan, i)?;
                if scan.unknown != 0 {
                    return Err(Error::ForeignData);
                }
                if i + 1 < self.layout.slots() {
                    Inspect(i + 1)
                } else {
                    Compare
                }
            }
            Compare => {
                let mut check = [0; SLOT];
                if let Some((slot, _)) = scan.newest {
                    self.medium.read(slot, &mut check)?;
                    if decode(&check).ok_or(Error::Verification)?.1 == &pending.bytes[..pending.len]
                    {
                        return Ok(());
                    }
                }
                Prepare
            }
            Prepare => {
                let (start, seq) = scan.newest.map_or((0, 0), |(slot, seq)| {
                    ((slot + 1) % self.layout.slots(), seq.wrapping_add(1))
                });
                pending.bytes = record(&pending.bytes[..pending.len], seq)?;
                if self.layout.backend == Backend::SmartEeprom {
                    Program(start, 0)
                } else if scan.blank != 0 {
                    Program(
                        (0..self.layout.slots())
                            .map(|delta| (start + delta) % self.layout.slots())
                            .find(|&slot| scan.blank & (1 << slot) != 0)
                            .unwrap(),
                        0,
                    )
                } else {
                    // Erase only the block opposite the newest intact snapshot,
                    // even after a power failure in the middle of compaction.
                    let first = if scan.newest.is_some_and(|(slot, _)| slot < BLOCK / SLOT) {
                        BLOCK / SLOT
                    } else {
                        0
                    };
                    Erase(first)
                }
            }
            Erase(first) => {
                self.medium.erase(first)?;
                Program(first, 0)
            }
            Program(slot, offset) => {
                let end = offset + self.layout.backend.chunk();
                self.medium
                    .program(slot, offset, &pending.bytes[offset..end])?;
                if end < SLOT {
                    Program(slot, end)
                } else if self.layout.backend == Backend::SmartEeprom {
                    Flush(slot)
                } else {
                    Verify(slot)
                }
            }
            Flush(slot) => {
                self.medium.flush(slot)?;
                Verify(slot)
            }
            Verify(slot) => {
                let mut check = [0; SLOT];
                self.medium.read(slot, &mut check)?;
                if check != pending.bytes {
                    return Err(Error::Verification);
                }
                Idle
            }
        };
        Ok(())
    }
    fn finish(&mut self, pending: &mut Pending) -> Result<(), Error> {
        while !matches!(pending.step, Step::Idle) {
            self.advance(pending)?
        }
        Ok(())
    }
    #[cfg(test)]
    fn save(&mut self, data: &[u8]) -> Result<(), Error> {
        let mut pending = Pending::new();
        pending.begin(data)?;
        self.finish(&mut pending)
    }
}

#[cfg(target_os = "none")]
pub use device::Storage;

#[cfg(target_os = "none")]
mod device {
    use super::*;
    use crate::hal::pac::Nvmctrl;
    use core::ptr::{addr_of, read_volatile, write_volatile};
    use cortex_m::asm::dsb;

    fn image_end() -> usize {
        unsafe extern "C" {
            static __sidata: u8;
            static __sdata: u8;
            static __edata: u8;
            static __erodata: u8;
        }
        let len = addr_of!(__edata) as usize - addr_of!(__sdata) as usize;
        let end = addr_of!(__erodata) as usize;
        if len == 0 {
            end
        } else {
            end.max(addr_of!(__sidata) as usize + len)
        }
    }

    /// Owns the NVM controller. Construction and boot-time load never write.
    pub struct Storage(Result<Journal<Device>, Error>, Pending);
    impl Storage {
        pub fn new(nvm: Nvmctrl) -> Self {
            Self(
                Device::open(nvm).map(|medium| Journal {
                    layout: medium.layout,
                    medium,
                }),
                Pending::new(),
            )
        }
        pub fn backend(&self) -> Result<Backend, Error> {
            Ok(self.0.as_ref().map_err(|e| *e)?.layout.backend)
        }
        pub fn load(&self, out: &mut [u8]) -> Result<Option<usize>, Error> {
            self.0.as_ref().map_err(|e| *e)?.load(out)
        }
        pub fn save(&mut self, data: &[u8]) -> Result<(), Error> {
            let journal = self.0.as_mut().map_err(|e| *e)?;
            journal.finish(&mut self.1)?;
            self.1.begin(data)?;
            journal.finish(&mut self.1)
        }
        pub fn saving(&self) -> bool {
            !matches!(self.1.step, Step::Idle)
        }
        pub fn begin_save(&mut self, data: &[u8]) -> Result<(), Error> {
            self.0.as_ref().map_err(|e| *e)?;
            self.1.begin(data)
        }
        pub fn poll_save(&mut self) -> Result<(), Error> {
            self.0.as_mut().map_err(|e| *e)?.advance(&mut self.1)
        }
    }

    struct Device {
        nvm: Nvmctrl,
        layout: Layout,
    }
    enum Command {
        ClearBuffer,
        WritePage,
        EraseBlock,
        Flush,
    }

    impl Device {
        fn open(nvm: Nvmctrl) -> Result<Self, Error> {
            let param = nvm.param().read();
            if !param.psz().is_512()
                || !param.see().bit_is_set()
                || !nvm.status().read().afirst().bit_is_set()
            {
                return Err(Error::Unsupported);
            }
            let stat = nvm.seestat().read();
            let blocks = stat.sblk().bits();
            let layout = Layout::detect(blocks, stat.psz().bits(), image_end())?;
            let bytes = usize::from(param.nvmp().bits()) * PAGE;
            if bytes != crate::FLASH_BYTES as usize
                && bytes + usize::from(blocks) * 2 * BLOCK != crate::FLASH_BYTES as usize
            {
                return Err(Error::Unsupported);
            }
            let device = Self { nvm, layout };
            device.ready()?;
            if device.nvm.status().read().load().bit_is_set() || stat.load().bit_is_set() {
                return Err(Error::Busy);
            }
            Ok(device)
        }

        fn ready(&self) -> Result<(), Error> {
            for _ in 0..2_000_000 {
                let status = self.nvm.status().read();
                if status.ready().bit_is_set()
                    && status.susp().bit_is_clear()
                    && self.nvm.seestat().read().busy().bit_is_clear()
                {
                    let f = self.nvm.intflag().read();
                    if f.addre().bit()
                        || f.proge().bit()
                        || f.locke().bit()
                        || f.eccde().bit()
                        || f.nvme().bit()
                        || f.seesovf().bit()
                    {
                        return Err(Error::Hardware);
                    }
                    return Ok(());
                }
            }
            Err(Error::Busy)
        }

        fn command(&self, cmd: Command) -> Result<(), Error> {
            dsb();
            self.ready()?;
            self.nvm.ctrlb().write(|w| {
                let c = w.cmdex().key().cmd();
                match cmd {
                    Command::ClearBuffer => c.pbc(),
                    Command::WritePage => c.wp(),
                    Command::EraseBlock => c.eb(),
                    Command::Flush => c.seeflush(),
                }
            });
            dsb();
            self.ready()
        }

        fn writable(&self, slot: usize) -> Result<usize, Error> {
            let base = self.layout.address(slot)?;
            self.ready()?;
            let locked = match self.layout.backend {
                Backend::PageLog => self.nvm.runlock().read().bits() & (1 << (base / BLOCK)) == 0,
                Backend::SmartEeprom => self.nvm.seestat().read().lock().bit(),
            };
            if locked { Err(Error::Locked) } else { Ok(base) }
        }

        fn manual(&self, operation: impl FnOnce() -> Result<(), Error>) -> Result<(), Error> {
            let ctrl = self.nvm.ctrla();
            let original = ctrl.read().bits();
            ctrl.modify(|_, w| w.wmode().man().cachedis0().set_bit().cachedis1().set_bit());
            dsb();
            let result = operation();
            // SAFETY: restore only the original runtime configuration.
            ctrl.write(|w| unsafe { w.bits(original) });
            dsb();
            result
        }
    }

    impl Medium for Device {
        fn read(&self, slot: usize, buf: &mut [u8; SLOT]) -> Result<(), Error> {
            let base = self.layout.address(slot)?;
            self.ready()?;
            for (i, dest) in buf.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                // SAFETY: address() bounds a full aligned slot in the detected medium.
                let word = unsafe { read_volatile((base + i * 4) as *const u32) };
                *dest = word.to_le_bytes();
            }
            self.ready()
        }

        fn erase(&mut self, slot: usize) -> Result<(), Error> {
            let base = self.writable(slot)?;
            if self.layout.backend != Backend::PageLog || base % BLOCK != 0 {
                return Err(Error::Unsupported);
            }
            self.manual(|| {
                // SAFETY: only block starts in the two reserved blocks can reach here.
                self.nvm
                    .addr()
                    .write(|w| unsafe { w.addr().bits(base as u32) });
                if self.nvm.addr().read().addr().bits() as usize != base {
                    return Err(Error::Verification);
                }
                self.command(Command::EraseBlock)
            })
        }

        fn program(&mut self, slot: usize, offset: usize, data: &[u8]) -> Result<(), Error> {
            let chunk = self.layout.backend.chunk();
            if data.len() != chunk || offset > SLOT - chunk || !offset.is_multiple_of(chunk) {
                return Err(Error::Unsupported);
            }
            let base = self.writable(slot)? + offset;
            if self.layout.backend == Backend::SmartEeprom {
                for (i, word) in data.as_chunks::<4>().0.iter().enumerate() {
                    let value = u32::from_le_bytes(*word);
                    let addr = (base + i * 4) as *mut u32;
                    // SAFETY: slot within the unlocked virtual window, after QMK.
                    if unsafe { read_volatile(addr) } != value {
                        unsafe { write_volatile(addr, value) };
                        dsb();
                        self.ready()?;
                    }
                }
                return self.ready();
            }
            self.manual(|| {
                self.command(Command::ClearBuffer)?;
                for (i, word) in data.as_chunks::<4>().0.iter().enumerate() {
                    let dest = (base + i * 4) as *mut u32;
                    // SAFETY: full aligned page inside the unlocked slot.
                    // Writes fill the page buffer and select ADDR for WP.
                    unsafe { write_volatile(dest, u32::from_le_bytes(*word)) };
                }
                dsb();
                if self.nvm.addr().read().addr().bits() as usize / PAGE != base / PAGE {
                    return Err(Error::Verification);
                }
                self.command(Command::WritePage)
            })
        }

        fn flush(&mut self, slot: usize) -> Result<(), Error> {
            if self.layout.backend != Backend::SmartEeprom {
                return Err(Error::Unsupported);
            }
            self.writable(slot)?;
            if self.nvm.seestat().read().load().bit() {
                self.command(Command::Flush)?;
            }
            self.ready()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Mock {
        slots: [[u8; SLOT]; 8],
        limit: usize,
        writes: usize,
        flushes: usize,
        buffered: Option<(usize, [u8; SEE_CHUNK])>,
        cut_flush: bool,
        erases: usize,
        cut_erase: bool,
        flash: bool,
    }

    impl Medium for Mock {
        fn read(&self, slot: usize, out: &mut [u8; SLOT]) -> Result<(), Error> {
            *out = self.slots[slot];
            Ok(())
        }
        fn erase(&mut self, slot: usize) -> Result<(), Error> {
            assert!(self.flash && matches!(slot, 0 | 4));
            self.erases += 1;
            self.slots[slot..slot + 4].fill([0xff; SLOT]);
            if self.cut_erase {
                return Err(Error::Busy);
            }
            Ok(())
        }
        fn program(&mut self, slot: usize, offset: usize, data: &[u8]) -> Result<(), Error> {
            let chunk = if self.flash { PAGE } else { SEE_CHUNK };
            assert_eq!(data.len(), chunk);
            assert_eq!(offset % chunk, 0);
            if self.flash {
                assert!(
                    self.slots[slot][offset..offset + PAGE]
                        .iter()
                        .all(|&b| b == 0xff)
                );
            } else {
                assert!(slot < 2);
            }
            self.writes += 1;
            let written = self.limit.saturating_sub(offset).min(chunk);
            // Model a buffered SEE device that retains the final chunk
            // until the explicit flush. Power loss drops that buffer.
            if !self.flash && offset + written == SLOT {
                self.buffered = Some((slot, data.try_into().unwrap()));
                return Ok(());
            }
            self.slots[slot][offset..offset + written].copy_from_slice(&data[..written]);
            if written < chunk {
                return Err(Error::Hardware);
            }
            Ok(())
        }
        fn flush(&mut self, slot: usize) -> Result<(), Error> {
            assert!(!self.flash);
            self.flushes += 1;
            let (pending, bytes) = self.buffered.take().unwrap();
            assert_eq!(slot, pending);
            if self.cut_flush {
                return Err(Error::Hardware);
            }
            self.slots[slot][SLOT - SEE_CHUNK..].copy_from_slice(&bytes);
            Ok(())
        }
    }

    fn setup(flash: bool) -> Journal<Mock> {
        let layout = Layout::detect(if flash { 1 } else { 2 }, 4, 0x38000).unwrap();
        Journal {
            layout,
            medium: Mock {
                slots: [[0xff; SLOT]; 8],
                limit: SLOT,
                writes: 0,
                flushes: 0,
                buffered: None,
                cut_flush: false,
                erases: 0,
                cut_erase: false,
                flash,
            },
        }
    }

    #[test]
    fn no_overlap_with_firmware_or_qmk() {
        for (blocks, base) in [(0, 0x3c000), (1, 0x38000)] {
            let l = Layout::detect(blocks, 7, base).unwrap();
            assert_eq!(l.address(0), Ok(base));
            assert_eq!(l.address(7).unwrap() + SLOT, base + 2 * BLOCK);
            assert!(l.address(8).is_err());
            assert!(Layout::detect(blocks, 7, base + 1).is_err());
        }
        let l = Layout::detect(2, 4, 0x38000).unwrap();
        assert_eq!(l.address(0), Ok(0x4400_0400));
        assert_eq!(l.address(1).unwrap() + SLOT, 0x4400_1400);
        assert!(l.address(2).is_err());
        for (blocks, page, end) in [(2, 3, 0x38000), (2, 4, 0x38001), (255, 0, 0), (0, 8, 0)] {
            assert!(Layout::detect(blocks, page, end).is_err());
        }
    }

    #[test]
    fn background_save_owns_its_bytes_and_verifies_before_completion() {
        for flash in [true, false] {
            let mut j = setup(flash);
            let mut pending = Pending::new();
            let mut data = [42; CAPACITY];
            pending.begin(&data).unwrap();
            data.fill(0);
            let mut out = [0; CAPACITY];
            for _ in 0..j.layout.slots() + 2 {
                assert_eq!(pending.begin(&data), Err(Error::Busy));
                j.advance(&mut pending).unwrap();
                assert_eq!(j.load(&mut out), Ok(None));
            }
            let chunk = j.layout.backend.chunk();
            for offset in (0..SLOT).step_by(chunk) {
                assert!(matches!(pending.step, Step::Program(0,n) if n==offset));
                assert_eq!(pending.begin(&data), Err(Error::Busy));
                assert_eq!(j.load(&mut out), Ok(None));
                j.advance(&mut pending).unwrap();
                assert_eq!(j.medium.writes, offset / chunk + 1);
                assert_eq!(j.medium.flushes, 0);
            }
            if !flash {
                assert!(matches!(pending.step, Step::Flush(0)));
                assert_eq!(j.load(&mut out), Ok(None));
                j.advance(&mut pending).unwrap();
                assert_eq!(j.medium.flushes, 1);
            }
            assert!(matches!(pending.step, Step::Verify(0)));
            assert_eq!(j.load(&mut out), Ok(Some(CAPACITY)));
            assert_eq!(out, [42; CAPACITY]);
            j.medium.slots[0][31] ^= 1;
            assert_eq!(j.finish(&mut pending), Err(Error::Verification));
            pending.begin(b"second").unwrap();
            j.finish(&mut pending).unwrap();
            assert_eq!(j.load(&mut out), Ok(Some(6)));
            assert_eq!(&out[..6], b"second");
        }
    }

    #[test]
    fn repeated_saves_crc_and_rollback() {
        assert_eq!(crc(b"123456789"), 0xcbf4_3926);
        for flash in [true, false] {
            let mut j = setup(flash);
            let mut out = [0; 1952];
            assert_eq!(j.load(&mut out), Ok(None));
            for value in 0..21 {
                j.save(&[value; 1952]).unwrap();
                j.save(&[value; 1952]).unwrap();
                assert_eq!(j.load(&mut out), Ok(Some(1952)));
                assert_eq!(out, [value; 1952]);
            }
            assert_eq!(j.medium.writes, 21 * SLOT / j.layout.backend.chunk());
            assert_eq!(j.medium.flushes, if flash { 0 } else { 21 });
            assert_eq!(j.medium.erases, if flash { 4 } else { 0 });
            let latest = j.scan().unwrap().newest.unwrap().0;
            j.medium.slots[latest][4] ^= 1;
            assert_eq!(j.load(&mut out), Ok(Some(1952)));
            assert_eq!(out, [19; 1952]);
        }
    }

    #[test]
    fn interrupted_flush_requires_a_fresh_save() {
        let mut j = setup(false);
        j.save(b"old").unwrap();
        let mut pending = Pending::new();
        pending.begin(b"new").unwrap();
        j.medium.cut_flush = true;
        assert_eq!(j.finish(&mut pending), Err(Error::Hardware));
        assert!(matches!(pending.step, Step::Idle));
        let mut out = [0; 3];
        assert_eq!(j.load(&mut out), Ok(Some(3)));
        assert_eq!(&out, b"old");
        j.medium.cut_flush = false;
        pending.begin(b"new").unwrap();
        j.finish(&mut pending).unwrap();
        assert_eq!(j.load(&mut out), Ok(Some(3)));
        assert_eq!(&out, b"new");
    }

    #[test]
    fn power_cut_during_sector_reuse() {
        for flash in [true, false] {
            let mut j = setup(flash);
            for i in 0..8 {
                j.save(&[i; CAPACITY]).unwrap()
            }
            for cut in [
                0,
                1,
                4,
                8,
                PAGE - 1,
                PAGE,
                2 * PAGE,
                3 * PAGE,
                SLOT - 4,
                SLOT - 1,
            ]
            .into_iter()
            .chain((0..SLOT).step_by(j.layout.backend.chunk()))
            {
                let mut interrupted = Journal {
                    layout: j.layout,
                    medium: j.medium.clone(),
                };
                interrupted.medium.limit = cut;
                assert_eq!(interrupted.save(&[8; CAPACITY]), Err(Error::Hardware));
                let mut out = [0; CAPACITY];
                assert_eq!(interrupted.load(&mut out), Ok(Some(CAPACITY)));
                assert_eq!(out, [7; CAPACITY]);
            }
            if flash {
                j.medium.cut_erase = true;
                assert_eq!(j.save(b"new"), Err(Error::Busy));
                let mut out = [0; CAPACITY];
                assert_eq!(j.load(&mut out), Ok(Some(CAPACITY)));
                assert_eq!(out, [7; CAPACITY]);
                j.save(b"new").unwrap();
            }
        }
    }

    #[test]
    fn foreign_data_and_bad_lengths_never_written() {
        for flash in [true, false] {
            let mut j = setup(flash);
            j.medium.slots[1][140] = 128;
            assert_eq!(j.load(&mut []), Err(Error::ForeignData));
            assert_eq!(j.save(b"new"), Err(Error::ForeignData));
            assert_eq!(j.save(&[0; CAPACITY + 1]), Err(Error::TooLarge));
            assert_eq!((j.medium.writes, j.medium.erases), (0, 0));
        }
    }

    #[test]
    fn generation_wrap_and_short_destination() {
        let mut j = setup(true);
        j.medium.slots[0] = record(b"previous", u32::MAX).unwrap();
        j.save(b"next").unwrap();
        assert_eq!(j.scan().unwrap().newest, Some((1, 0)));
        let mut out = [0; 3];
        assert_eq!(j.load(&mut out), Err(Error::TooLarge));
        assert_eq!(out, [0; 3]);
    }
}
