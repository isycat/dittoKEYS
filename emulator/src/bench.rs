//! Sweep the press phase across the millisecond timer tick. Repeat the same
//! matrix stimulus for both images, including the release half of each cycle.
use crate::Machine;
const COUNT: u64 = 64;
const START: u64 = 10_000;
const PERIOD: u64 = 18_137;
const HOLD: u64 = 9_000;
pub(super) const END_US: u64 = START + COUNT * PERIOD;

pub(super) fn down(us: u64) -> bool {
    us >= START && (us - START) % PERIOD < HOLD
}
pub(super) fn verify(m: &Machine) {
    let frames = m.dma.measured;
    println!(
        "Post-warmup PWM pages {frames:?} in {END_US} µs ({:.1} frames/s averaged over the two drivers)",
        (frames[0] + frames[1]) as f64 * 500_000.0 / END_US as f64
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
    for (label, mut sample) in [
        ("press", presses),
        ("release", releases),
        ("host press", host_presses),
        ("host release", host_releases),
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
}
