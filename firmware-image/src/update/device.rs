//! Experimental Drop SAM-BA transaction for dedicated test hardware.
//! The wire format follows Massdrop/mdloader. NVMCTRL operations follow
//! SAM D5x/E5x DS60001507 section 25, not mdloader's bulk erase applet.
//! No commands for fuses, unlock, bank swap, chip erase or SmartEEPROM.
use super::*;
use crate::samba::{Loader, RegisterError};
use alloc::format;

#[allow(async_fn_in_trait)]
pub trait Link: Sized {
    /// Monotonic milliseconds, independent of the transport's I/O timeouts.
    fn now_ms(&self) -> u64;
    /// Exact-length binary response. An empty buffer means no reply.
    /// The transport must bound every I/O and never retry a failed write.
    async fn exchange(&mut self, command: &str, reply: &mut [u8]) -> Result<(), Error>;
    async fn version(&mut self) -> Result<Vec<u8>, Error>;

    /// Alternate monitors can use a RAM helper in place of direct reads.
    async fn read_flash(&mut self, start: usize, out: &mut [u8]) -> Result<(), Error> {
        direct_read(self, start, out).await
    }

    /// Load and commit one aligned application page in manual mode.
    async fn program_page(
        &mut self,
        id: Identity,
        addr: usize,
        page: &[u8; 512],
    ) -> Result<(), Error> {
        direct_program(self, id, addr, page).await
    }

    /// Contiguous non-vector pages in one erase block. A RAM helper may
    /// handle the batch as one transfer. Direct monitors keep the per-page
    /// ready and address checks, including on the last page of a batch.
    async fn program_pages(
        &mut self,
        id: Identity,
        addr: usize,
        pages: &[u8],
    ) -> Result<(), Error> {
        writable_batch(id, addr, pages.len())?;
        for (i, page) in pages.as_chunks::<PAGE>().0.iter().enumerate() {
            program(self, id, addr + i * PAGE, page).await?;
        }
        Ok(())
    }

    /// Erase one aligned 8 KiB application block in manual mode.
    async fn erase_block(&mut self, id: Identity, addr: usize) -> Result<(), Error> {
        put(self, id, ADDR, addr as u32).await?;
        command(self, id, Command::Erase(addr)).await
    }
}

const CTRL: u32 = 0x41004000;
const CMD: u32 = CTRL + 4;
const INTENSET: u32 = CTRL + 0x0e;
const FLAGS: u32 = CTRL + 0x10;
const STATUS: u32 = CTRL + 0x12;
const ADDR: u32 = CTRL + 0x14;
const RUNLOCK: u32 = CTRL + 0x18;
const MCLK_AHBMASK: u32 = 0x4000_0810;
const CMCC_SR: u32 = 0x4100_600c;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub uid: [u8; 16],
    pub sblk: u8,
    chip: u32,
    loader: Loader,
    hardware_boot_protected: bool,
}
impl Identity {
    pub fn hardware_boot_protected(&self) -> bool {
        self.hardware_boot_protected
    }
}

async fn word(link: &mut impl Link, address: u32) -> Result<u32, Error> {
    let mut b = [0; 4];
    link.exchange(&format!("w{address:08x},#"), &mut b).await?;
    Ok(u32::from_le_bytes(b))
}
async fn half(link: &mut impl Link, address: u32) -> Result<u16, Error> {
    let mut b = [0; 2];
    link.exchange(&format!("h{address:08x},#"), &mut b).await?;
    Ok(u16::from_le_bytes(b))
}
// Last line of defense at the transport boundary, independently of the
// simulator, recovery contents and the device's BOOTPROT fuse setting.
fn writable(id: Identity, address: usize, len: usize) -> Result<(), Error> {
    if id.sblk > 7
        || !matches!(len, 4 | PAGE | BLOCK)
        || !address.is_multiple_of(len)
        || address < 0x4000
        || address < BASE
        || address.checked_add(len).is_none_or(|end| {
            end > 0x38000 || end > APPLICATION.end as usize || end > mapped_end(id)
        })
    {
        return Err(Error::Geometry);
    }
    Ok(())
}

