//! GC9107 display. One tile at a time avoids allocating a 32 KiB frame.
use crate::board::{
    LCD_BACKLIGHT, LCD_CS, LCD_DC, LCD_OFFSET, LCD_RESET, LCD_SIZE, LCD_V1, LCD_V2, Lcd, Pin,
};
use sn32f290::{Registers, Spi0, Timeout};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Revision {
    V1,
    V2,
}

impl Revision {
    fn config(self) -> Lcd {
        match self {
            Self::V1 => LCD_V1,
            Self::V2 => LCD_V2,
        }
    }

    /// Command, argument bytes, then minimum delay in milliseconds.
    pub fn initialization(
        self,
        mut send: impl FnMut(u8, &[u8], u16) -> Result<(), Timeout>,
    ) -> Result<(), Timeout> {
        let panel = self.config();
        send(0xfe, &[], 5)?;
        send(0xef, &[], 5)?;
        for (command, value) in [
            (0xb6, 0x19),
            (0xac, 0xc0),
            (0xab, 0x0e),
            (0xa8, 0x19),
            (0x3a, 5),
        ] {
            send(command, &[value], 0)?;
        }
        if panel.inversion {
            send(0x21, &[], 0)?;
        }
        send(0x11, &[], 120)?;
        send(0x29, &[], 20)?;
        send(0x36, &[panel.madctl], 0)
    }
}

pub struct Display<R> {
    spi: Spi0<R>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DrawError {
    Bounds,
    PixelCount,
    Timeout,
}

impl<R: Registers> Display<R> {
    /// The delay callback may service the radio while waiting. Leave the
    /// backlight off until the first frame has been painted.
    pub fn init(
        mut spi: Spi0<R>,
        revision: Revision,
        mut delay_ms: impl FnMut(u16),
    ) -> Result<Self, Timeout> {
        for (pin, high) in [
            (LCD_CS, true),
            (LCD_DC, true),
            (LCD_BACKLIGHT, false),
            (LCD_RESET, true),
        ] {
            spi.pins.output(pin.bank(), 1 << pin.bit, high);
        }
        let mut lcd = Self { spi };
        delay_ms(20);
        lcd.set(LCD_RESET, false);
        delay_ms(20);
        lcd.set(LCD_RESET, true);
        delay_ms(200);
        lcd.selected(|d| {
            revision.initialization(|cmd, data, delay| {
                d.command(cmd, data)?;
                if delay != 0 {
                    delay_ms(delay);
                }
                Ok(())
            })
        })?;
        Ok(lcd)
    }

    fn set(&mut self, pin: Pin, high: bool) {
        self.spi.pins.level(pin.bank(), 1 << pin.bit, high);
    }

    fn selected(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<(), Timeout>,
    ) -> Result<(), Timeout> {
        self.set(LCD_CS, false);
        let result = f(self);
        self.set(LCD_CS, true);
        result
    }

    fn command(&mut self, cmd: u8, data: &[u8]) -> Result<(), Timeout> {
        self.set(LCD_DC, false);
        let result = self.spi.write(&[cmd]);
        self.set(LCD_DC, true);
        result?;
        if !data.is_empty() {
            self.spi.write(data)?;
        }
        Ok(())
    }

    pub fn backlight(&mut self, on: bool) {
        self.set(LCD_BACKLIGHT, on);
    }

    pub fn sleep(&mut self, sleep: bool, mut delay_ms: impl FnMut(u16)) -> Result<(), Timeout> {
        if sleep {
            self.backlight(false);
        }
        let sequence = if sleep {
            [(0x28, 20), (0x10, 5)]
        } else {
            [(0x11, 120), (0x29, 20)]
        };
        self.selected(|d| {
            for (cmd, delay) in sequence {
                d.command(cmd, &[])?;
                delay_ms(delay);
            }
            Ok(())
        })
    }

    /// Top-left pixel, width/height and row-major RGB565 pixels.
    pub fn draw(&mut self, x: u8, y: u8, w: u8, h: u8, pixels: &[u16]) -> Result<(), DrawError> {
        let [width, height] = LCD_SIZE;
        if w == 0 || h == 0 || w > width || h > height || x > width - w || y > height - h {
            return Err(DrawError::Bounds);
        }
        if pixels.len() != usize::from(w) * usize::from(h) {
            return Err(DrawError::PixelCount);
        }
        let x = x + LCD_OFFSET[0];
        let y = y + LCD_OFFSET[1];
        self.selected(|d| {
            d.command(0x2a, &[0, x, 0, x + w - 1])?;
            d.command(0x2b, &[0, y, 0, y + h - 1])?;
            d.command(0x2c, &[])?;
            for pixel in pixels {
                d.spi.write(&pixel.to_be_bytes())?;
            }
            Ok(())
        })
        .map_err(|_| DrawError::Timeout)
    }
}
