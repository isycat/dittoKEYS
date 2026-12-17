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
const READ: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ctrl-read.bin"));
const WRITE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ctrl-write.bin"));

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
        for (i, b) in data.chunks(240).enumerate() {
            self.wire
                .exchange(
                    &format!("S{:08x},{:08x}#", addr + i * 240, b.len()),
                    &mut [],
                )
                .await?;
            self.wire.send(b).await?;
        }
        Ok(())
    }
    async fn receive(&mut self, addr: usize, out: &mut [u8]) -> Result<(), Error> {
        let mut off = 0;
        while off < out.len() {
            let mut n = (out.len() - off).min(240);
            if n.is_multiple_of(64) {
                n -= 4
            }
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
    async fn load(&mut self) -> Result<(), Error> {
        if self.loaded {
            return Ok(());
        }
        self.send_bytes(BASE, self.image).await?;
        let mut check = vec![0; self.image.len()];
        self.receive(BASE, &mut check).await?;
        if check != self.image {
            return Err(Error::Applet("RAM upload did not verify"));
        }
        self.loaded = true;
        Ok(())
    }
    async fn word(&mut self, index: usize) -> Result<u32, Error> {
        let mut bytes = [0; 4];
        self.wire
            .exchange(&format!("w{:08x},#", MAIL + 4 * index), &mut bytes)
            .await?;
        Ok(u32::from_le_bytes(bytes))
    }
    async fn run(&mut self, cmd: u32, addr: usize, n: usize, sum: u32) -> Result<(), Error> {
        let end = addr.checked_add(n).ok_or(Error::Geometry)?;
        if n == 0 || n > 8192 || end > 0x40000 || (addr | n) & 3 != 0 {
            return Err(Error::Geometry);
        }
        if cmd != 3
            && (self.image != WRITE
                || addr < 0x4000
                || end > 0x38000
                || !matches!((cmd, n), (2, 512) | (0x13, 8192))
                || !addr.is_multiple_of(n))
        {
            return Err(Error::Protected);
        }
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
        for _ in 0..100 {
            self.wire.pause(if cmd == 0x13 { 10 } else { 1 }).await?;
            let result = self.word(0).await?;
            if result == !cmd {
                if self.word(1).await? != 0 || self.word(2).await? != n as u32 {
                    return Err(Error::Applet("keyboard rejected the transfer"));
                }
                return Ok(());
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
            self.run(3, addr, b.len(), 0).await?;
            let sum = self.word(8).await?;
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
        self.load().await?;
        self.send_bytes(BUFFER, page).await?;
        let mut check = [0; 512];
        self.receive(BUFFER, &mut check).await?;
        if check != *page {
            return Err(Error::Applet("page transfer did not verify"));
        }
        self.run(2, addr, 512, checksum(page)).await
    }
    async fn erase_block(&mut self, _id: Identity, addr: usize) -> Result<(), Error> {
        self.run(0x13, addr, 8192, 0).await
    }
}

#[cfg(test)]
#[path = "loader_ram_tests.rs"]
mod tests;