fn writable_batch(id: Identity, address: usize, len: usize) -> Result<(), Error> {
    if address == BASE || len == 0 || !len.is_multiple_of(PAGE) || len > BLOCK - address % BLOCK {
        return Err(Error::Geometry);
    }
    writable(id, address, PAGE)?;
    writable(id, address + len - PAGE, PAGE)
}
async fn put(link: &mut impl Link, id: Identity, address: u32, value: u32) -> Result<(), Error> {
    if address == ADDR {
        writable(id, value as usize, BLOCK)?;
    } else {
        writable(id, address as usize, 4)?;
    }
    link.exchange(&format!("W{address:08x},{value:08x}#"), &mut [])
        .await
}
async fn control(link: &mut impl Link, value: u16) -> Result<(), Error> {
    link.exchange(&format!("H{CTRL:08x},{value:04x}#"), &mut [])
        .await?;
    let actual = half(link, CTRL).await?;
    if actual != value {
        return Err(Error::Register(RegisterError::Ctrla {
            value: actual,
            expected: value,
        }));
    }
    Ok(())
}
// NVMCTRL.CACHEDIS only controls the two line buffers in NVMCTRL.
// CMCC is independent. Require a clocked, inactive controller before
// trusting flash reads. Never change the loader's clocks or cache state.
async fn require_uncached(link: &mut impl Link) -> Result<(), Error> {
    let clocks = word(link, MCLK_AHBMASK).await?;
    if clocks & (1 << 8) == 0 {
        return Err(Error::Register(RegisterError::Ahbmask(clocks)));
    }
    let cache = word(link, CMCC_SR).await?;
    if cache != 0 {
        return Err(Error::Register(RegisterError::Cmcc(cache)));
    }
    Ok(())
}
async fn uid(link: &mut impl Link) -> Result<[u8; 16], Error> {
    require_uncached(link).await?;
    let mut uid = [0; 16];
    for (out, addr) in uid
        .chunks_exact_mut(4)
        .zip([0x008061fc, 0x00806010, 0x00806014, 0x00806018])
    {
        out.copy_from_slice(&word(link, addr).await?.to_le_bytes());
    }
    if uid == [0; 16] || uid == [0xff; 16] {
        return Err(Error::Device);
    }
    Ok(uid)
}

pub async fn identify(link: &mut impl Link) -> Result<Identity, Error> {
    let mut probe = Probe::identification();
    loop {
        if let Some((chip, loader, sblk, hardware_boot_protected)) = probe.hardware() {
            return Ok(Identity {
                chip,
                hardware_boot_protected,
                loader,
                sblk,
                uid: uid(link).await?,
            });
        }
        let request = probe.request().ok_or(Error::Probe)?;
        let bytes = if let Some(n) = probe.reply_len() {
            let mut buf = vec![0; n];
            link.exchange(&request, &mut buf).await?;
            buf
        } else {
            link.version().await?
        };
        probe.receive(&bytes, true).map_err(|e| match e {
            crate::samba::Error::Version(reply) => Error::Version(reply),
            crate::samba::Error::Register(issue) => Error::Register(issue),
            _ => Error::Probe,
        })?;
    }
}

