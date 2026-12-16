//! Repeat presses without lifting the physical modifier, then roll Left into
//! Right without lifting Left. The report order below comes from v12.
use crate::Machine;
pub(super) const END_US: u64 = 1_629_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    // Alt Left Left Right Right
    (42, 10, 146),
    (84, 26, 42),
    (84, 56, 72),
    (86, 86, 102),
    (86, 116, 132),
    // Ctrl Left Left Right Right
    (40, 172, 308),
    (84, 188, 204),
    (84, 218, 234),
    (86, 248, 264),
    (86, 278, 294),
    // Ctrl+Alt Left Left Right Right
    (40, 334, 502),
    (42, 350, 486),
    (84, 366, 382),
    (84, 396, 412),
    (86, 426, 442),
    (86, 456, 472),
    // Alt+Shift Left Left Right Right
    (42, 528, 696),
    (32, 544, 680),
    (84, 560, 576),
    (84, 590, 606),
    (86, 620, 636),
    (86, 650, 666),
    // Ctrl+Shift Left Left Right Right
    (40, 722, 890),
    (32, 738, 874),
    (84, 754, 770),
    (84, 784, 800),
    (86, 814, 830),
    (86, 844, 860),
    // Home Home End End
    (63, 916, 932),
    (63, 946, 962),
    (71, 976, 992),
    (71, 1006, 1022),
    // Ctrl PgUp PgUp PgDn PgDn
    (40, 1046, 1182),
    (79, 1062, 1078),
    (79, 1092, 1108),
    (78, 1122, 1138),
    (78, 1152, 1168),
    // Alt overlapping Left and Right
    (42, 1208, 1300),
    (84, 1224, 1266),
    (86, 1242, 1284),
    // Ctrl overlapping Left and Right
    (40, 1326, 1418),
    (84, 1342, 1384),
    (86, 1360, 1402),
    // Ctrl+Alt overlapping Left and Right
    (40, 1444, 1568),
    (42, 1460, 1552),
    (84, 1476, 1518),
    (86, 1494, 1536),
];
pub(super) const RECOVERY_US: u64 = 1_330_000;
pub(super) const RECOVERY: &[(u32, u64, u64)] = &[
    // Keep Ctrl held from Left through PgUp, PgDn, Home, End and A.
    (40, 10, 218),
    (84, 26, 42),
    (79, 56, 72),
    (78, 86, 102),
    (63, 116, 132),
    (71, 146, 162),
    (25, 176, 192),
    (25, 234, 250),
    // Alt remains down. Add Ctrl, then swap Ctrl for Shift, then drop Shift.
    (42, 270, 504),
    (84, 286, 302),
    (40, 318, 364),
    (86, 334, 350),
    (32, 380, 426),
    (84, 396, 412),
    (86, 442, 458),
    (25, 472, 488),
    (25, 520, 536),
    // Ctrl remains down while Alt and then Shift change.
    (40, 556, 790),
    (84, 572, 588),
    (42, 604, 650),
    (86, 620, 636),
    (32, 666, 712),
    (84, 682, 698),
    (86, 728, 744),
    (25, 758, 774),
    (25, 806, 822),
    // Right Ctrl and the owner's Right Alt (AltGr layer).
    (47, 840, 976),
    (84, 856, 872),
    (86, 886, 902),
    (79, 916, 932),
    (78, 946, 962),
    (25, 992, 1008),
    (44, 1024, 1100),
    (84, 1040, 1056),
    (86, 1070, 1086),
    (25, 1116, 1132),
    // After an overlap, an ordinary letter before and after releasing Alt.
    (42, 1148, 1260),
    (84, 1164, 1206),
    (86, 1182, 1224),
    (25, 1238, 1250),
    (25, 1276, 1292),
];

fn check_reference(m: &Machine, count: usize) -> bool {
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != count {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
    }
    // Let differential runs print the full byte-by-byte failure even if
    // the first image drops reports. Check the reference or single image.
    if !m.qmk && std::env::args_os().nth(2).is_some() {
        return false;
    }
    assert_eq!(m.reports.len(), count);
    true
}

pub(super) fn verify_recovery(m: &Machine) {
    if !check_reference(m, 113) {
        return;
    }
    for (index, mods, usage) in [
        (2, 0, 0x4a),
        (5, 1, 0x4a),
        (7, 1, 0x4d), // Ctrl restored for PgUp/Dn
        (9, 1, 0x4a),
        (11, 1, 0x4d),
        (13, 1, 4),
        (16, 0, 4),
        (27, 1, 0x2b),
        (32, 3, 0x50),
        (41, 4, 4),
        (44, 0, 4),
        (51, 5, 0x71),
        (54, 1, 0x2b),
        (58, 2, 0x4a),
        (64, 1, 4),
        (67, 0, 4),
        (71, 0, 0x4a),
        (73, 0, 0x4d),
        (76, 16, 0x4a),
        (78, 16, 0x4d),
        (81, 0, 4),
        (84, 64, 0x71),
        (88, 1, 0x50),
        (92, 1, 0x4f),
        (95, 0, 4),
        (108, 4, 4),
        (111, 0, 4),
        (112, 0, 0),
    ] {
        assert_eq!(
            m.reports[index].1,
            [mods, 0, usage, 0, 0, 0, 0, 0],
            "recovery report {index}"
        );
    }
}

pub(super) fn verify(m: &Machine) {
    if !check_reference(m, 142) {
        return;
    }
    let check = |index: usize, mods, first, second| {
        assert_eq!(
            m.reports[index].1,
            [mods, 0, first, second, 0, 0, 0, 0],
            "navigation report {index}"
        );
    };
    const LEFT: u8 = 0x50;
    const RIGHT: u8 = 0x4f;
    const HOME: u8 = 0x4a;
    const END: u8 = 0x4d;
    const TAB: u8 = 0x2b;
    // Both repetitions must produce the transformed usage and modifiers.
    for (indices, mods, usage) in [
        ([5, 9], 1, LEFT),
        ([13, 17], 1, RIGHT),
        ([22, 24], 0, HOME),
        ([26, 28], 0, END),
        ([36, 40], 3, TAB),
        ([43, 45], 1, TAB),
        ([54, 58], 3, LEFT),
        ([62, 66], 3, RIGHT),
        ([73, 75], 2, HOME),
        ([77, 79], 2, END),
        ([83, 87], 1, HOME),
        ([91, 95], 1, END),
        ([99, 101], 1, HOME),
        ([103, 105], 1, END),
    ] {
        for index in indices {
            check(index, mods, usage, 0);
            check(index + 1, mods, 0, 0);
        }
    }
    // v12 restores the physical modifier on overlap, passes Right through,
    // then leaves the first 6KRO slot vacant when Left lifts.
    for (index, mods, usage) in [(115, 5, LEFT), (124, 1, HOME), (136, 7, TAB)] {
        check(index - 1, mods, usage, 0);
        check(index, mods, usage, RIGHT);
        check(index + 1, mods, 0, RIGHT);
    }
    check(141, 0, 0, 0);
}
