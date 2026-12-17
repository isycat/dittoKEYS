//! Experimental Drop SAM-BA transaction for dedicated test hardware.
//! The wire format follows Massdrop/mdloader. NVMCTRL operations follow
//! SAM D5x/E5x DS60001507 section 25, not mdloader's bulk erase applet.
//! No commands for fuses, unlock, bank swap, chip erase or SmartEEPROM.
use super::*;
use crate::samba::{Loader, RegisterError};
use alloc::format;

#[allow(async_fn_in_trait)]
pub trait Link {
    /// Monotonic milliseconds, independent of the transport's I/O timeouts.
    fn now_ms(&self) -> u64;
    /// Exact-length binary response. An empty buffer means no reply.
    /// The transport must bound every I/O and never retry a failed write.
    async fn exchange(&mut self, command: &str, reply: &mut [u8]) -> Result<(), Error>;
    async fn version(&mut self) -> Result<Vec<u8>, Error>;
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
    for (i, b) in out.chunks_mut(256).enumerate() {
        link.exchange(&format!("R{:08x},{:08x}#", start + 256 * i, b.len()), b)
            .await?;
    }
    ready(link, id, false).await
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
    read(link, id, 0, &mut bytes[..mapped_end(id)]).await?;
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
    prepare_snapshot(id, candidate, backup, &flash)
}

/// Read the installed application without erasing or programming anything.
/// Only v12 has an exact fingerprint. Other backups must pass the same
/// structural and CTRL marker checks as a manually supplied application.
pub async fn prepare_auto(
    link: &mut impl Link,
    id: Identity,
    candidate: &[u8],
) -> Result<Prepared, Error> {
    const V12_LEN: usize = 56_108;
    let flash = snapshot(link, id).await?;
    let app = &flash[BASE..mapped_end(id).min(APPLICATION.end as usize)];
    let backup = if let Some(v12) = app
        .get(..V12_LEN)
        .filter(|bytes| fingerprint::is_v12(bytes))
    {
        // Keep the exact length so unaccounted bytes in the erase span
        // still fail the erased-tail check in Simulator::from_flash.
        v12
    } else {
        // A previous application can extend beyond the new erase span.
        let last = app
            .iter()
            .rposition(|&b| b != 0xff)
            .ok_or(Error::Recovery)?;
        &app[..=last]
    };
    prepare_snapshot(id, candidate, backup, &flash)
}

fn prepare_snapshot(
    id: Identity,
    candidate: &[u8],
    backup: &[u8],
    flash: &[u8],
) -> Result<Prepared, Error> {
    let plan = Simulator::from_flash(candidate, backup, id.sblk, flash)?;
    let record = plan.recovery_record(id.uid)?;
    Ok(Prepared { id, plan, record })
}
impl Prepared {
    pub fn record(&self) -> &[u8] {
        &self.record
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
/// Inspect the on-disk recovery record against the actual connected
/// device without requiring a bootable application or writing anything.
pub async fn check_recovery(
    link: &mut impl Link,
    id: Identity,
    record: &[u8],
) -> Result<Progress, Error> {
    let flash = snapshot(link, id).await?;
    Ok(Simulator::cold_recover(record, id.uid, id.sblk, &flash)?.progress())
}

pub async fn recover(
    link: &mut impl Link,
    id: Identity,
    record: &[u8],
    progress: impl FnMut(Progress),
) -> Result<(), Error> {
    let flash = snapshot(link, id).await?;
    let plan = Simulator::cold_recover(record, id.uid, id.sblk, &flash)?;
    apply(link, id, plan, progress).await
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
        ready(link, id, false).await?;
        match phase {
            Phase::Erase => {
                put(link, id, ADDR, addr as u32).await?;
                command(link, id, Command::Erase(addr)).await?;
            }
            Phase::Program | Phase::Activate => {
                if phase == Phase::Activate {
                    if addr != BASE || snapshot(link, id).await? != plan.flash() {
                        return Err(Error::Protected);
                    }
                } else if addr == BASE {
                    return Err(Error::Geometry);
                }
                program(link, id, addr, &plan.expected(plan.offset)).await?;
            }
            Phase::Verify => {}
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