async fn ready(link: &mut impl Link, id: Identity, loading: bool) -> Result<(), Error> {
    let mut value = 0;
    // DS60001507F table 54-40 allows 200 ms for a block erase. A loader
    // running in the other bank may answer many polls within that interval.
    // The iteration limit is a backstop for a broken or frozen host clock.
    let mut first_busy = None;
    for _ in 0..65_536 {
        value = half(link, STATUS).await?;
        if !id.hardware_boot_protected && value & !0xf != 0x0f10 {
            break;
        }
        if id.hardware_boot_protected && value & 0x0f30 != 0x0d10 {
            break;
        }
        if value & 1 == 0 {
            let now = link.now_ms();
            let start = *first_busy.get_or_insert(now);
            if now < start || now - start >= 500 {
                break;
            }
            continue;
        }
        if value & 0xe != if loading { 4 } else { 0 } {
            break;
        }
        let flags = half(link, FLAGS).await?;
        if flags & 0x02fe != 0 {
            return Err(Error::Register(RegisterError::Intflag(flags)));
        }
        return require_uncached(link).await;
    }
    if !id.hardware_boot_protected {
        return Err(Error::Register(RegisterError::Profile {
            address: STATUS,
            value: value as u32,
            expected: if loading { 0x0f15 } else { 0x0f11 },
        }));
    }
    Err(Error::Register(RegisterError::Status { value, loading }))
}

async fn read(
    link: &mut impl Link,
    id: Identity,
    start: usize,
    out: &mut [u8],
) -> Result<(), Error> {
    if id.sblk > 7
        || out.is_empty()
        || !start.is_multiple_of(4)
        || !out.len().is_multiple_of(4)
        || start
            .checked_add(out.len())
            .is_none_or(|end| end > mapped_end(id))
    {
        return Err(Error::Geometry);
    }
    ready(link, id, false).await?;
    link.read_flash(start, out).await?;
    ready(link, id, false).await
}

async fn direct_read(link: &mut impl Link, start: usize, out: &mut [u8]) -> Result<(), Error> {
    // Stay below mdloader's Unix (250) and Windows (500) limits.
    // Keep word alignment and avoid ending on a full 64-byte USB packet.
    let mut offset = 0;
    while offset < out.len() {
        let mut len = (out.len() - offset).min(240);
        if len.is_multiple_of(64) {
            len -= 4;
        }
        let address = start + offset;
        link.exchange(
            &format!("R{address:08x},{len:08x}#"),
            &mut out[offset..offset + len],
        )
        .await?;
        offset += len;
    }
    // Some monitors may treat bulk flash reads differently from word
    // reads. Never trust either source when the vector words disagree.
    if matches!(start, 0 | BASE) && out.len() >= 8 {
        for offset in [0, 4] {
            let address = (start + offset) as u32;
            if word(link, address).await?.to_le_bytes() != out[offset..offset + 4] {
                return Err(Error::ReadConflict(address));
            }
        }
    }
    Ok(())
}

fn mapped_end(id: Identity) -> usize {
    SIZE - 2 * BLOCK * usize::from(id.sblk)
}

async fn snapshot(link: &mut impl Link, id: Identity) -> Result<Vec<u8>, Error> {
    if id.sblk > 7 || uid(link).await? != id.uid {
        return Err(Error::Device);
    }
    // SmartEEPROM backing blocks are outside the readable main array.
    // Use identical padding across snapshots. Never address the virtual
    // EEPROM or claim its contents were read through the main array.
    let mut bytes = vec![0; SIZE];
    // Read each vector table at its own boundary.
    for region in [BASE..mapped_end(id), 0..BASE] {
        let start = region.start;
        read(link, id, start, &mut bytes[region]).await?;
    }
    Ok(bytes)
}

pub struct Prepared {
    id: Identity,
    plan: Simulator,
    record: Vec<u8>,
}
pub async fn prepare(
    link: &mut impl Link,
    id: Identity,
    candidate: &[u8],
    backup: &[u8],
) -> Result<Prepared, Error> {
    let flash = snapshot(link, id).await?;
    prepared(
        id,
        Simulator::from_flash(candidate, backup, id.sblk, &flash)?,
    )
}

/// Read the installed application without erasing or programming anything.
/// Only v12 has an exact fingerprint. Other backups must pass the same
/// structural and CTRL marker checks as a manually supplied application.
pub async fn prepare_auto(
    link: &mut impl Link,
    id: Identity,
    candidate: &[u8],
) -> Result<Prepared, Error> {
    capture(link, id, candidate, false).await
}

