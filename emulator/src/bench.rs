//! Sweep the press phase across the millisecond timer tick. Repeat the same
//! matrix stimulus for both images, including the release half of each cycle.
use crate::Machine;
pub(super) const COUNT: u64 = 64;
pub(super) const START: u64 = crate::lighting::SETUP_US + 10_000;
pub(super) const PERIOD: u64 = 18_137;
pub(super) const HOLD: u64 = 9_000;
pub(super) const GROUP: u64 = 16;
pub(super) const TAP_US: u64 = 16_000;
pub(super) const INTERVAL: u64 = 28_137;
const GAP: u64 = 72_000;
pub(super) const CYCLE: u64 = GROUP * INTERVAL + GAP;
pub(super) const FIRST: u64 = START + 40_000;

pub(super) fn end_us() -> u64 {
    if std::env::var_os("CTRL_BENCH_REMAP").is_some() {
        FIRST + COUNT / GROUP * CYCLE
    } else {
        START + COUNT * PERIOD
    }
}

// Keep the physical modifiers down through four repetitions of
// Left, Left, Right, Right. Stagger the two modifiers by 16 ms.
pub(super) fn remap_keys(row: u32, us: u64) -> u8 {
    let Some(t) = us.checked_sub(FIRST - 32_000) else {
        return 0;
    };
    let group = t / CYCLE;
    if group >= COUNT / GROUP {
        return 0;
    }
    let local = t % CYCLE;
    let key = |n: u32| if n / 8 == row { 1u8 << (n % 8) } else { 0 };
    let mut keys = 0;
    if local < GROUP * INTERVAL + 52_000 {
        keys |= key(if group == 0 { 42 } else { 40 }); // Alt, Ctrl, Ctrl, Ctrl
    }
    if (16_000..GROUP * INTERVAL + 36_000).contains(&local) {
        keys |= match group {
            2 => key(42), // Ctrl+Alt
            3 => key(32), // Ctrl+Shift
            _ => 0,
        };
    }
    if let Some(tap) = local.checked_sub(32_000) {
        if tap < GROUP * INTERVAL && tap % INTERVAL < TAP_US {
            keys |= key(if tap / INTERVAL % 4 < 2 { 84 } else { 86 });
        }
    }
    keys
}

fn remap_samples(m: &Machine) -> Vec<[(u64, crate::Packet); 2]> {
    // Measure the transformed usage, not the modifier-only packets or
    // temporary F22 (0x71) that v12 uses to suppress the Alt menu.
    let mut samples = Vec::new();
    for (i, &(_, packet)) in m.reports.iter().enumerate() {
        if packet[2] == 0 || packet[2] == 0x71 {
            continue;
        }
        let tap = samples.len() as u64;
        let left = tap % 4 < 2;
        let (mods, usage) = match tap / GROUP {
            0 => (1, if left { 0x50 } else { 0x4f }),
            1 => (0, if left { 0x4a } else { 0x4d }),
            2 => (if left { 3 } else { 1 }, 0x2b),
            3 => (2, if left { 0x4a } else { 0x4d }),
            _ => panic!("extra transformed key press"),
        };
        assert_eq!(packet, [mods, 0, usage, 0, 0, 0, 0, 0], "tap {tap}");
        assert_eq!(
            m.reports[i + 1].1,
            [mods, 0, 0, 0, 0, 0, 0, 0],
            "release {tap}"
        );
        samples.push([m.reports[i], m.reports[i + 1]]);
    }
    assert_eq!(m.reports.last().unwrap().1, [0; 8], "stuck modifier");
    samples
}

pub(super) fn down(us: u64) -> bool {
    us >= START && (us - START) % PERIOD < HOLD
}
#[derive(Debug)]
pub(super) struct Metrics {
    pub(super) edges: Vec<[u64; 2]>,
    qmk: bool,
    remap: bool,
    pages: [usize; 2],
    scan: [u64; 2],
    press: [u64; 2],
    release: [u64; 2],
}
impl Metrics {
    pub(super) fn compare(&self, baseline: &Self, strict: bool) {
        let missed = self.missed(baseline);
        if !missed.is_empty() {
            let reason = format!("did not beat v12 on {}", missed.join(", "));
            assert!(!strict, "{reason}");
            eprintln!("Timing warning: {reason}");
        }
    }
    pub(super) fn missed(&self, baseline: &Self) -> Vec<&'static str> {
        assert!(
            !self.qmk && baseline.qmk,
            "compare a Rust image to the v12 reference binary"
        );
        for (rust, reference) in self.pages.into_iter().zip(baseline.pages) {
            // v12 blocks while sending multi-report chords. Demand at
            // least its full frame count from Rust under that workload.
            let matched = if self.remap {
                let expected = ((end_us() - crate::lighting::SETUP_US + 5_000) / 10_000) as usize;
                let tolerance = expected / 20;
                rust >= reference
                    && rust - reference <= tolerance
                    && rust.abs_diff(expected) <= tolerance
                    && reference.abs_diff(expected) <= tolerance
            } else {
                reference >= 110 && rust.abs_diff(reference) <= 2
            };
            assert!(matched, "LED workloads differ: {self:?} vs {baseline:?}");
        }
        let mut missed = Vec::new();
        for (names, rust, reference) in [
            (["scan median", "scan p99"], self.scan, baseline.scan),
            (
                ["host press median", "host press p95"],
                self.press,
                baseline.press,
            ),
            (
                ["host release median", "host release p95"],
                self.release,
                baseline.release,
            ),
        ] {
            for ((name, value), limit) in names.into_iter().zip(rust).zip(reference) {
                println!("{name}: Rust {value}, v12 {limit}");
                if value >= limit {
                    missed.push(name);
                }
            }
        }
        missed
    }
}

