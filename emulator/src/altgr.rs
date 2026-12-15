//! Hold AltGr across ordinary Right Alt combinations and Swedish letters,
//! then reverse the order of Shift and Ctrl relative to AltGr.
use crate::Machine;
pub(super) const END_US: u64 = 1_780_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (44, 10, 250),
    (26, 25, 48),
    (25, 65, 91),
    (65, 130, 155),
    (26, 188, 216), // S, A, O and S should all inherit the sent Right Alt
    (44, 275, 367),
    (32, 292, 350),
    (19, 307, 331), // AltGr then Shift+E
    (32, 384, 480),
    (44, 399, 463),
    (19, 420, 444), // Shift then AltGr+E
    (44, 505, 598),
    (40, 520, 581),
    (25, 536, 560), // AltGr then Ctrl+A
    (40, 617, 713),
    (44, 632, 694),
    (25, 651, 675), // Ctrl then AltGr+A
    (40, 1120, 1228),
    (44, 1135, 1208),
    (65, 1150, 1177), // Ctrl then AltGr+O after Num Lock restore
];
pub(super) fn verify(m: &Machine) {
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != 88 {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
    }
    assert_eq!(m.reports.len(), 88);
    assert_eq!(m.usb.lock_writes, 4);
    assert_eq!(m.usb.locks, 0);
    for (i, key) in [0x16, 4, 0x12, 0x16].into_iter().enumerate() {
        assert_eq!(m.reports[i * 2].1, [64, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(m.reports[i * 2 + 1].1, [64, 0, key, 0, 0, 0, 0, 0]);
    }
    for (first, digits, modifier) in [
        (14, 196, 2),
        (28, 196, 2),
        (42, 229, 1),
        (56, 229, 1),
        (74, 246, 1),
    ] {
        let mut code = 0;
        for j in 0..4 {
            let report = m.reports[first + 1 + 2 * j].1;
            assert_eq!(report[0], 4);
            let digit = match report[2] {
                0x62 => 0,
                k @ 0x59..=0x61 => k - 0x58,
                _ => panic!("invalid keypad packet {report:02x?}"),
            };
            code = code * 10 + u16::from(digit);
        }
        assert_eq!(code, digits);
        assert_eq!(m.reports[first + 10].1, [modifier, 0, 0, 0, 0, 0, 0, 0]);
    }
    assert_eq!(m.reports[72].1, [0, 0, 0x53, 0, 0, 0, 0, 0]);
    assert!(
        m.reports[72].0 < 1_177_000,
        "Num Lock toggle blocked by physically held Ctrl"
    );
    println!(
        "Verified held AltGr fallbacks, Shift and Ctrl in both orders, and Ctrl+AltGr with Num Lock off"
    );
}
