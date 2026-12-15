#![no_std]
use embedded_hal::i2c::I2c;

/// Page 0 LED control registers, preceded by the starting register address.
#[derive(Clone, Copy)]
pub struct Channels([u8; 25]);
impl Channels {
    pub const NONE: Self = Self([0; 25]);

    /// The chip numbers CS and SW from one. Return false for an invalid
    /// channel or an output that was already assigned.
    pub const fn enable(&mut self, cs: u8, sw: u8) -> bool {
        if cs == 0 || cs > 16 || sw == 0 || sw > 12 {
            return false;
        }
        let bit = (sw - 1) * 16 + (cs - 1);
        let byte = &mut self.0[1 + (bit / 8) as usize];
        let mask = 1 << (bit % 8);
        let available = *byte & mask == 0;
        *byte |= mask;
        available
    }
}

#[derive(Clone, Copy)]
pub struct Frame(pub [u8; 193]);
impl Frame {
    pub const OFF: Self = Self([0; 193]);
    pub fn set(&mut self, cs: u8, sw: [u8; 3], rgb: [u8; 3]) -> bool {
        if !(1..=16).contains(&cs) || sw.iter().any(|s| !(1..=12).contains(s)) {
            return false;
        }
        for (line, value) in sw.into_iter().zip(rgb) {
            self.0[usize::from((line - 1) * 16 + cs)] = value;
        }
        true
    }
}
pub struct Driver {
    pub address: u8,
    pub current_limit: u8,
}
impl Driver {
    fn page<B: I2c>(&self, b: &mut B, page: u8) -> Result<(), B::Error> {
        b.write(self.address, &[0xfe, 0xc5])?;
        b.write(self.address, &[0xfd, page])
    }
    pub fn current<B: I2c>(&self, b: &mut B, value: u8) -> Result<(), B::Error> {
        self.page(b, 3)?;
        b.write(self.address, &[1, value.min(self.current_limit)])?;
        self.page(b, 1)
    }
    pub fn init<B: I2c>(&self, b: &mut B, channels: &Channels) -> Result<(), B::Error> {
        self.page(b, 3)?;
        b.write(self.address, &[0, 0, 0])?;
        self.page(b, 1)?;
        b.write(self.address, &Frame::OFF.0)?;
        self.page(b, 0)?;
        b.write(self.address, &channels.0)?;
        self.page(b, 3)?;
        b.write(self.address, &[0, 1])?;
        self.page(b, 1)
    }
}
#[test]
fn channel_masks() {
    let mut c = Channels::NONE;
    for pair in [(0, 1), (1, 0), (17, 1), (1, 13)] {
        assert!(!c.enable(pair.0, pair.1));
    }
    assert!(c.enable(1, 1));
    assert!(c.enable(8, 1));
    assert!(c.enable(9, 1));
    assert!(c.enable(16, 12));
    assert!(!c.enable(8, 1));
    assert_eq!(&c.0[..3], &[0, 0x81, 1]);
    assert!(c.0[3..24].iter().all(|&b| b == 0));
    assert_eq!(c.0[24], 0x80);
}
#[test]
fn wiring() {
    let mut f = Frame::OFF;
    assert!(f.set(16, [11, 10, 12], [10, 20, 30]));
    assert_eq!((f.0[176], f.0[160], f.0[192]), (10, 20, 30));
    assert!(!f.set(0, [0, 1, 2], [1; 3]));
    assert_eq!(f.0[0], 0);
}
