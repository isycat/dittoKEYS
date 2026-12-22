//! Drop CTRL v1. Follow Massdrop's S/G/mailbox/R transfer order, keeping the
//! monitor's serial transfers entirely in SRAM. Only the embedded helper can
//! issue flash commands. Review and export use a separately linked reader.
use firmware_image::update::{
    Error,
    device::{Identity, Link},
};

const BASE: usize = 0x20018000;
const MAIL: usize = BASE + 0x40;
const BUFFER: usize = BASE + 0x1000;
// Match mdloader's Windows transfer limit. Leave a short final USB packet
// in both directions, including at the end of an image or block.
const PACKET: usize = 500;
const READ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ctrl-read.bin"));
const WRITE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ctrl-write.bin"));
pub(super) const UPLOAD_MISMATCH: Error = Error::Applet("RAM upload did not verify");

fn packet_len(remaining: usize) -> usize {
    let n = remaining.min(PACKET);
    if n != 0 && n.is_multiple_of(64) {
        n - 4
    } else {
        n
    }
}

pub(super) trait Wire: Link {
    async fn send(&mut self, data: &[u8]) -> Result<(), Error>;
    async fn pause(&mut self, ms: u32) -> Result<(), Error>;
}

pub(super) struct Ram<'a, L> {
    wire: &'a mut L,
    loaded: bool,
    image: &'static [u8],
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .fold(0u32, |sum, w| sum.rotate_left(5) ^ u32::from_le_bytes(*w))
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

impl<'a, L: Wire> Ram<'a, L> {
    pub(super) fn new(wire: &'a mut L) -> Self {
        Self {
            wire,
            loaded: false,
            image: READ,
        }
    }
    pub(super) fn confirmed(wire: &'a mut L) -> Self {
        Self {
            wire,
            loaded: false,
            image: WRITE,
        }
    }
    async fn send_bytes(&mut self, addr: usize, data: &[u8]) -> Result<(), Error> {
        let mut off = 0;
        while off < data.len() {
            let n = packet_len(data.len() - off);
            self.wire
                .exchange(&format!("S{:08x},{n:08x}#", addr + off), &mut [])
                .await?;
            self.wire.send(&data[off..off + n]).await?;
            off += n;
        }
        Ok(())
    }
    async fn receive(&mut self, addr: usize, out: &mut [u8]) -> Result<(), Error> {
        let mut off = 0;
        while off < out.len() {
            let n = packet_len(out.len() - off);
            self.wire
                .exchange(
                    &format!("R{:08x},{n:08x}#", addr + off),
                    &mut out[off..off + n],
                )
                .await?;
            off += n;
        }
        Ok(())
    }
    // A Web Serial write can be split inside a binary S payload. Only repair
    // a completed readback mismatch, never a transport error. Addresses and
    // values come exclusively from the embedded helper, never from the port.
    #[cfg(target_family = "wasm")]
    async fn repair_helper(&mut self, check: &mut [u8]) -> Result<(), Error> {
        if self.image.len() > BUFFER - BASE || !self.image.len().is_multiple_of(4) {
            return Err(Error::Geometry);
        }
        for (i, word) in self.image.as_chunks::<4>().0.iter().enumerate() {
            if check[i * 4..i * 4 + 4] == *word {
                continue;
            }
            let addr = BASE + i * 4;
            let value = u32::from_le_bytes(*word);
            self.wire
                .exchange(&format!("W{addr:08x},{value:08x}#"), &mut [])
                .await?;
            let mut readback = [0; 4];
            self.wire
                .exchange(&format!("w{addr:08x},#"), &mut readback)
                .await?;
            if readback != *word {
                return Err(UPLOAD_MISMATCH);
            }
        }
        // A word check alone cannot establish that adjacent code is intact.
        self.receive(BASE, check).await
    }

