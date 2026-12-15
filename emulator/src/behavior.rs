//! Navigation, game mode, tap-hold and consumer controls in v12 matrix order.
use crate::Machine;
pub(super) const END_US: u64 = 1_260_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (71, 10, 26), // End
    (40, 35, 102),
    (79, 47, 63),
    (78, 75, 91), // Ctrl+PgUp/PgDn
    (40, 112, 175),
    (32, 124, 163),
    (86, 136, 152), // Ctrl+Shift+Right
    (42, 185, 248),
    (32, 197, 236),
    (86, 209, 225), // Alt+Shift+Right
    (40, 258, 321),
    (42, 270, 309),
    (84, 282, 298), // Ctrl+Alt+Left
    (40, 331, 394),
    (42, 343, 382),
    (86, 355, 371), // Ctrl+Alt+Right
    (41, 404, 445),
    (25, 416, 432), // interrupt the GUI tap with A
    (45, 460, 500),
    (29, 472, 488), // Fn+G, Num Lock turns on
    (1, 520, 536),  // F1 in game
    (45, 550, 590),
    (29, 562, 578), // back out
    (1, 610, 626),  // F1 outside game
    (45, 640, 793),
    (53, 652, 668),
    (62, 680, 696),
    (63, 708, 724),
    (78, 736, 752),
    (79, 764, 780), // Fn media controls
    (55, 805, 821),
    (55, 845, 861),  // Pause twice to skip
    (55, 890, 906),  // Pause once, wait for play/pause
    (41, 930, 1160), // uninterrupted GUI hold
];
pub(super) fn verify(m: &Machine) {
    m.pwm.verify();
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != 60 {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
        for &(us, usage) in &m.consumer {
            println!("{us:7} us consumer {usage:04x}");
        }
    }
    assert_eq!(m.reports.len(), 60);
    assert_eq!(m.usb.lock_writes, 2);
    assert_eq!(m.usb.locks, 0);
    // Check key points even for runs with just one image.
    for (index, mods, usage) in [
        (1, 1, 0x4d), // End → Ctrl+End
        (5, 1, 0x4a),
        (7, 1, 0x4d), // Ctrl+PgUp/PgDn
        (13, 2, 0x4d),
        (22, 3, 0x4f), // shifted arrow remaps
        (32, 3, 0x2b),
        (41, 1, 0x2b), // previous and next tab
        (44, 8, 0),
        (45, 8, 4), // GUI already held when A sent
        (48, 0, 0x53),
        (50, 0, 0x3a),
        (52, 0, 0x53),
        (55, 4, 0x72), // game and F1
        (58, 8, 0),
        (59, 0, 0), // GUI timed hold
    ] {
        assert_eq!(
            m.reports[index].1,
            [mods, 0, usage, 0, 0, 0, 0, 0],
            "report {index}"
        );
    }
    assert!(
        (1_130_000..1_145_000).contains(&m.reports[58].0),
        "GUI hold outside 200 ms term"
    );
    let expected = [
        (652, 0xe2),
        (680, 0xcd),
        (708, 0xb7),
        (736, 0xea),
        (764, 0xe9),
        (845, 0xb5),
        (1190, 0xcd),
    ];
    assert_eq!(m.consumer.len(), expected.len() * 2);
    for (pair, (ms, usage)) in m.consumer.as_chunks::<2>().0.iter().zip(expected) {
        assert_eq!(pair[0].1, usage);
        assert_eq!(pair[1].1, 0);
        assert!(
            (ms * 1000..(ms + 12) * 1000).contains(&pair[0].0),
            "consumer {usage:x} fired at {} µs",
            pair[0].0
        );
        assert!(pair[1].0 > pair[0].0);
    }
    println!(
        "14 consumer usages verified, Next and Play taps {} / {} µs, GUI hold starts at {} µs",
        m.consumer[11].0 - m.consumer[10].0,
        m.consumer[13].0 - m.consumer[12].0,
        m.reports[58].0
    );
}
