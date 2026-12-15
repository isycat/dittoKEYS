//! Millisecond clock on the RTC (32.768 kHz, keeps counting through USB suspend).
use keyboard_core::time::{Clock, Instant};

pub struct RtcClock { rtc: crate::hal::pac::Rtc }

impl RtcClock {
    pub fn start(rtc: crate::hal::pac::Rtc, _c: &crate::clocks::Clocks) -> Self {
        // MODE0 32-bit counter, prescaler 1, from OSC32K -> 32768 ticks/s
        rtc.mode0().ctrla().write(|w| w.mode().count32().prescaler().div1().countsync().set_bit().enable().set_bit());
        Self { rtc }
    }
}

impl Clock for RtcClock {
    fn now(&self) -> Instant {
        let ticks = self.rtc.mode0().count().read().bits() as u64;
        Instant(((ticks * 1000) >> 15) as u32)
    }
}
