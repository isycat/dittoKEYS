pub type Rgb = [u8; 3];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Led {
    pub key: Option<usize>,
    /// Position on the effect grid, independent of the keycap bounding box.
    /// X spans 0..=224 and Y spans 0..=64.
    pub x: u8,
    pub y: u8,
    /// Hue offset around the strip in wiring order. Zero for key LEDs.
    pub perimeter: u8,
    pub chip: usize,
    pub cs: u8,
    pub sw: [u8; 3],
}
pub const EFFECTS: [&str; 10] = [
    "Solid",
    "Breathing",
    "Cycle",
    "Horizontal",
    "Vertical",
    "Chevron",
    "Spiral",
    "Raindrops",
    "Reactive",
    "Splash",
];
pub const ZONES: [&str; 4] = ["All", "Keys", "Underglow", "Off"];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Light {
    pub effect: u8,
    pub zone: u8,
    pub speed: u8,
    pub hsv: Rgb,
    pub under: u8,
    pub under_hsv: Rgb,
    pub caps: Option<Rgb>,
    pub scroll: Option<Rgb>,
    pub game: Option<Rgb>,
    pub indicators_over_off: bool,
    pub show_paint: bool,
}
impl Default for Light {
    fn default() -> Self {
        Self {
            effect: 3,
            zone: 0,
            speed: 127,
            hsv: [0, 255, 255],
            under: 0,
            under_hsv: [170, 255, 128],
            caps: None,
            scroll: None,
            game: None,
            indicators_over_off: true,
            show_paint: true,
        }
    }
}
fn mul(a: u8, b: u8) -> u8 {
    ((a as u16 * b as u16 + 127) / 255) as u8
}
// Convert CIE L* to linear PWM. Build the table at compile time so the
// scanner never pays for a floating point cube or a 64-bit division.
const LIGHTNESS: [u8; 256] = {
    let mut table = [0; 256];
    let mut i = 0u64;
    while i <= 255 {
        table[i as usize] = if 100 * i <= 8 * 255 {
            (1000 * i).div_ceil(9033)
        } else {
            (255 * (100 * i + 16 * 255).pow(3)).div_ceil((116u64 * 255).pow(3))
        } as u8;
        i += 1;
    }
    table
};
fn scale(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b)) >> 8) as u8
}
pub fn rgb([h, s, v]: Rgb) -> Rgb {
    let v = LIGHTNESS[usize::from(v)];
    if s == 0 {
        return [v; 3];
    }
    // The full hue range includes red at both endpoints. Dividing by 256
    // instead leaves residual red in the green F1 indicator at hue 85.
    let h = h as u16 * 6;
    let f = (h % 255) as u8;
    let p = scale(v, 255 - s);
    let q = scale(v, 255 - scale(s, f));
    let t = scale(v, 255 - scale(s, 255 - f));
    match h / 255 {
        0 | 6 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}
fn pulse(t: u8) -> u8 {
    t.abs_diff(128).saturating_mul(2)
}
// A quarter sine sampled every 16 phase steps, mirrored for the other
// quadrants. Integer interpolation reproduces the CTRL's breathing strip.
fn sine(phase: u8) -> u8 {
    let quarter = [0u8, 49, 90, 117, 127];
    let x = if phase & 64 == 0 {
        phase & 63
    } else {
        64 - (phase & 63)
    };
    let i = usize::from(x / 16).min(3);
    let fraction = usize::from(x) - 16 * i;
    let value = quarter[i] + (usize::from(quarter[i + 1] - quarter[i]) * fraction / 16) as u8;
    if phase & 128 == 0 {
        128 + value
    } else {
        128 - value
    }
}
#[derive(Clone, Copy, Default)]
pub struct Hit {
    pub at: u32,
    pub x: u8,
    pub y: u8,
}
impl Light {
    pub fn action(&mut self, code: u16) {
        let [h, s, v] = &mut self.hsv;
        match code {
            0x7820 => self.zone = (self.zone + 1) % 4,
            0x7821 => self.effect = (self.effect + 1) % 10,
            0x7822 => self.effect = (self.effect + 9) % 10,
            0x7823 => *h = h.wrapping_add(8),
            0x7824 => *h = h.wrapping_sub(8),
            0x7825 => *s = s.saturating_add(16),
            0x7826 => *s = s.saturating_sub(16),
            0x7827 => *v = v.saturating_add(16),
            0x7828 => *v = v.saturating_sub(16),
            0x7829 => self.speed = self.speed.saturating_add(16),
            0x782a => self.speed = self.speed.saturating_sub(16),
            _ => {}
        }
    }
    pub fn pixel(
        self,
        led: Led,
        now: u32,
        hit: Option<Hit>,
        paint: Option<Rgb>,
        indicator: Option<Rgb>,
    ) -> Rgb {
        if let Some(hsv) = indicator
            && (self.zone != 3 || self.indicators_over_off)
        {
            return rgb(hsv);
        }
        let under = led.key.is_none();
        if !under
            && self.show_paint
            && let Some(hsv) = paint
        {
            return rgb(hsv);
        }
        if self.zone == 3
            || (self.zone == 1 && under)
            || (self.zone == 2 && !under)
            || (under && self.under == 4)
        {
            return [0; 3];
        }
        if under
            && self.show_paint
            && let Some(hsv) = paint
        {
            return rgb(hsv);
        }
        let t = (now.wrapping_mul(u32::from(self.speed / 4 + 1)) >> 8) as u8;
        if under && self.under != 0 {
            let [h, s, v] = self.under_hsv;
            return rgb(match self.under {
                2 => [h, s, scale(v, sine(t))],
                3 => [t.wrapping_add(led.perimeter), 255, v],
                _ => [h, s, v],
            });
        }
        let [mut h, s, mut v] = self.hsv;
        let x = led.x;
        let y = led.y;
        let spin = t.wrapping_add(h);
        match self.effect {
            1 => v = mul(v, pulse(t)),
            2 => h = spin,
            3 => h = h.wrapping_add(x).wrapping_sub(t),
            4 => h = h.wrapping_add(y).wrapping_sub(t),
            5 => h = spin.wrapping_add(pulse(x)).wrapping_add(y / 2),
            6 => {
                let (dx, dy) = (i32::from(x) - 112, i32::from(y) - 32);
                let a = dx.abs();
                let b = dy.abs();
                let q = if a > b {
                    32 * b / a
                } else {
                    64 - 32 * a / b.max(1)
                };
                let q = if dx < 0 { 128 - q } else { q };
                let angle = if dy < 0 { -q } else { q };
                h = spin.wrapping_add((angle + a + b) as u8);
            }
            7 => {
                let seed = x.wrapping_mul(71) ^ y.wrapping_mul(157);
                h = seed;
                v = mul(v, 255 - t.wrapping_add(seed))
            }
            8 | 9 => {
                let mut intensity = 0;
                if let Some(hit) = hit {
                    let dt = now.wrapping_sub(hit.at).min(1000);
                    let distance = u32::from(x.abs_diff(hit.x)) + u32::from(y.abs_diff(hit.y));
                    if self.effect == 8 {
                        if distance == 0 {
                            intensity = 255u32.saturating_sub(dt / 3)
                        }
                    } else {
                        intensity = 255u32.saturating_sub(distance.abs_diff(dt / 3) * 8 + dt / 4)
                    }
                }
                v = mul(v, intensity as u8)
            }
            _ => {}
        }
        rgb([h, s, v])
    }
}
#[test]
fn v12_horizontal_cycle_and_game_indicator() {
    let light = Light::default();
    let mut led = Led {
        key: Some(0),
        perimeter: 0,
        x: 7,
        y: 5,
        chip: 1,
        cs: 2,
        sw: [2, 1, 3],
    };
    // Esc and F1 in the first lit v12 frame, at phase 82.
    assert_eq!(light.pixel(led, 656, None, None, None), [66, 0, 255]);
    led.x = 31;
    assert_eq!(light.pixel(led, 656, None, None, None), [210, 0, 255]);
    assert_eq!(light.pixel(led, 848, None, None, None), [66, 0, 255]);
    assert_eq!(rgb([85, 255, 255]), [0, 255, 0]);
    assert_eq!(rgb([170, 255, 255]), [0, 0, 255]);
    assert_eq!(rgb([255, 255, 255]), [255, 0, 0]);
}
#[test]
fn v12_perceptual_brightness_and_breathing() {
    assert_eq!(rgb([170, 255, 128]), [0, 0, 48]);
    assert_eq!(rgb([21, 96, 128]), [48, 38, 29]);
    assert_eq!(rgb([207, 255, 128]), [41, 0, 48]);
    assert_eq!(rgb([170, 255, scale(255, sine(31))]), [0, 0, 163]);
}
#[test]
fn off_preserves_indicators_and_paint() {
    let mut light = Light {
        zone: 3,
        ..Light::default()
    };
    let key = Led {
        key: Some(0),
        perimeter: 0,
        x: 0,
        y: 0,
        chip: 0,
        cs: 1,
        sw: [1, 2, 3],
    };
    assert_eq!(light.pixel(key, 0, None, None, None), [0; 3]);
    assert_eq!(light.pixel(key, 0, None, Some([0, 0, 255]), None), [255; 3]);
    assert_eq!(
        light.pixel(key, 0, None, None, Some([0, 255, 255])),
        [255, 0, 0]
    );
    light.action(0x7820);
    assert_eq!(light.zone, 0);
}
