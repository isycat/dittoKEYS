//! Host-initiated L2 suspend, L1 sleep and downstream resume signaling.
use crate::Machine;
pub(super) const END_US: u64 = 1_080_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (25, 10, 48),     // A released during suspend
    (26, 62, 90),     // S tapped wholly in suspend
    (27, 570, 995),   // D held through wake
    (29, 1020, 1050), // normal G after resume
];
pub(super) fn state(us: u64) -> u8 {
    match us {
        35_000..120_000 => 4,
        525_000..600_000 => 8,
        120_000..140_000 | 600_000..620_000 => 16,
        _ => 2,
    }
}
/// A host reset, sleep or suspend may change only the LED shutdown line.
pub(super) fn led_transitions(m: &Machine) -> Vec<u64> {
    let normal = if m.port_two { 0xe350 } else { 0xcb90 };
    let mut latches = m.shift.latches.clone();
    latches.dedup_by_key(|s| s.1);
    latches
        .into_iter()
        .skip_while(|&(_, word)| word != normal)
        .skip(1)
        .enumerate()
        .map(|(i, (us, word))| {
            assert_eq!(
                word,
                if i % 2 == 0 { normal & !16 } else { normal },
                "unexpected shift state at {us} µs"
            );
            us
        })
        .collect()
}
pub(super) fn verify(m: &Machine) {
    let times = led_transitions(m);
    let [off, wake, sleep, on] = times[..] else {
        panic!("LED transitions {times:?}");
    };
    assert!((35_000..37_000).contains(&off) && (525_000..527_000).contains(&sleep));
    // v12 waits 50 ms on a wake condition and checks the 250 ms timer
    // between waits. Rust keeps polling the bus during the hold.
    let slack = if m.qmk { 105_000 } else { 2_000 };
    assert!((390_000..390_000 + slack).contains(&wake), "wake at {wake}");
    assert!((870_000..870_000 + slack).contains(&on), "wake at {on}");
    assert_eq!(
        m.reports.len(),
        6,
        "unexpected suspend reports {:?}",
        m.reports
    );
    for (&(time, packet), (key, window)) in m.reports.iter().zip([
        (4, 14_000..17_000),
        (0, 140_000..if m.qmk { 505_000 } else { 142_000 }),
        (7, 620_000..if m.qmk { 990_000 } else { 622_000 }),
        (0, 999_000..1_002_000),
        (10, 1_024_000..1_027_000),
        (0, 1_054_000..1_057_000),
    ]) {
        assert_eq!(
            packet,
            [0, 0, key, 0, 0, 0, 0, 0],
            "unexpected report at {time} µs"
        );
        assert!(window.contains(&time), "key {key} at {time} µs");
    }
    assert!(m.consumer.is_empty());
    println!(
        "L2/L1 LED transitions {times:?} µs, A release and held D reported at {} and {} µs",
        m.reports[1].0, m.reports[2].0
    );
}
