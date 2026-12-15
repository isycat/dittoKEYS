//! IS31FL3733: 12 SW x 16 CS matrix, 192 PWM channels, global current (GCC).
//! Generic: knows nothing about any keyboard. The board passes the chip
//! addresses and an LED map (driver, CS, SW-R/G/B per LED).
#![no_std]

/// Where one RGB LED sits on a driver chain. CS 1..=16, SW 1..=12 as on the datasheet.
#[derive(Copy, Clone)]
pub struct RgbAddr { pub driver: u8, pub cs: u8, pub sw: [u8; 3] }

/// Bus that can send a whole PWM page in the background (e.g. a DMA I2C bus).
pub trait FrameBus: embedded_hal::i2c::I2c {
    fn is_busy(&mut self) -> bool;
    fn write_background(&mut self, addr: u8, data: &'static [u8]) -> bool;
}

pub struct Chain<B, const DRIVERS: usize> {
    bus: B,
    addrs: [u8; DRIVERS],
    map: &'static [RgbAddr],
    /// Per driver: 1 register-address byte + 192 PWM bytes, double buffered.
    pwm: [[[u8; 193]; DRIVERS]; 2],
    front: usize,
    next_driver: usize,
    gcc: u8,
    dirty_gcc: bool,
}

impl<B: FrameBus, const N: usize> Chain<B, N> {
    pub fn new(bus: B, addrs: [u8; N], map: &'static [RgbAddr]) -> Self {
        Self { bus, addrs, map, pwm: [[[0; 193]; N]; 2], front: 0, next_driver: 0, gcc: 0, dirty_gcc: true }
    }

    /// Unlock, select page 3 (function), normal operation, all LEDs on (page 0).
    pub fn init(&mut self, gcc: u8) -> Result<(), B::Error> {
        for &a in &self.addrs {
            self.page(a, 3)?;
            self.bus.write(a, &[0x00, 0x01])?; // configuration: SSD = normal
            self.bus.write(a, &[0x01, gcc])?;  // global current
            self.page(a, 0)?;
            let mut on = [0xFFu8; 25];
            on[0] = 0x00;
            self.bus.write(a, &on)?;           // LED on/off: everything on
        }
        self.gcc = gcc;
        Ok(())
    }

    fn page(&mut self, a: u8, p: u8) -> Result<(), B::Error> {
        self.bus.write(a, &[0xFE, 0xC5])?; // unlock command register
        self.bus.write(a, &[0xFD, p])
    }

    /// Global current: the hardware brightness ceiling. Used by board power
    /// management (USB current limits), not by the user's brightness slider.
    pub fn set_gcc(&mut self, gcc: u8) { if gcc != self.gcc { self.gcc = gcc; self.dirty_gcc = true; } }

    fn back(&mut self) -> &mut [[u8; 193]; N] { &mut self.pwm[self.front ^ 1] }
}

#[cfg(feature = "keyboard-core")]
impl<B: FrameBus, const N: usize> keyboard_core::hw::Leds for Chain<B, N> {
    fn len(&self) -> usize { self.map.len() }

    fn set(&mut self, i: usize, c: keyboard_core::led::Rgb) {
        let a = self.map[i];
        let page = &mut self.back()[a.driver as usize];
        for (sw, v) in a.sw.iter().zip([c.r, c.g, c.b]) {
            page[1 + (*sw as usize - 1) * 16 + (a.cs as usize - 1)] = v;
        }
    }

    /// Non-blocking: sends one driver's page per call if the bus is free.
    fn flush(&mut self) {
        if self.bus.is_busy() { return; }
        if self.dirty_gcc {
            for &a in &self.addrs.clone() {
                let _ = self.page(a, 3).and_then(|_| self.bus.write(a, &[0x01, self.gcc])).and_then(|_| self.page(a, 1));
            }
            self.dirty_gcc = false;
        }
        if self.next_driver == 0 { self.front ^= 1; }
        let d = self.next_driver;
        let a = self.addrs[d];
        // SAFETY: front buffer is not written until both drivers were sent.
        let page: &'static [u8] = unsafe { &*(&self.pwm[self.front][d][..] as *const [u8]) };
        if self.bus.write_background(a, page) { self.next_driver = (d + 1) % N; }
    }

    fn set_ceiling(&mut self, c: u8) { self.set_gcc(c) }
}
