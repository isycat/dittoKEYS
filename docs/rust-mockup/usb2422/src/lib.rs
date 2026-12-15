//! USB2422 hub: writes the configuration registers over SMBus, then attaches.
//! Generic: the board passes its ids, strings and port settings.
#![no_std]

use embedded_hal::i2c::I2c;

pub struct Config {
    pub vid: u16, pub pid: u16, pub did: u16,
    pub manufacturer: &'static str, pub product: &'static str,
    pub max_power_ma: u16,
    /// Bit per downstream port whose USB lines are swapped on the PCB.
    pub port_swap: u8,
    pub non_removable: u8,
}

pub struct Usb2422<B> { bus: B, addr: u8 }

impl<B: I2c> Usb2422<B> {
    pub fn new(bus: B, addr7: u8) -> Self { Self { bus, addr: addr7 } }

    pub fn configure(&mut self, c: &Config) -> Result<(), B::Error> {
        let mut regs = [0u8; 256];
        regs[0x00..0x02].copy_from_slice(&c.vid.to_le_bytes());
        regs[0x02..0x04].copy_from_slice(&c.pid.to_le_bytes());
        regs[0x04..0x06].copy_from_slice(&c.did.to_le_bytes());
        regs[0x06] = 0x9B; // CFG1: self-powered, individual port power, high-speed
        regs[0x07] = 0x20; // CFG2
        regs[0x08] = 0x02; // CFG3: string descriptors enabled
        regs[0x09] = c.non_removable;
        regs[0x0E] = (c.max_power_ma / 2) as u8;
        regs[0xFA] = c.port_swap;
        put_string(&mut regs, 0x13, 0x54, c.manufacturer); // length reg, UTF-16LE start
        put_string(&mut regs, 0x14, 0x92, c.product);
        // SMBus block writes of 32 bytes: [offset, count, data...]
        for off in (0..256).step_by(32) {
            let mut blk = [0u8; 34];
            blk[0] = off as u8;
            blk[1] = 32;
            blk[2..].copy_from_slice(&regs[off..off + 32]);
            self.bus.write(self.addr, &blk)?;
        }
        Ok(())
    }

    /// Status/command register: USB_ATTACH. The hub appears on the bus after this.
    pub fn attach(&mut self) -> Result<(), B::Error> { self.bus.write(self.addr, &[0xFF, 1, 0x01]) }
}

fn put_string(regs: &mut [u8; 256], len_reg: usize, start: usize, s: &str) {
    let mut n = 0;
    for (i, u) in s.encode_utf16().take(31).enumerate() {
        regs[start + 2 * i..start + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
        n += 1;
    }
    regs[len_reg] = n as u8;
}
