//! Shared AW20216S pair. Enable and both selects come from board.yaml.
pub const MAX_CURRENT: u8 = 150;
const SCALING: u8 = 150;

/// Initialize one chip while holding its peer deselected.
#[doc(hidden)]
pub fn initialize<E>(
    mut transfer: impl FnMut(&[u8], &[u8]) -> Result<(), E>,
    delay_us: &mut impl FnMut(u16),
    current: u8,
) -> Result<(), E> {
    transfer(&[0xa0, 0x2f], &[0xae])?;
    delay_us(2_000);
    transfer(&[0xa0, 1], &[current])?;
    for address in 0..216 {
        transfer(&[0xa4, address], &[SCALING])?;
    }
    transfer(&[0xa0, 0], &[0xb1])?; // 12 scan lines, chip enabled
    transfer(&[0xa0, 0x46], &[2]) // automatic low power
}

/// Bind a revision's LED transport to the common frame cache.
#[macro_export]
macro_rules! bind_leds {
    ($mcu:ident, $bus:ident,$driver:ident $(, $idle:ident)?) => {
        use super::input::{LED_ENABLE, LED_SELECT};
        use aw20216s::Frame;
        use $mcu::$bus::{Error, Pin, $driver};

        const CHIPS: usize = super::CHIP_SELECT.len();
        const SELECT: [Pin; CHIPS] = LED_SELECT;
        pub use $crate::leds::MAX_CURRENT;

        /// Last complete PWM pages, one per chip. Reinitialize after loss of LED power.
        pub struct Leds {
            sent: [Option<Frame>; CHIPS],
        }

        impl Leds {
            /// Call once before scanning. Current is capped at the reference setting.
            pub fn init(
                bus: &mut impl $driver,
                mut delay_us: impl FnMut(u16),
                current: u8,
            ) -> Result<Self, Error> {
                bus.output(LED_ENABLE, false);
                for cs in SELECT {
                    bus.output(cs, true);
                }
                $( bus.output(super::input::$idle,true); )?
                bus.start();
                bus.set(LED_ENABLE, true);
                for cs in SELECT {
                    if let Err(error) = $crate::leds::initialize(
                        |h, d| bus.transfer(cs, h, d),
                        &mut delay_us,
                        current.min(MAX_CURRENT),
                    ) {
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
            pub fn flush(
                &mut self,
                bus: &mut impl $driver,
                frames: &[Frame; CHIPS],
            ) -> Result<(), Error> {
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
    };
}