/// Explicit fallback installation accepts only the exact known QMK v12
/// or an application that passes the standard dittoKEYS checks. The
/// selected file is never treated as proof of the installed contents.
pub async fn prepare_fallback(
    link: &mut impl Link,
    id: Identity,
    candidate: &[u8],
) -> Result<Prepared, Error> {
    capture(link, id, candidate, true).await
}

async fn capture(
    link: &mut impl Link,
    id: Identity,
    candidate: &[u8],
    fallback: bool,
) -> Result<Prepared, Error> {
    let flash = snapshot(link, id).await?;
    let installed = application(id, &flash)?;
    let plan = Simulator::checked(candidate, installed, id.sblk, &flash, true, fallback)?;
    prepared(id, plan)
}

/// Export only the application, never the bootloader, storage or recovery
/// metadata. Raw dittoKEYS images carry no explicit length, so only trailing
/// erased bytes can be trimmed. The known QMK v12 has an exact length.
pub async fn backup(link: &mut impl Link, id: Identity) -> Result<Vec<u8>, Error> {
    backup_matching(link, id, &[]).await
}

/// A shorter install erases only the blocks needed by its candidate. Old
/// code can survive beyond them. Use exact bundled bytes and erased padding
/// to identify the export boundary, never to truncate a recovery record.
pub async fn backup_matching(
    link: &mut impl Link,
    id: Identity,
    bundled: &[&[u8]],
) -> Result<Vec<u8>, Error> {
    let flash = snapshot(link, id).await?;
    let app = &flash[BASE..mapped_end(id).min(APPLICATION.end as usize)];
    let known = bundled
        .iter()
        .copied()
        .filter(|image| {
            app.starts_with(image)
                && compatible(image)
                && app
                    .get(image.len()..image.len().next_multiple_of(BLOCK))
                    .is_some_and(|padding| padding.iter().all(|&b| b == 0xff))
        })
        .max_by_key(|image| image.len());
    let installed = match known {
        Some(image) => &app[..image.len()],
        None => application(id, &flash)?,
    };
    // A standalone export has no subsequent install-time verification.
    // Re-read with shifted boundaries so stale chunks cannot pass merely
    // because they repeat at the same offsets in both transfers.
    let verify_len = installed
        .len()
        .next_multiple_of(if known.is_some() { BLOCK } else { 4 });
    let mut second = vec![0; verify_len];
    read(link, id, BASE, &mut second[..8]).await?;
    read(link, id, BASE + 8, &mut second[8..]).await?;
    if let Some(i) = app[..verify_len]
        .iter()
        .zip(second)
        .position(|(&a, b)| a != b)
    {
        return Err(Error::ReadConflict((BASE + i) as u32));
    }
    if uid(link).await? != id.uid {
        return Err(Error::Device);
    }
    Ok(installed.to_vec())
}

fn application(id: Identity, flash: &[u8]) -> Result<&[u8], Error> {
    let app = &flash[BASE..mapped_end(id).min(APPLICATION.end as usize)];
    if let Some(v12) = app
        .get(..fingerprint::V12_LEN)
        .filter(|bytes| fingerprint::is_v12(bytes))
    {
        return Ok(v12);
    }
    let last = app
        .iter()
        .rposition(|&b| b != 0xff)
        .ok_or(Error::Recovery)?;
    let bytes = &app[..=last];
    if !compatible(bytes) {
        return Err(Error::Recovery);
    }
    Ok(bytes)
}

fn prepared(id: Identity, plan: Simulator) -> Result<Prepared, Error> {
    let record = plan.recovery_record(id.uid)?;
    Ok(Prepared { id, plan, record })
}
impl Prepared {
    pub fn record(&self) -> &[u8] {
        &self.record
    }