    async fn load(&mut self) -> Result<(), Error> {
        if self.loaded {
            return Ok(());
        }
        self.send_bytes(BASE, self.image).await?;
        let mut check = vec![0; self.image.len()];
        self.receive(BASE, &mut check).await?;
        #[cfg(target_family = "wasm")]
        if check != self.image {
            self.repair_helper(&mut check).await?;
        }
        if check != self.image {
            return Err(UPLOAD_MISMATCH);
        }
        self.loaded = true;
        Ok(())
    }
    fn validate(&self, cmd: u32, addr: usize, n: usize) -> Result<(), Error> {
        let end = addr.checked_add(n).ok_or(Error::Geometry)?;
        if n == 0 || n > 8192 || end > 0x40000 || (addr | n) & 3 != 0 {
            return Err(Error::Geometry);
        }
        if cmd != 3
            && (self.image != WRITE
                || addr < 0x4000
                || end > 0x38000
                || !match cmd {
                    2 => addr == 0x4000 && n == 512,
                    0x13 => n == 8192 && addr.is_multiple_of(8192),
                    0x20 => {
                        addr >= 0x4200 && (addr | n).is_multiple_of(512) && addr % 8192 + n <= 8192
                    }
                    _ => false,
                })
        {
            return Err(Error::Protected);
        }
        Ok(())
    }
    async fn run(&mut self, cmd: u32, addr: usize, n: usize, sum: u32) -> Result<u32, Error> {
        self.validate(cmd, addr, n)?;
        self.load().await?;
        let fields = [
            cmd,
            u32::MAX,
            BUFFER as u32,
            n as u32,
            addr as u32,
            !(addr as u32),
            !(n as u32),
            !cmd,
            sum,
        ];
        let mut bytes = [0u8; 36];
        for (field, word) in fields.iter().zip(bytes.chunks_exact_mut(4)) {
            word.copy_from_slice(&field.to_le_bytes());
        }
        self.send_bytes(MAIL, &bytes).await?;
        {
            let mut check = [0; 36];
            self.receive(MAIL, &mut check).await?;
            if check != bytes {
                return Err(Error::Applet("RAM request did not verify"));
            }
        }
        self.wire.exchange("G20018000#", &mut []).await?;
        let start = self.now_ms();
        for attempt in 0..100 {
            if cmd != 3 || attempt > 0 {
                self.wire
                    .pause(if matches!(cmd, 0x13 | 0x20) { 10 } else { 1 })
                    .await?;
            }
            // Read status, byte count and checksum in one round trip.
            let mut reply = [0; 36];
            self.receive(MAIL, &mut reply).await?;
            let word = |i: usize| u32::from_le_bytes(reply.as_chunks::<4>().0[i]);
            let result = word(0);
            if result == !cmd {
                if word(1) != 0 || word(2) != n as u32 || reply[12..32] != bytes[12..32] {
                    return Err(Error::Applet("keyboard rejected the transfer"));
                }
                return Ok(word(8));
            }
            if result != cmd || self.now_ms().saturating_sub(start) > 500 {
                break;
            }
        }
        Err(Error::Applet("keyboard did not complete the transfer"))
    }
}
impl<L: Wire> Link for Ram<'_, L> {
    fn now_ms(&self) -> u64 {
        self.wire.now_ms()
    }
    async fn exchange(&mut self, c: &str, reply: &mut [u8]) -> Result<(), Error> {
        self.wire.exchange(c, reply).await
    }
    async fn version(&mut self) -> Result<Vec<u8>, Error> {
        self.wire.version().await
    }
    async fn read_flash(&mut self, start: usize, out: &mut [u8]) -> Result<(), Error> {
        for (i, b) in out.chunks_mut(8192).enumerate() {
            let addr = start + i * 8192;
            let sum = self.run(3, addr, b.len(), 0).await?;
            self.receive(BUFFER, b).await?;
            if checksum(b) != sum {
                return Err(Error::ReadConflict(addr as u32));
            }
        }
        Ok(())
    }
    async fn program_page(
        &mut self,
        _id: Identity,
        addr: usize,
        page: &[u8; 512],
    ) -> Result<(), Error> {
        self.validate(2, addr, 512)?;
        self.load().await?;
        self.send_bytes(BUFFER, page).await?;
        let mut check = [0; 512];
        self.receive(BUFFER, &mut check).await?;
        if check != *page {
            return Err(Error::Applet("page transfer did not verify"));
        }
        self.run(2, addr, 512, checksum(page)).await.map(|_| ())
    }
    async fn program_pages(
        &mut self,
        _id: Identity,
        addr: usize,
        pages: &[u8],
    ) -> Result<(), Error> {
        self.validate(0x20, addr, pages.len())?;
        self.load().await?;
        self.send_bytes(BUFFER, pages).await?;
        // The helper checks the entire CRC before touching the page buffer.
        // The host reads back each batch before advancing to the next block.
        self.run(0x20, addr, pages.len(), crc32(pages))
            .await
            .map(|_| ())
    }
    async fn erase_block(&mut self, _id: Identity, addr: usize) -> Result<(), Error> {
        self.run(0x13, addr, 8192, 0).await.map(|_| ())
    }
}

#[cfg(test)]
#[path = "loader_ram_tests.rs"]
mod tests;
