//! Remote wake is a host-authorized request, separate from ordinary host resume.
use crate::{Machine, hid::Request};
pub(super) const END_US: u64 = 690_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (25, 10, 52),   // A held on entry, then released
    (26, 54, 57),   // S bounce
    (26, 66, 120),  // first legitimate wake
    (27, 170, 190), // D tapped after host clears permission
    (28, 275, 295), // F tapped in L1 sleep
    (29, 361, 410), // G pressed just after another L2 entry
];
const STATUS: [u8; 8] = [0x80, 0, 0, 0, 0, 0, 2, 0];
const ENABLE: [u8; 8] = [0, 3, 1, 0, 0, 0, 0, 0];
const DISABLE: [u8; 8] = [0, 1, 1, 0, 0, 0, 0, 0];
pub(super) const REQUESTS: &[Request] = &[
    (1_000, STATUS, &[0, 0]),
    (3_000, ENABLE, &[]),
    (6_000, STATUS, &[2, 0]),
    (140_000, DISABLE, &[]),
    (145_000, STATUS, &[0, 0]),
    (245_000, ENABLE, &[]),
    (250_000, STATUS, &[2, 0]),
];
// Only a device request advances an authorized L2 interval. The host
// takes over resume signaling after 2 ms and returns to ON 20 ms later.
fn l2(us: u64, resume: Option<&u64>) -> u8 {
    match resume.map(|t| us - t) {
        None => 4,
        Some(0..2_000) => 32,
        Some(2_000..22_000) => 16,
        Some(_) => 2,
    }
}
pub(super) fn state(us: u64, requests: &[u64]) -> u8 {
    match us {
        35_000..160_000 => l2(us, requests.first()),
        160_000..205_000 => 4,
        265_000..310_000 => 8,
        205_000..225_000 | 310_000..330_000 => 16,
        360_000.. => l2(us, requests.get(1)),
        _ => 2,
    }
}
pub(super) fn verify(m: &Machine) {
    println!(
        "UPRSM requests {:?} µs, reports {:?}",
        m.usb.requests, m.reports
    );
    let [first, second] = m.usb.requests[..] else {
        panic!("expected two remote wake requests");
    };
    assert!((70_000..73_000).contains(&first));
    assert!((365_000..368_000).contains(&second));
    assert_eq!(m.reports.len(), 5);
    for (&(time, packet), (key, window)) in m.reports.iter().zip([
        (4, 14_000..17_000),
        (22, first + 22_000..first + 24_000),
        (0, 124_000..127_000),
        (10, second + 22_000..second + 24_000),
        (0, 414_000..417_000),
    ]) {
        assert_eq!(
            packet,
            [0, 0, key, 0, 0, 0, 0, 0],
            "unexpected report at {time} µs"
        );
        assert!(window.contains(&time), "key {key} at {time} µs");
    }
    assert!(m.consumer.is_empty());
    let times = crate::suspend::led_transitions(m);
    let [off, on] = times[..] else {
        panic!("LED transitions {times:?}");
    };
    assert!((35_000..37_000).contains(&off));
    assert!((second + 272_000..second + 274_000).contains(&on));
}