    /// Bind an interactive review to this session's full readable flash.
    /// During recovery the persisted record only describes the original
    /// flash, not the contents of the blocks about to be overwritten.
    pub fn snapshot_digest(&self) -> [u32; 8] {
        fingerprint::sha256(self.plan.flash())
    }

    pub fn matches_review(&self, id: Identity, record: &[u8], snapshot: [u32; 8]) -> bool {
        self.id == id && self.record() == record && self.snapshot_digest() == snapshot
    }

    /// The caller must commit the record, close storage and reopen it.
    pub async fn install(
        self,
        link: &mut impl Link,
        readback: &[u8],
        progress: impl FnMut(Progress),
    ) -> Result<(), Error> {
        if self.record != readback {
            return Err(Error::Record);
        }
        apply(link, self.id, self.plan, progress).await
    }
}
/// Prepare an interactive restore without writing. Compare the identity,
/// record and snapshot_digest across review and confirmation. The returned
/// plan checks the same snapshot again immediately before the first write.
pub async fn prepare_recovery(
    link: &mut impl Link,
    id: Identity,
    record: &[u8],
) -> Result<Prepared, Error> {
    let flash = snapshot(link, id).await?;
    let plan = Simulator::cold_recover(record, id.uid, id.sblk, &flash)?;
    Ok(Prepared {
        id,
        plan,
        record: record.to_vec(),
    })
}

/// Inspect the on-disk recovery record against the actual connected
/// device without requiring a bootable application or writing anything.
pub async fn check_recovery(
    link: &mut impl Link,
    id: Identity,
    record: &[u8],
) -> Result<Progress, Error> {
    Ok(prepare_recovery(link, id, record).await?.plan.progress())
}

pub async fn recover(
    link: &mut impl Link,
    id: Identity,
    record: &[u8],
    progress: impl FnMut(Progress),
) -> Result<(), Error> {
    prepare_recovery(link, id, record)
        .await?
        .install(link, record, progress)
        .await
}

enum Command {
    Erase(usize),
    Clear,
    Write(usize),
}
async fn command(link: &mut impl Link, id: Identity, op: Command) -> Result<(), Error> {
    let cmd = match op {
        Command::Erase(block) => {
            writable(id, block, BLOCK)?;
            ensure_address(link, block).await?;
            0xa501
        }
        Command::Clear => 0xa515,
        Command::Write(page) => {
            writable(id, page, PAGE)?;
            ensure_address(link, page + PAGE - 4).await?;
            0xa503
        }
    };
    link.exchange(&format!("H{CMD:08x},{cmd:04x}#"), &mut [])
        .await?;
    ready(link, id, false).await
}
async fn ensure_address(link: &mut impl Link, addr: usize) -> Result<(), Error> {
    let value = word(link, ADDR).await?;
    if value != addr as u32 {
        return Err(Error::Register(RegisterError::Addr {
            value,
            expected: addr as u32,
        }));
    }
    Ok(())
}

async fn program(
    link: &mut impl Link,
    id: Identity,
    addr: usize,
    page: &[u8; PAGE],
) -> Result<(), Error> {
    writable(id, addr, PAGE)?;
    ready(link, id, false).await?;
    link.program_page(id, addr, page).await?;
    ready(link, id, false).await
}

async fn direct_program(
    link: &mut impl Link,
    id: Identity,
    addr: usize,
    page: &[u8; PAGE],
) -> Result<(), Error> {
    writable(id, addr, PAGE)?;
    command(link, id, Command::Clear).await?; // clear page buffer
    for (i, bytes) in page.as_chunks::<4>().0.iter().enumerate() {
        let dest = addr + i * 4;
        put(link, id, dest as u32, u32::from_le_bytes(*bytes)).await?;
        // Especially important for the final vector page. There is no
        // ACK on W, so serialize each load against its latched address.
        ensure_address(link, dest).await?;
    }
    ready(link, id, true).await?;
    command(link, id, Command::Write(addr)).await
}

