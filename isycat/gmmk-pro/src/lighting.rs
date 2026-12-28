//! GMMK Pro side bars and Scroll Lock placement.
use crate::{COLS, Map, ROWS};
use keyboard_core::lighting::{Hit, Led, Light, Rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ScrollTarget {
    #[default]
    KeyOrBars,
    Bars,
    Both,
}

pub struct Lighting {
    pub light: Light,
    pub target: ScrollTarget,
    pub palette: [Rgb; 15],
    pub(crate) paint: [u8; ROWS * COLS],
    pub(crate) brush: u8,
    pub(crate) painting_since: Option<u32>,
    #[cfg(feature = "via")]
    pub(crate) scroll_hsv: Rgb,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            light: Light {
                scroll: Some([0, 255, 255]),
                ..Light::default()
            },
            target: ScrollTarget::default(),
            palette: crate::generated::PALETTE,
            paint: [0; ROWS * COLS],
            brush: 1,
            painting_since: None,
            #[cfg(feature = "via")]
            scroll_hsv: [0, 255, 255],
        }
    }
}

impl Lighting {
    pub fn painted(&self, index: usize) -> Option<Rgb> {
        let slot = self.paint.get(index)?.checked_sub(1)?;
        Some(self.palette[usize::from(slot)])
    }
    pub fn painting(&mut self, now: u32) -> bool {
        if self
            .painting_since
            .is_some_and(|t| now.wrapping_sub(t) >= crate::generated::TIMEOUT)
        {
            self.painting_since = None;
        }
        self.painting_since.is_some()
    }
    /// Fn+Z and VIA's separately assignable LED Zone key share one cycle.
    pub fn action(&mut self, code: u16) {
        self.light
            .action(if code == 0x7e09 { 0x7820 } else { code });
    }
    /// Re-evaluate the *lit* Scroll Lock positions each frame. Fn+PrtSc
    /// and a remapped unlit knob must never hide the side-bar fallback.
    pub fn frames(
        &self,
        map: &Map,
        leds: &[aw20216s::Led],
        scroll: bool,
        now: u32,
        hit: Option<Hit>,
    ) -> [aw20216s::Frame; 2] {
        let is_scroll = |i: usize| map.keys[0][i].code == 0x47;
        let bars = scroll
            && (self.target != ScrollTarget::KeyOrBars
                || !leds.iter().any(|led| led.key.is_some_and(is_scroll)));
        gmmk_pro::frames(leds, |led| {
            let indicate = match led.key {
                None => bars,
                Some(i) => scroll && self.target != ScrollTarget::Bars && is_scroll(i),
            };
            let [x, y] = led.pixel;
            // Both strips run top to bottom. Electrical routing is performed
            // by the board's AW20216S channels, not the core effect grid.
            let pixel = Led {
                key: led.key,
                x,
                y,
                perimeter: 0u8.wrapping_sub(y.wrapping_mul(4)),
                chip: led.chip,
                cs: 0,
                sw: [0; 3],
            };
            self.light.pixel(
                pixel,
                now,
                hit,
                led.key.and_then(|i| self.painted(i)),
                if indicate { self.light.scroll } else { None },
            )
        })
    }
}
