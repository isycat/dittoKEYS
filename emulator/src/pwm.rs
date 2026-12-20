//! Verify actual IS31FL3733 DMA data independently of the Rust renderer.
use drop_ctrl_v1::LEDS;
// Expected v12 PWM triplets for the reference HSV [176,186,255] and [147,221,255].
pub(super) const ESC: [u8; 3] = [95, 68, 255];
pub(super) const GAME: [u8; 3] = [33, 153, 255];

pub(super) fn check_positions(image: &[u8]) {
    // v12 g_led_config.point in flash at 0x101dc, after 88 matrix indices.
    let points = &image[0xc1dc..][..2 * LEDS.len()];
    for (i, (led, &point)) in LEDS.iter().zip(points.as_chunks::<2>().0).enumerate() {
        assert_eq!([led.x, led.y], point, "v12 position of LED {i}");
    }
}

// Full saturation and brightness. Validate the six linear ramps directly
// rather than passing the observed hue through the firmware's HSV function.
pub(super) fn wheel(hue: u8) -> [u8; 3] {
    let v = i16::from(hue) * 6;
    let clip = |x: i16| x.clamp(0, 255) as u8;
    [
        clip((v - 765).abs() - 255),
        clip(510 - (v - 510).abs()),
        clip(510 - (v - 1020).abs()),
    ]
}

#[derive(Default)]
pub(super) struct Capture {
    pages: [Vec<(u64, [u8; 192])>; 2],
}
impl Capture {
    pub(super) fn record(&mut self, us: u64, chip: usize, page: &[u8]) {
        assert_eq!(
            self.pages[0].len(),
            self.pages[1].len() + chip,
            "PWM pages out of order"
        );
        self.pages[chip].push((us, page.try_into().unwrap()));
    }
    pub(super) fn frames(&self) -> impl Iterator<Item = (u64, [[u8; 3]; LEDS.len()])> + '_ {
        let [a, b] = &self.pages;
        assert!(
            !a.is_empty() && a.len().abs_diff(b.len()) <= 1,
            "incomplete PWM trace"
        );
        let trace = std::env::var_os("CTRL_TRACE").is_some();

        a.iter()
            .zip(b)
            .map(move |((us, first), (second_us, second))| {
                assert!(second_us > us, "unpaired PWM pages");
                if trace {
                    println!("PWM {us} 0 {first:02x?}");
                    println!("PWM {second_us} 1 {second:02x?}");
                }
                let frame = [&first[..], &second[..]];
                let colors = LEDS.map(|led| {
                    led.sw.map(|sw| {
                        frame[led.chip][usize::from(sw - 1) * 16 + usize::from(led.cs - 1)]
                    })
                });

                (*us, colors)
            })
    }
    pub(super) fn verify_benchmark(&self) {
        // The second chip completes each frame. Its fixed-length DMA
        // transfers have identical durations, so start and completion
        // intervals are equal in the LED bus model.
        let mut gaps: Vec<_> = self.pages[1]
            .windows(2)
            .filter(|pair| pair[0].0 >= crate::lighting::SETUP_US)
            .map(|pair| pair[1].0 - pair[0].0)
            .collect();
        gaps.sort_unstable();
        let n = gaps.len();
        assert!(n > 0);
        println!(
            "PWM frame spacing median/p99/max µs [{}, {}, {}]",
            gaps[n / 2],
            gaps[n * 99 / 100],
            gaps[n - 1]
        );
        let mut start = None;
        let mut count = 0;
        for (us, colors) in self
            .frames()
            .filter(|(us, _)| *us >= crate::lighting::SETUP_US)
        {
            let p = phase(us, &colors);
            let (time, first) = *start.get_or_insert((us, p));
            // Hue wraps every 2.048 s at this speed. Keep the two-step
            // tolerance circular at the seam in the longer remap sweep.
            let expected = first.wrapping_add(((us - time) / 8000) as u8);
            assert!(
                (p.wrapping_sub(expected) as i8).unsigned_abs() <= 2,
                "wrong gradient speed at {us}"
            );
            for (led, c) in LEDS.iter().zip(colors) {
                assert_eq!(
                    c,
                    wheel(led.x.wrapping_sub(p)),
                    "benchmark lighting differs at {us}"
                );
            }
            count += 1;
        }
        assert!(count >= 110);
        println!("Verified full horizontal rainbow on all 119 LEDs in {count} benchmark frames");
    }
    pub(super) fn verify(&self) {
        let [a, b] = &self.pages;
        assert!(
            a.iter()
                .zip(b)
                .all(|(left, right)| right.0 - left.0 < 6_000),
            "delayed PWM page"
        );
        let personal = self.frames().find(|(us, _)| *us >= 30_000).unwrap().1[2] == [0; 3];
        let mut game = 0;
        let mut start = None;
        let mut count = 0;
        for (us, colors) in self.frames() {
            count += 1;
            if personal {
                for (i, c) in colors.iter().enumerate() {
                    if i == 1 && (480_000..590_000).contains(&us) && *c == GAME {
                        game += 1;
                    } else {
                        assert_eq!(
                            *c,
                            if i == 0 { ESC } else { [0; 3] },
                            "personal LED {i} at {us}"
                        );
                    }
                }
                continue;
            }
            let phase = phase(us, &colors);
            if us >= 30_000 {
                let (t, p) = *start.get_or_insert((us, phase));
                let progress = phase.wrapping_sub(p);
                assert!(
                    u64::from(progress).abs_diff((us - t) / 8000) <= 2,
                    "wrong horizontal speed at {us} µs"
                );
            }
            for (i, led) in LEDS.iter().enumerate() {
                if led.key == Some(1)
                    && (480_000..590_000).contains(&us)
                    && colors[i] == [0, 255, 0]
                {
                    game += 1;
                    continue;
                }
                assert_eq!(
                    colors[i],
                    wheel(led.x.wrapping_sub(phase)),
                    "LED {i} at {us} µs"
                );
            }
        }
        assert!(count >= 110);
        assert!(
            (7..=11).contains(&game),
            "game indicator present in {game} frames"
        );
        println!(
            "{} RGB triplets verified across {} complete frames, {game} F1 frames (personal profile: {personal})",
            count * LEDS.len(),
            count
        );
    }
}
pub(super) fn phase(us: u64, colors: &[[u8; 3]]) -> u8 {
    // Startup clock origins differ. Infer the phase from Esc and F2
    // (both hue endpoints are red), then test every wired triplet.
    (0u8..=255)
        .find(|&p| {
            [0, 2]
                .into_iter()
                .all(|i| colors[i] == wheel(LEDS[i].x.wrapping_sub(p)))
        })
        .unwrap_or_else(|| panic!("no v12 phase for Esc/F2 at {us} µs: {:?}", &colors[..6]))
}
