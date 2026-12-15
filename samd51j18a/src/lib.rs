#![no_std]

pub mod bootloader;
#[cfg(any(test, target_os = "none"))]
pub mod storage;

pub const FLASH_BYTES: u32 = 256 * 1024;
pub const RAM_START: u32 = 0x2000_0000;
pub const RAM_END: u32 = RAM_START + 128 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum ImageError {
    Region,
    Size,
    Stack,
    Reset,
}

/// Basic vector and range checks only. These cannot establish a board identity.
pub fn check_image(image: &[u8], start: u32, end: u32) -> Result<(), ImageError> {
    if start >= end || end > FLASH_BYTES || start % 512 != 0 {
        return Err(ImageError::Region);
    }
    if image.len() < 10 || image.len() > (end - start) as usize {
        return Err(ImageError::Size);
    }
    let word = |i: usize| u32::from_le_bytes(image[i..i + 4].try_into().unwrap());
    let stack = word(0);
    if stack <= RAM_START || stack > RAM_END || stack & 7 != 0 {
        return Err(ImageError::Stack);
    }
    let pc = word(4);
    if pc & 1 == 0 || pc < start + 8 || pc >= start + image.len() as u32 {
        return Err(ImageError::Reset);
    }
    Ok(())
}

#[cfg(target_os = "none")]
pub use atsamd_hal as hal;
#[cfg(target_os = "none")]
pub use {cortex_m, cortex_m_rt, usb_device};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v12_vectors_and_bad_images() {
        let mut v = [0; 56108];
        v[..8].copy_from_slice(&[0xc8, 0xba, 0, 0x20, 0x1d, 0xc7, 0, 0]);
        let check = |data: &[u8]| check_image(data, 0x4000, 0x3c000);
        assert_eq!(check(&v), Ok(()));
        assert_eq!(check(&v[..10]), Err(ImageError::Reset));
        v[2] = 3;
        assert_eq!(check(&v), Err(ImageError::Stack));
        v[2] = 0;
        v[4] = 0x1c;
        assert_eq!(check(&v), Err(ImageError::Reset));
        assert_eq!(check_image(&v, 0x4000, 0x5000), Err(ImageError::Size));
    }
}

pub struct Matrix<P, const R: usize, const C: usize> {
    pub rows: [P; R],
    pub columns: [P; C],
    pub settle_us: u32,
}
impl<
    P: embedded_hal::digital::OutputPin + embedded_hal::digital::InputPin,
    const R: usize,
    const C: usize,
> Matrix<P, R, C>
{
    pub fn scan(
        &mut self,
        delay: &mut impl embedded_hal::delay::DelayNs,
    ) -> Result<[u32; R], P::Error> {
        assert!(C <= 32);
        let mut result = [0; R];
        for (row, bits) in self.rows.iter_mut().zip(result.iter_mut()) {
            row.set_low()?;
            delay.delay_us(self.settle_us);
            let sample = self
                .columns
                .iter_mut()
                .enumerate()
                .try_for_each(|(n, pin)| {
                    *bits |= u32::from(pin.is_low()?) << n;
                    Ok(())
                });
            row.set_high()?;
            sample?;
        }
        Ok(result)
    }
}
#[cfg(target_os = "none")]
pub mod hid;
pub use embedded_hal;
