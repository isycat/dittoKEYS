//! Boot keyboard class control transfers around one held key and a bus reset.
use crate::Machine;
pub(super) const END_US: u64 = 145_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[(25, 10, 99)];
const A: [u8; 8] = [0, 0, 4, 0, 0, 0, 0, 0];
const PROTOCOL: [u8; 8] = [0xa1, 3, 0, 0, 0, 0, 1, 0];
const IDLE: [u8; 8] = [0xa1, 2, 0, 0, 0, 0, 1, 0];
const REPORT: [u8; 8] = [0xa1, 1, 0, 1, 0, 0, 8, 0];
pub(super) type Request = (u64, [u8; 8], &'static [u8]);
pub(super) const BEFORE: &[Request] = &[
    (1_000, PROTOCOL, &[1]),
    (2_000, IDLE, &[0]),
    (3_000, [0x21, 11, 0, 0, 0, 0, 0, 0], &[]), // SET_PROTOCOL(Boot)
    (4_000, PROTOCOL, &[0]),
    (21_000, REPORT, &A),
    (22_000, [0x21, 10, 0, 3, 0, 0, 0, 0], &[]), // SET_IDLE(12 ms)
    (24_000, IDLE, &[3]),
    (55_000, REPORT, &A),
];
pub(super) const RESET_US: u64 = 60_000;
pub(super) const AFTER: &[Request] = &[
    (74_000, PROTOCOL, &[1]), // reset to report protocol
    (75_000, IDLE, &[0]),
    (80_000, REPORT, &A),
    (116_000, REPORT, &[0; 8]),
];
pub(super) fn verify(m: &Machine) {
    if std::env::var_os("CTRL_TRACE").is_some() {
        println!("Keyboard control trace {:?}", m.reports);
    }
    assert_eq!(m.reports.len(), 6);
    for &(us, report) in &m.reports[..5] {
        assert_eq!(report, A, "expected held A at {us}");
    }
    for pair in m.reports[..4].windows(2) {
        assert!(
            (10_700..13_300).contains(&(pair[1].0 - pair[0].0)),
            "expected SET_IDLE(3) to pace repeats at 12 ms"
        );
    }
    assert!(m.reports[3].0 < RESET_US);
    assert!(
        (RESET_US..74_000).contains(&m.reports[4].0),
        "held key missing after reset"
    );
    assert_eq!(m.reports[5].1, [0; 8]);
    assert!((103_000..108_000).contains(&m.reports[5].0));
    println!("Verified boot protocol, 12 ms idle repeats, GET_REPORT and held A across USB reset");
}
