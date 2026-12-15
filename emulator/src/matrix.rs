//! Exercise all 87 populated positions. The sole empty cell is [10, 7].
//! Stable key-down and key-up windows prevent any layer chord.
use crate::Machine;
const INTERVAL: u64 = 28;
pub(super) const END_US: u64 = (87 * INTERVAL + 20) * 1000;
pub(super) const TRACE: &[(u32, u64, u64)] = &{
    let mut keys = [(0, 0, 0); 87];
    let mut i = 0;
    while i < keys.len() {
        let at = 10 + i as u64 * INTERVAL;
        keys[i] = (i as u32, at, at + 12);
        i += 1;
    }
    keys
};
pub(super) fn verify(m: &Machine) {
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != 176 {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
    }
    assert_eq!(m.seen[..10], [0xff; 10]);
    assert_eq!(m.seen[10], 0x7f);
    assert_eq!(m.reports.len(), 176);
    let mut remaining = m.reports.as_slice();
    for &(key, at, _) in TRACE {
        let n = remaining.partition_point(|(us, _)| *us < (at + INTERVAL) * 1000);
        let (reports, rest) = remaining.split_at(n);
        remaining = rest;
        let expected = match key {
            44 | 45 | 55 => 0,     // silent layer keys and consumer-only Pause
            1 | 41 | 63 | 71 => 4, // F1, GUI tap, Home and End send chords
            _ => 2,
        };
        assert_eq!(n, expected, "matrix [{},{}]", key / 8, key % 8);
        if n > 0 {
            assert!(reports[0].0 >= at * 1000);
            assert_ne!(reports[0].1, [0; 8]);
            assert_eq!(reports[n - 1].1, [0; 8], "stuck key at {key}");
        }
    }
    assert!(remaining.is_empty());
    assert_eq!(m.consumer.len(), 2);
    assert_eq!(m.consumer[0].1, 0xcd);
    assert_eq!(m.consumer[1].1, 0);
    let pause = TRACE[55].1 * 1000;
    assert!((pause + 300_000..pause + 310_000).contains(&m.consumer[0].0));
    println!("All 87 switches sampled, 176 keyboard reports and Pause play/release verified");
}