async fn compare(
    link: &mut impl Link,
    id: Identity,
    plan: &Simulator,
    addr: usize,
    len: usize,
) -> Result<(), Error> {
    let mut bytes = vec![0; len];
    read(link, id, addr, &mut bytes).await?;
    if let Some(i) = bytes
        .iter()
        .zip(&plan.flash()[addr..addr + len])
        .position(|(a, b)| a != b)
    {
        return Err(Error::Mismatch((addr + i) as u32));
    }
    Ok(())
}

async fn apply(
    link: &mut impl Link,
    id: Identity,
    mut plan: Simulator,
    mut notify: impl FnMut(Progress),
) -> Result<(), Error> {
    // Recheck identity, all bytes and locks after the potentially long
    // durable save. An interrupted or swapped session cannot proceed.
    if identify(link).await? != id {
        return Err(Error::Device);
    }
    if snapshot(link, id).await? != plan.flash() {
        return Err(Error::Protected);
    }
    let mask = ((1u32 << plan.progress.blocks) - 1) << (BASE / BLOCK);
    let value = word(link, RUNLOCK).await?;
    if value & mask != mask {
        return Err(Error::Register(RegisterError::Runlock { value, mask }));
    }
    let enabled = half(link, INTENSET).await?;
    if enabled != 0 {
        return Err(Error::Register(RegisterError::Intenset(enabled)));
    }
    let ctrl = half(link, CTRL).await?;
    let manual = (ctrl & !0x30) | 0xc000;
    control(link, manual).await?;
    // On a transport fault, stop immediately. Never issue cleanup writes
    // against an unknown session. A fresh loader boot resets NVMCTRL.
    while plan.progress.phase != Phase::Complete {
        notify(plan.progress);
        let phase = plan.progress.phase;
        let addr = BASE.checked_add(plan.offset).ok_or(Error::Geometry)?;
        let len = if phase == Phase::Erase { BLOCK } else { PAGE };
        writable(id, addr, len)?;
        if plan.offset + len > plan.span() {
            return Err(Error::Geometry);
        }
        match phase {
            Phase::Erase => {
                ready(link, id, false).await?;
                link.erase_block(id, addr).await?;
                ready(link, id, false).await?;
            }
            Phase::Program => {
                let bytes = (plan.progress.pages * PAGE)
                    .checked_sub(plan.offset)
                    .ok_or(Error::Geometry)?
                    .min(BLOCK - addr % BLOCK);
                writable_batch(id, addr, bytes)?;
                if plan.offset + bytes > plan.span() {
                    return Err(Error::Geometry);
                }
                // Materialize the exact pages (including erased padding)
                // in the simulator before handing the batch to the link.
                let first = plan.progress;
                for _ in 0..bytes / PAGE {
                    if plan.progress.phase != Phase::Program {
                        return Err(Error::State);
                    }
                    plan.step()?;
                }
                ready(link, id, false).await?;
                link.program_pages(id, addr, &plan.flash()[addr..addr + bytes])
                    .await?;
                ready(link, id, false).await?;
                compare(link, id, &plan, addr, bytes).await?;
                // Preserve per-page progress, only after successful readback.
                for done in first.done + 1..plan.progress.done {
                    notify(Progress { done, ..first });
                }
                continue;
            }
            Phase::Activate => {
                if addr != BASE || snapshot(link, id).await? != plan.flash() {
                    return Err(Error::Protected);
                }
                program(link, id, addr, &plan.expected(plan.offset)).await?;
            }
            Phase::Verify => {
                // Each batch and erased block already had a physical readback.
                // Verify the simulator page now, then compare the entire device
                // snapshot before activation, including all untouched regions.
                plan.step()?;
                continue;
            }
            _ => return Err(Error::State),
        }
        plan.step()?;
        compare(link, id, &plan, addr, len).await?;
    }
    control(link, ctrl).await?;
    if snapshot(link, id).await? != plan.flash() {
        return Err(Error::Protected);
    }
    notify(plan.progress);
    Ok(())
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod device_tests;
