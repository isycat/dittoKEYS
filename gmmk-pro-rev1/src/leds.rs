//! Rev1 AW20216S pair. The shared enable and both chip selects come from board.yaml.
use crate::input::{LED_ENABLE, LED_SELECT};
use aw20216s::Frame;
use stm32f303::spi::{Error, Pin, Spi1};

const CHIPS: usize = crate::CHIP_SELECT.len();
const SELECT: [Pin; CHIPS] = LED_SELECT;
pub const MAX_CURRENT: u8 = 150;
const SCALING: u8 = 150;

/// Last complete PWM pages, one per chip. Reinitialize after loss of LED power.
pub struct Leds {
    sent: [Option<Frame>; CHIPS],
}

impl Leds {
    /// Call once before scanning. Current is capped at the rev1 reference setting.
    pub fn init(
        bus: &mut impl Spi1,
        mut delay_us: impl FnMut(u16),
        current: u8,
    ) -> Result<Self, Error> {
        bus.output(LED_ENABLE, false);
        for cs in SELECT {
            bus.output(cs, true);
        }
        bus.start();
        bus.set(LED_ENABLE, true);
        for cs in SELECT {
            if let Err(error) = initialize(bus, cs, &mut delay_us, current.min(MAX_CURRENT)) {
                bus.set(LED_ENABLE, false);
                return Err(error);
            }
        }
        Ok(Self {
            sent: [None; CHIPS],
        })
    }

    /// Send only changed chips, keeping CS low through the complete 216-byte page.
    /// On a bus fault, retry with the next desired frame, including an all-off page.
    pub fn flush(&mut self, bus: &mut impl Spi1, frames: &[Frame; CHIPS]) -> Result<(), Error> {
        for ((old, new), cs) in self.sent.iter_mut().zip(frames).zip(SELECT) {
            if old.as_ref().map(Frame::pwm) == Some(new.pwm()) {
                continue;
            }
            *old = None;
            bus.transfer(cs, &[0xa2, 0], new.pwm())?;
            *old = Some(*new);
        }
        Ok(())
    }
}

fn initialize(
    bus: &mut impl Spi1,
    cs: Pin,
    delay_us: &mut impl FnMut(u16),
    current: u8,
) -> Result<(), Error> {
    bus.transfer(cs, &[0xa0, 0x2f], &[0xae])?;
    delay_us(2_000);
    bus.transfer(cs, &[0xa0, 1], &[current])?;
    for address in 0..216 {
        bus.transfer(cs, &[0xa4, address], &[SCALING])?;
    }
    bus.transfer(cs, &[0xa0, 0], &[0xb1])?; // 12 scan lines, chip enabled
    bus.transfer(cs, &[0xa0, 0x46], &[2]) // automatic low power
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames;
    use stm32f303::Port;
    extern crate std;
    use std::{vec, vec::Vec};

    const PC13: Pin = Pin::new(Port::C, [13]);
    const PB13: Pin = Pin::new(Port::B, [13]);
    const PB14: Pin = Pin::new(Port::B, [14]);
    #[derive(Default)]
    struct Bus {
        init: Vec<(Pin, bool)>,
        enabled: bool,
        writes: Vec<(Pin, Vec<u8>)>,
        fail: Option<usize>,
    }
    impl Spi1 for Bus {
        fn output(&mut self, pin: Pin, high: bool) {
            self.init.push((pin, high));
        }
        fn set(&mut self, pin: Pin, high: bool) {
            assert_eq!(pin, PC13);
            self.enabled = high;
        }
        fn start(&mut self) {
            assert!(!self.enabled);
            assert_eq!(self.init, [(PC13, false), (PB13, true), (PB14, true)]);
        }
        fn transfer(&mut self, cs: Pin, h: &[u8], d: &[u8]) -> Result<(), Error> {
            assert!(self.enabled);
            if Some(self.writes.len()) == self.fail {
                return Err(Error::Timeout);
            }
            self.writes.push((cs, [h, d].concat()));
            Ok(())
        }
    }

    #[test]
    fn rev1_reference_sequence_and_current_cap() {
        for current in [0, 73, 150, 255] {
            let mut bus = Bus::default();
            let mut delays = Vec::new();
            Leds::init(&mut bus, |us| delays.push(us), current).unwrap();
            assert_eq!(delays, [2000, 2000]);
            assert_eq!(bus.writes.len(), 440);
            for (part, cs) in bus.writes.as_chunks::<220>().0.iter().zip([PB13, PB14]) {
                assert_eq!(part[0], (cs, vec![0xa0, 0x2f, 0xae]));
                assert_eq!(part[1], (cs, vec![0xa0, 1, current.min(150)]));
                for (i, w) in part[2..218].iter().enumerate() {
                    assert_eq!(*w, (cs, vec![0xa4, i as u8, 150]));
                }
                assert_eq!(part[218], (cs, vec![0xa0, 0, 0xb1]));
                assert_eq!(part[219], (cs, vec![0xa0, 0x46, 2]));
            }
        }
    }

    #[test]
    fn startup_fault_disables_both_chips() {
        for fail in [0, 219, 220, 439] {
            let mut bus = Bus {
                fail: Some(fail),
                ..Bus::default()
            };
            assert!(matches!(
                Leds::init(&mut bus, |_| {}, 150),
                Err(Error::Timeout)
            ));
            assert!(!bus.enabled);
            assert_eq!(bus.writes.len(), fail);
        }
    }

    #[test]
    fn mapped_pwm_and_recovery_after_partial_writes() {
        let mut bus = Bus::default();
        let mut leds = Leds::init(&mut bus, |_| {}, 150).unwrap();
        bus.writes.clear();
        let painted = frames(|l| [l.pixel[0], l.pixel[1], 99]);
        leds.flush(&mut bus, &painted).unwrap();
        leds.flush(&mut bus, &painted).unwrap();
        assert_eq!(bus.writes.len(), 2);
        for (i, cs) in [PB13, PB14].into_iter().enumerate() {
            let (select, bytes) = &bus.writes[i];
            assert_eq!(*select, cs);
            assert_eq!(bytes[..2], [0xa2, 0]);
            assert_eq!(bytes[2..], *painted[i].pwm());
        }
        let off = [Frame::OFF; 2];
        bus.fail = Some(3);
        assert_eq!(leds.flush(&mut bus, &off), Err(Error::Timeout));
        assert_eq!(bus.writes[2].0, PB13);
        bus.fail = None;
        // First chip stayed off. Second must resend despite returning to its previous color.
        leds.flush(&mut bus, &[Frame::OFF, painted[1]]).unwrap();
        assert_eq!(bus.writes.len(), 4);
        assert_eq!(bus.writes[3], bus.writes[1]);
    }
}
