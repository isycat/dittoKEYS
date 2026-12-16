//! CP1252 presets. Exercise each binding under the v12 modifier sequence.
use crate::Machine;
pub(super) const END_US: u64 = 1_295_000;
pub(super) const TRACE: &[(u32, u64, u64)] = &[
    (44, 10, 420),  // AltGr
    (19, 26, 52),   // E
    (67, 86, 112),  // [
    (74, 141, 167), // ;
    (75, 196, 222), // '
    (59, 251, 277), // -
    (82, 306, 332), // /
    (9, 361, 387),  // 1
    (32, 439, 863), // Shift
    (44, 451, 848), // AltGr
    (59, 463, 483), // -
    (25, 518, 538), // A
    (19, 573, 593), // E
    (65, 628, 648), // O
    (67, 683, 703), // [ → Å
    (74, 738, 758), // ; → Ö
    (75, 793, 813), // ' → Ä
    (44, 900, 947),
    (82, 914, 935), // independent AltGr+Slash
    (44, 975, 1022),
    (9, 989, 1009), // independent AltGr+1
];
pub(super) fn verify(m: &Machine) {
    if std::env::var_os("CTRL_TRACE").is_some() || m.reports.len() != 154 {
        for &(us, packet) in &m.reports {
            println!("{us:7} us {packet:02x?}");
        }
    }
    assert_eq!(m.reports.len(), 154);
    assert_eq!(m.usb.lock_writes, 2);
    assert_eq!(m.usb.locks, 0);
    let mut digits = String::new();
    let mut fallback = vec![];
    for &(_, packet) in &m.reports {
        match (packet[0], packet[2]) {
            (4, 0x62) => digits.push('0'),
            (4, k @ 0x59..=0x61) => digits.push(char::from(b'1' + k - 0x59)),
            (0x40, k) if k != 0 => fallback.push(k),
            _ => {}
        }
    }
    // ä å ö ä — – Å Ä Ö Å Ö Ä, then compare the four Right Alt fallbacks separately.
    assert_eq!(
        digits,
        concat!(
            "0228", "0229", "0246", "0228", "0151", "0150", "0197", "0196", "0214", "0197", "0214",
            "0196"
        )
    );
    assert_eq!(fallback, [0x38, 0x1e, 0x38, 0x1e]);
    println!("Verified twelve Alt codes and both held and independent Right Alt fallbacks");
}
