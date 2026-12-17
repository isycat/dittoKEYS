//! AW20216S PWM page, in SW1/CS1 through SW12/CS18 register order.
#![no_std]
#![forbid(unsafe_code)]

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channels([u8; 3]);

impl Channels {
    pub const fn new(sw: u8, cs: [u8; 3]) -> Self {
        assert!(sw >= 1 && sw <= 12);
        let mut registers = [0; 3];
        let mut i = 0;
        while i < 3 {
            assert!(cs[i] >= 1 && cs[i] <= 18);
            registers[i] = (sw - 1) * 18 + cs[i] - 1;
            i += 1;
        }
        assert!(cs[0] != cs[1] && cs[0] != cs[2] && cs[1] != cs[2]);
        Self(registers)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Led {
    pub key: Option<usize>,
    pub pixel: [u8; 2],
    pub chip: usize,
    pub channels: Channels,
}

#[derive(Clone, Copy)]
pub struct Frame([u8; 216]);
impl Frame {
    pub const OFF: Self = Self([0; 216]);
    pub fn set(&mut self, channels: Channels, color: [u8; 3]) {
        for (reg, value) in channels.0.into_iter().zip(color) {
            self.0[reg as usize] = value;
        }
    }
    pub const fn pwm(&self) -> &[u8; 216] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_channels_and_last_register() {
        let mut frame = Frame::OFF;
        frame.set(Channels::new(1, [2, 1, 3]), [10, 20, 30]);
        frame.set(Channels::new(12, [18, 17, 16]), [40, 50, 60]);
        assert_eq!(frame.pwm()[..3], [20, 10, 30]);
        assert_eq!(frame.pwm()[213..], [60, 50, 40]);
        assert!(frame.pwm()[3..213].iter().all(|&b| b == 0));
    }
}
