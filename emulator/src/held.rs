//! Physical modifiers, F1's emulated Alt and transparent Fn keys.
use crate::Machine;

pub(super) const END_US: u64 = 1_475_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    // Outside game mode F1 produces Alt+F23. Hold it through A or Left.
    (1, 10, 78),
    (25, 30, 55),
    (1, 100, 168),
    (84, 120, 145),
    // Tap F1 then A without releasing AltGr.
    (44, 190, 295),
    (1, 210, 235),
    (25, 255, 280),
    // Release Left but keep Ctrl. Shift, Fn, H, leave Fn, J.
    (40, 320, 516),
    (84, 340, 365),
    (32, 380, 500),
    (45, 396, 451),
    (30, 412, 434),
    (31, 466, 484),
    // Hold Left through Shift and Fn. H remains down when Fn lifts.
    (40, 540, 736),
    (84, 560, 671),
    (32, 580, 720),
    (45, 600, 638),
    (30, 618, 654),
    (31, 686, 704),
    // Place Shift before Ctrl+Left, then let go of Fn before H.
    (32, 760, 956),
    (40, 776, 940),
    (84, 792, 888),
    (45, 808, 846),
    (30, 826, 866),
    (31, 904, 924),
    // A real modifier pressed first. Lift F1 before the other key.
    (40, 980, 1082),
    (1, 996, 1038),
    (25, 1012, 1060),
    (32, 1104, 1206),
    (1, 1120, 1162),
    (84, 1136, 1184),
    (42, 1228, 1330),
    (1, 1244, 1286),
    (25, 1260, 1308),
    (25, 1350, 1375),
];

pub(super) fn verify(m: &Machine) {
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != 86 {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
    }
    // Let the differential comparator print the entire trace for a broken
    // image. Even when the bytes match, Fn must restore Ctrl before H.
    if m.reports.len() != 86 && !m.qmk && std::env::args_os().nth(2).is_some() {
        return;
    }
    assert_eq!(m.reports.len(), 86);
    assert_eq!(m.usb.lock_writes, 2);
    assert_eq!(m.usb.locks, 0);
    for (index, mods, first, second) in [
        // Emulated Alt disappears in the same report as the next key.
        (1, 4, 0x72, 0),
        (2, 0, 0x72, 4),
        (7, 0, 0x72, 0x50),
        // AltGr+F1 leaves AltGr available for å (0229).
        (11, 4, 0x72, 0),
        (14, 0, 0x53, 0),
        (17, 4, 0x62, 0),
        (19, 4, 0x5a, 0),
        (21, 4, 0x5a, 0),
        (23, 4, 0x61, 0),
        // Ctrl+Shift+H and J inside and after Fn, with and without Home.
        (32, 3, 0x0b, 0),
        (34, 3, 0x0d, 0),
        (43, 3, 0x4a, 0x0b),
        (46, 3, 0x0d, 0),
        (50, 0, 0x53, 0),
        (57, 3, 0x4a, 0x0b),
        (60, 3, 0x0d, 0),
        // Preserve the physical modifier and the second slot on F1 up.
        (67, 1, 0x72, 4),
        (68, 1, 0, 4),
        (74, 2, 0x72, 0x50),
        (75, 2, 0, 0x50),
        (80, 4, 0x72, 4),
        (81, 4, 0, 4),
        (84, 0, 4, 0),
        (85, 0, 0, 0),
    ] {
        assert_eq!(
            m.reports[index].1,
            [mods, 0, first, second, 0, 0, 0, 0],
            "held report {index}"
        );
    }
    for (index, start_ms, usage) in [(31, 396, 0), (42, 600, 0x4a), (56, 808, 0x4a)] {
        let (us, report) = m.reports[index];
        assert_eq!(report, [3, 0, usage, 0, 0, 0, 0, 0]);
        assert!(
            (start_ms * 1000..(start_ms + 12) * 1000).contains(&us),
            "expected Ctrl restoration at Fn press, got {us} µs at report {index}"
        );
    }
}
