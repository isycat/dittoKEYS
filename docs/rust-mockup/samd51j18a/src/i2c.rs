//! I2C master on a SERCOM, with DMA for long writes.
//!
//! LED drivers want a full frame (2 x 192 PWM bytes on the CTRL) every few
//! ms. Doing that with blocking writes stalls the matrix scan, which is how
//! QMK's arm_atsam port ended up with its hand-rolled I2C queue. Here the
//! bus implements `embedded_hal::i2c::I2c` for ordinary blocking use (hub
//! setup, driver config) and additionally `DmaI2c::write_dma`, which starts a
//! transfer and returns at once; `is_busy()` lets the LED driver skip a frame
//! instead of waiting.

use crate::hal::dmac::{Channel, Ready};
use crate::hal::sercom::i2c::{self, Config, I2c as HalI2c};

pub struct DmaI2c<P: i2c::PadSet> {
    bus: Option<HalI2c<Config<P>>>,
    chan: Option<Channel<crate::hal::dmac::Ch0, Ready>>,
    xfer: Option<crate::hal::dmac::Transfer<'static>>,
}

impl<P: i2c::PadSet> DmaI2c<P> {
    pub fn new(cfg: Config<P>, freq_hz: u32, chan: Channel<crate::hal::dmac::Ch0, Ready>) -> Self {
        let bus = cfg.baud(freq_hz.into()).enable();
        Self { bus: Some(bus), chan: Some(chan), xfer: None }
    }

    pub fn is_busy(&mut self) -> bool {
        self.reclaim();
        self.xfer.is_some()
    }

    /// Start `addr` <- `data` in the background. `data` must live until done
    /// (LED drivers keep a 'static double buffer).
    pub fn write_dma(&mut self, addr: u8, data: &'static [u8]) -> nb::Result<(), i2c::Error> {
        if self.is_busy() { return Err(nb::Error::WouldBlock); }
        let bus = self.bus.take().unwrap();
        let chan = self.chan.take().unwrap();
        self.xfer = Some(bus.send_with_dma(addr, data, chan));
        Ok(())
    }

    fn reclaim(&mut self) {
        if let Some(x) = self.xfer.as_ref() {
            if x.complete() {
                let (chan, bus, _buf) = self.xfer.take().unwrap().wait();
                self.chan = Some(chan);
                self.bus = Some(bus);
            }
        }
    }
}

impl<P: i2c::PadSet> embedded_hal::i2c::ErrorType for DmaI2c<P> { type Error = i2c::Error; }

impl<P: i2c::PadSet> embedded_hal::i2c::I2c for DmaI2c<P> {
    fn transaction(&mut self, addr: u8, ops: &mut [embedded_hal::i2c::Operation<'_>]) -> Result<(), Self::Error> {
        while self.is_busy() {}
        self.bus.as_mut().unwrap().transaction(addr, ops)
    }
}