pub(super) fn verify(m: &Machine, scans: &[u64]) -> Metrics {
    m.pwm.verify_benchmark();
    let frames = m.dma.measured;
    let duration = end_us() - crate::lighting::SETUP_US;
    println!(
        "Post-setup PWM pages {frames:?} in {duration} µs ({:.1} frames/s averaged over the two drivers)",
        (frames[0] + frames[1]) as f64 * 500_000.0 / duration as f64
    );
    let remapped;
    let samples = if m.remap_bench {
        remapped = remap_samples(m);
        remapped.as_slice()
    } else {
        assert_eq!(
            m.reports.len() as u64,
            COUNT * 2,
            "lost or extra key transition"
        );
        m.reports.as_chunks::<2>().0
    };
    assert_eq!(samples.len() as u64, COUNT);
    let mut presses = Vec::new();
    let mut releases = Vec::new();
    let mut host_presses = Vec::new();
    let mut host_releases = Vec::new();
    // Idealized schedule for the checkout's configured debounce interval.
    // This is a diagnostic only. Both images still use the real reports
    // above, including the cost of scanning and any intervening chords.
    let debounce = u64::from(isycat::Config::default().settings.debounce) * 1_000;
    let mut ideal = [Vec::new(), Vec::new()];
    for (i, pair) in samples.iter().enumerate() {
        let i = i as u64;
        let (onset, hold, period) = if m.remap_bench {
            (
                FIRST + i / GROUP * CYCLE + i % GROUP * INTERVAL,
                TAP_US,
                INTERVAL,
            )
        } else {
            assert_eq!(pair[0].1, [0, 0, 4, 0, 0, 0, 0, 0]);
            assert_eq!(pair[1].1, [0; 8]);
            (START + i * PERIOD, HOLD, PERIOD)
        };
        let onset = m.sweep.as_ref().map_or(onset, |s| s.onsets[i as usize]);
        assert!((onset..onset + hold).contains(&pair[0].0));
        assert!((onset + hold..onset + period).contains(&pair[1].0));
        presses.push(pair[0].0 - onset);
        releases.push(pair[1].0 - onset - hold);
        host_presses.push(m.arrived(pair[0].0) - onset);
        host_releases.push(m.arrived(pair[1].0) - onset - hold);
        for (times, edge) in ideal.iter_mut().zip([onset, onset + hold]) {
            times.push(m.arrived(edge + debounce) - edge);
        }
    }
    if m.remap_bench {
        let (i, worst) = host_presses
            .iter()
            .enumerate()
            .max_by_key(|(_, us)| *us)
            .unwrap();
        let onset = samples[i][0].0 - presses[i];
        let group = ["Alt", "Ctrl", "Ctrl+Alt", "Ctrl+Shift"][i / GROUP as usize];
        let arrow = if i % 4 < 2 { "Left" } else { "Right" };
        println!(
            "Worst transformed press {group}+{arrow} (tap {}), {worst} µs to host",
            i + 1
        );
        for &(us, packet) in &m.reports {
            if (onset..onset + INTERVAL).contains(&us) {
                println!(
                    "  submit +{} µs, host +{} µs: {packet:02x?}",
                    us - onset,
                    m.arrived(us) - onset
                );
            }
        }
    }
    for (label, sample) in [
        ("press", &mut presses),
        ("release", &mut releases),
        ("host press", &mut host_presses),
        ("host release", &mut host_releases),
    ] {
        sample.sort_unstable();
        let n = sample.len();
        println!(
            "{n} modeled {label} delays (µs) min {}, median {}, p95 {}, max {}",
            sample[0],
            sample[n / 2],
            sample[n * 95 / 100],
            sample[n - 1]
        );
    }
    let host = |times: &[u64]| [times[times.len() / 2], times[times.len() * 95 / 100]];
    if !m.qmk {
        for (label, mut times) in ["press", "release"].into_iter().zip(ideal) {
            times.sort_unstable();
            println!(
                "Ideal {debounce} µs debounce + next USB poll, {label} median/p95 (µs) {:?}",
                host(&times)
            );
        }
    }
    Metrics {
        edges: m
            .sweep
            .as_ref()
            .map(|s| s.diagnostics(m, samples, scans))
            .unwrap_or_default(),
        qmk: m.qmk,
        remap: m.remap_bench,
        pages: frames,
        scan: [scans[scans.len() / 2], scans[scans.len() * 99 / 100]],
        press: host(&host_presses),
        release: host(&host_releases),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(qmk: bool) -> Metrics {
        Metrics {
            edges: Vec::new(),
            qmk,
            remap: false,
            pages: [117, 117],
            scan: [9200, 11500],
            press: [6003, 7181],
            release: [5702, 6126],
        }
    }

    #[test]
    fn distinguish_median_ties_from_tail_regressions() {
        let rust = sample(false);
        let mut reference = sample(true);
        reference.scan = [15558, 31941];
        reference.press = [6003, 7318];
        reference.release = [5800, 6100];
        assert_eq!(
            rust.missed(&reference),
            ["host press median", "host release p95"]
        );
        rust.compare(&reference, false);
        reference.press[0] += 1;
        reference.release[1] = 6127;
        rust.compare(&reference, true);
    }

    #[test]
    #[should_panic(expected = "did not beat v12 on scan median")]
    fn strict_comparison_still_rejects_ties() {
        sample(false).compare(&sample(true), true);
    }
}
