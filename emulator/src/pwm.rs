//! Verify actual IS31FL3733 DMA data independently of the Rust renderer.
use drop_ctrl_v1::LEDS;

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
    pub(super) fn verify(&self) {
        let [a, b] = &self.pages;
        assert!(
            a.iter()
                .zip(b)
                .all(|(left, right)| right.0 - left.0 < 6_000),
            "delayed PWM page"
        );
        let mut game = 0;
        let mut start = None;
        let mut count = 0;
        for (us, colors) in self.frames() {
            count += 1;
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
            "{} RGB triplets verified across {} complete frames, {game} green F1 frames",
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
        .unwrap_or_else(|| panic!("no v12 phase for Esc/F2 at {us} µs"))
}
