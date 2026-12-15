//! ADC channel reads for board power monitoring (e.g. VBUS sense).
use crate::hal::adc::{Adc, Adc0};

pub struct AdcChannels { adc: Adc<Adc0> }

impl AdcChannels {
    pub fn new(adc: Adc<Adc0>) -> Self { Self { adc } }
    /// 12-bit reading of AINx. ~10 µs; fine to call every few ms.
    pub fn read(&mut self, ain: u8) -> u16 { self.adc.read_channel(ain) }
}
