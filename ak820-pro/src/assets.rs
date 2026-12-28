//! Read the stock external SPI flash without erase or program commands.
use crate::{
    board::{FLASH_CS, LCD_SIZE},
    lcd::Display,
};
use sn32f290::{Registers, Spi1, Timeout};

pub const ASSET_BASE: u32 = 0xce_0000;
const CAPACITY: u32 = 1 << 24;
const INDEX: u32 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Bounds,
    InvalidIndex,
    Missing,
    Timeout,
    Display,
}

impl From<Timeout> for Error {
    fn from(_: Timeout) -> Self {
        Error::Timeout
    }
}

pub struct Flash<R>(Spi1<R>);

pub trait Storage {
    fn read(&mut self, address: u32, dst: &mut [u8]) -> Result<(), Error>;
}

impl<R: Registers> Flash<R> {
    pub fn new(mut bus: Spi1<R>) -> Self {
        bus.pins.output(FLASH_CS.bank(), 1 << FLASH_CS.bit, true);
        Self(bus)
    }
}

impl<R: Registers> Storage for Flash<R> {
    fn read(&mut self, address: u32, dst: &mut [u8]) -> Result<(), Error> {
        if address >= CAPACITY || dst.len() > (CAPACITY - address) as usize {
            return Err(Error::Bounds);
        }
        let [_, a, b, c] = address.to_be_bytes();
        self.0.pins.level(FLASH_CS.bank(), 1 << FLASH_CS.bit, false);
        let result = self
            .0
            .write(&[0x03, a, b, c])
            .and_then(|_| self.0.read(dst));
        self.0.pins.level(FLASH_CS.bank(), 1 << FLASH_CS.bit, true);
        Ok(result?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    address: u32,
    width: u8,
    height: u8,
    first: u8,
    count: u8,
}

impl Asset {
    /// Validate the index before issuing any pixel reads. All offsets are
    /// relative to the index sector and point to page-aligned RGB565 data.
    pub fn find(storage: &mut impl Storage, id: u16) -> Result<Self, Error> {
        let mut header = [0; 8];
        storage.read(ASSET_BASE, &mut header)?;
        if &header[..5] != b"AKAS\x01" || !(1..=32).contains(&header[5]) {
            return Err(Error::InvalidIndex);
        }
        let mut e = [0; 16];
        for i in 0..u32::from(header[5]) {
            storage.read(ASSET_BASE + 8 + 16 * i, &mut e)?;
            if u16::from_le_bytes([e[0], e[1]]) != id {
                continue;
            }
            let offset = u32::from_le_bytes([e[2], e[3], e[4], 0]);
            let (width, height, first, count) = (e[6], e[8], e[12], e[13]);
            let [w, h] = LCD_SIZE;
            let format_ok = match e[5] {
                0 => (first, count) == (0, 1),
                1 => {
                    e[10] == width
                        && e[11] == height
                        && count != 0
                        && first.checked_add(count - 1).is_some()
                }
                _ => false,
            };
            if !format_ok
                || e[7] != 0
                || e[9] != 0
                || !(1..=w).contains(&width)
                || !(1..=h).contains(&height)
                || offset < INDEX
                || !offset.is_multiple_of(256)
            {
                return Err(Error::InvalidIndex);
            }
            let address = ASSET_BASE + offset;
            let size = u32::from(width) * u32::from(height) * u32::from(count) * 2;
            if address + size > CAPACITY {
                return Err(Error::InvalidIndex);
            }
            return Ok(Self {
                address,
                width,
                height,
                first,
                count,
            });
        }
        Err(Error::Missing)
    }

    pub fn size(self) -> (u8, u8) {
        (self.width, self.height)
    }

    /// Images have one tile numbered zero. For fonts use the character code.
    pub fn tile_address(self, code: u8) -> Result<u32, Error> {
        let n = code.checked_sub(self.first).ok_or(Error::Bounds)?;
        if n >= self.count {
            return Err(Error::Bounds);
        }
        Ok(self.address + u32::from(n) * u32::from(self.width) * u32::from(self.height) * 2)
    }

    /// Stream short runs so the caller can service the UART between them.
    pub fn paint<R: Registers>(
        self,
        storage: &mut impl Storage,
        lcd: &mut Display<R>,
        code: u8,
        at: (u8, u8),
        mut service: impl FnMut(),
    ) -> Result<(), Error> {
        let [w, h] = LCD_SIZE;
        if at.0 > w - self.width || at.1 > h - self.height {
            return Err(Error::Bounds);
        }
        let mut address = self.tile_address(code)?;
        let mut buf = [0; 16];
        let mut pixels = [0; 8];
        for row in 0..self.height {
            for col in (0..self.width).step_by(8) {
                let n = usize::from((self.width - col).min(8));
                storage.read(address, &mut buf[..2 * n])?;
                address += (2 * n) as u32;
                for (i, p) in pixels[..n].iter_mut().enumerate() {
                    *p = u16::from_le_bytes([buf[2 * i], buf[2 * i + 1]]);
                }
                lcd.draw(at.0 + col, at.1 + row, n as u8, 1, &pixels[..n])
                    .map_err(|_| Error::Display)?;
                service();
            }
        }
        Ok(())
    }
}
