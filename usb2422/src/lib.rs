#![no_std]
use embedded_hal::{delay::DelayNs, i2c::I2c};

pub struct Config<'a> {
    pub ids: [u16; 3],
    pub strings: [&'a str; 3],
    pub self_powered: bool,
    pub full_speed_only: bool,
    pub bus_power_ma: u16,
    pub controller_ma: u16,
    pub include_terminator: bool,
}
impl Config<'_> {
    pub fn registers(&self) -> [u8; 256] {
        let mut regs = [0; 256];
        for (slot, id) in regs.chunks_exact_mut(2).zip(self.ids) {
            slot.copy_from_slice(&id.to_le_bytes());
        }
        regs[6] = u8::from(self.self_powered) << 7 | u8::from(self.full_speed_only) << 5;
        regs[8] = 1;
        regs[13] = self.bus_power_ma.min(510).div_ceil(2) as u8;
        regs[15] = self.controller_ma.min(510).div_ceil(2) as u8;
        for (i, s) in self.strings.iter().enumerate() {
            let mut n = 0;
            for ch in s.chars() {
                if n + ch.len_utf16() + usize::from(self.include_terminator) > 31 {
                    break;
                }
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    let offset = 0x16 + i * 62 + n * 2;
                    regs[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
                    n += 1;
                }
            }
            regs[0x13 + i] = n as u8 + u8::from(self.include_terminator);
        }
        regs[255] = 1;
        regs
    }
    /// The final SMBus block sets USB_ATTACH. An earlier error leaves the hub detached.
    pub fn attach<B: I2c>(
        &self,
        bus: &mut B,
        address: u8,
        delay: &mut impl DelayNs,
    ) -> Result<(), B::Error> {
        let mut packet = [0; 34];
        packet[1] = 32;
        for (n, data) in self.registers().chunks_exact(32).enumerate() {
            packet[0] = (n * 32) as u8;
            packet[2..].copy_from_slice(data);
            bus.write(address, &packet)?;
            delay.delay_us(100);
        }
        Ok(())
    }
}
#[test]
fn config_page() {
    let c = Config {
        ids: [0x04d8, 0xeec5, 0x0101],
        strings: ["Massdrop Inc.", "Massdrop Hub", "Unavailable"],
        self_powered: true,
        full_speed_only: true,
        bus_power_ma: 40,
        controller_ma: 40,
        include_terminator: true,
    };
    let r = c.registers();
    assert_eq!(&r[..9], &[0xd8, 4, 0xc5, 0xee, 1, 1, 0xa0, 0, 1]);
    assert_eq!(&r[19..24], &[14, 13, 12, b'M', 0]);
    assert_eq!(r[0x54], b'M');
    assert_eq!(r[0x92], b'U');
    assert_eq!(r[255], 1);
}
