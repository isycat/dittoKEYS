//! Boot keyboard class control transfers around one held key and a bus reset.
use crate::Machine;
pub(super) const END_US: u64 = 385_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (25, 10, 99), // hold A across reset
    (45, 130, 170),
    (38, 142, 158), // Fn+N
    (32, 180, 272), // Shift
    (25, 185, 305),
    (26, 190, 265),
    (27, 195, 260),
    (28, 200, 255),
    (29, 205, 250),
    (30, 210, 245),
    (31, 215, 240),
    (72, 220, 235), // ASDFGHJK
    (25, 335, 355), // A after returning to report mode
];
const A: [u8; 8] = [0, 0, 4, 0, 0, 0, 0, 0];
const ROLLOVER: [u8; 29] = {
    let mut r = [0; 29];
    r[0] = 2; // Shift
    r[1] = 0x90; // A, D
    r[2] = 0x6e; // F, G, H, J, K
    r[3] = 0x40; // S
    r
};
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
    (230_000, [0xa1, 1, 0, 1, 3, 0, 29, 0], &ROLLOVER),
    (285_000, [0x21, 11, 0, 0, 0, 0, 0, 0], &[]), // boot protocol while A is down
    (295_000, REPORT, &A),
    (316_000, REPORT, &[0; 8]),
    (324_000, [0x21, 11, 1, 0, 0, 0, 0, 0], &[]), // return to report protocol
    (328_000, PROTOCOL, &[1]),
];
pub(super) fn verify(m: &Machine) {
    let times = crate::suspend::led_transitions(m);
    let [off, wake] = times[..] else {
        panic!("LED transitions {times:?}");
    };
    assert!((RESET_US..RESET_US + 2_000).contains(&off));
    assert!((RESET_US + 250_000..RESET_US + 260_000).contains(&wake));
    if std::env::var_os("CTRL_TRACE").is_some() {
        println!("Keyboard control trace {:?}", m.reports);
    }
    assert_eq!(m.reports.len(), 8, "boot reports {:?}", m.reports);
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
    assert_eq!(m.reports[6].1, A);
    assert!((285_000..287_000).contains(&m.reports[6].0));
    assert_eq!(m.reports[7].1, [0; 8]);
    let reports = &m.usb.nkro;
    assert_eq!(reports.len(), 20, "NKRO reports {reports:?}");
    assert_eq!(reports[8].1, ROLLOVER);
    let mut a = [0; 29];
    a[1] = 16;
    assert_eq!(reports[16].1, a);
    assert_eq!(reports[17].1, [0; 29]);
    assert!(reports[17].0 <= m.reports[6].0);
    assert_eq!(reports[18].1, a);
    assert_eq!(reports[19].1, [0; 29]);
    println!("Verified Fn+N, eight-key rollover with Shift, and boot/report transitions");
}
