//! Sweep the press phase across the millisecond timer tick. Repeat the same
//! matrix stimulus for both images, including the release half of each cycle.
use crate::Machine;
const COUNT: u64 = 64;
const START: u64 = crate::lighting::SETUP_US + 10_000;
const PERIOD: u64 = 18_137;
const HOLD: u64 = 9_000;
pub(super) const END_US: u64 = START + COUNT * PERIOD;

pub(super) fn down(us: u64) -> bool {
    us >= START && (us - START) % PERIOD < HOLD
}
#[derive(Debug)]
pub(super) struct Metrics {
    qmk: bool,
    pages: [usize; 2],
    scan: [u64; 2],
    press: [u64; 2],
    release: [u64; 2],
}
impl Metrics {
    pub(super) fn compare(&self, baseline: &Self) {
        assert!(
            !self.qmk && baseline.qmk,
            "compare a Rust image to the owner's v12 reference"
        );
        for (rust, reference) in self.pages.into_iter().zip(baseline.pages) {
            assert!(
                reference >= 110 && rust.abs_diff(reference) <= 2,
                "LED workloads differ: {self:?} vs {baseline:?}"
            );
        }
        for (name, rust, reference) in [
            ("scan median/p99", self.scan, baseline.scan),
            ("host press median/p95", self.press, baseline.press),
            ("host release median/p95", self.release, baseline.release),
        ] {
            println!("{name}: Rust {rust:?}, v12 {reference:?}");
            assert!(
                rust[0] < reference[0] && rust[1] < reference[1],
                "modeled {name} did not beat v12"
            );
        }
    }
}
pub(super) fn verify(m: &Machine, scans: &[u64]) -> Metrics {
    m.pwm.verify_benchmark();
    let frames = m.dma.measured;
    let duration = END_US - crate::lighting::SETUP_US;
    println!(
        "Post-setup PWM pages {frames:?} in {duration} µs ({:.1} frames/s averaged over the two drivers)",
        (frames[0] + frames[1]) as f64 * 500_000.0 / duration as f64
    );
    assert_eq!(
        m.reports.len() as u64,
        COUNT * 2,
        "lost or extra key transition"
    );
    let mut presses = Vec::new();
    let mut releases = Vec::new();
    let mut host_presses = Vec::new();
    let mut host_releases = Vec::new();
    for (i, pair) in m.reports.as_chunks::<2>().0.iter().enumerate() {
        let onset = START + i as u64 * PERIOD;
        assert_eq!(pair[0].1, [0, 0, 4, 0, 0, 0, 0, 0]);
        assert_eq!(pair[1].1, [0; 8]);
        assert!((onset..onset + HOLD).contains(&pair[0].0));
        assert!((onset + HOLD..onset + PERIOD).contains(&pair[1].0));
        presses.push(pair[0].0 - onset);
        releases.push(pair[1].0 - onset - HOLD);
        host_presses.push(m.arrived(pair[0].0) - onset);
        host_releases.push(m.arrived(pair[1].0) - onset - HOLD);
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
    Metrics {
        qmk: m.qmk,
        pages: frames,
        scan: [scans[scans.len() / 2], scans[scans.len() * 99 / 100]],
        press: host(&host_presses),
        release: host(&host_releases),
    }
}
