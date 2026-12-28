#![cfg(feature = "via")]

use gmmk_pro::Board;
use gmmk_pro_rev1::Board as Rev1;
use gmmk_pro_rev2::Board as Rev2;
use isycat_gmmk_pro::{COLS, KEYS, PID, ROWS, VID, keyboard, via};
use std::collections::BTreeSet;

// Reconstruct the complete encoder and dynamic matrix data through VIA,
// without reading defaults directly. QMK stores clockwise before CCW.
fn words<B: Board<3>, const DASH: bool>() -> Vec<u16> {
    let mut kbd = keyboard::<B, DASH>();
    let mut request = |command: &[u8]| {
        let mut p = [0u8; 32];
        p[..command.len()].copy_from_slice(command);
        via::handle(&mut kbd, &mut p);
        assert_eq!(p[0], command[0], "{command:?}");
        p
    };
    assert_eq!(request(&[0x11])[1], 4);
    let mut words = Vec::new();
    for l in 0..4 {
        for d in [1, 0] {
            let p = request(&[0x14, l, 0, d]);
            words.push(u16::from_be_bytes([p[4], p[5]]));
        }
    }
    let size = ROWS * COLS * 4 * 2;
    for offset in (0..size).step_by(28) {
        let [hi, lo] = (offset as u16).to_be_bytes();
        let n = (size - offset).min(28);
        let mut p = request(&[0x12, hi, lo, n as u8]);
        words.extend(
            p[4..4 + n]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_be_bytes),
        );
        // A VIA restore can replay every packet without rejecting custom keys.
        p[0] = 0x13;
        request(&p);
    }
    words
}

#[test]
fn reference_fingerprints() {
    // Word-wise FNV over all 360 words, checked against each external fixture below.
    let fingerprint = |words: Vec<u16>| {
        words.into_iter().fold(2166136261u32, |h, w| {
            (h ^ u32::from(w)).wrapping_mul(16777619)
        })
    };
    assert_eq!(fingerprint(words::<Rev1, false>()), 507766031);
    assert_eq!(fingerprint(words::<Rev2, false>()), 507766031);
    assert_eq!(fingerprint(words::<Rev1, true>()), 889787754);
}

#[test]
fn original_packet_numbers_remain_stable() {
    let mut kbd = keyboard::<Rev1, true>();
    let mut request = |cmd: &[u8]| {
        let mut p = [0; 32];
        p[..cmd.len()].copy_from_slice(cmd);
        via::handle(&mut kbd, &mut p);
        p
    };
    for code in (0x7e00u16..=0x7e06)
        .chain(0x7842..=0x784c)
        .chain(0x5220..=0x5223)
    {
        let [h, l] = code.to_be_bytes();
        assert_eq!(request(&[5, 1, 1, 0, h, l])[0], 5);
        assert_eq!(&request(&[4, 1, 1, 0])[4..6], &[h, l]);
    }
    assert_eq!(request(&[5, 4, 0, 0, 0, 0])[0], 0xff);
    assert_eq!(request(&[5, 0, 0, 0, 0x52, 0x24])[0], 0xff);
    assert_eq!(request(&[5, 0, 0, 0, 0x7e, 0x07])[0], 0xff);
    assert_eq!(request(&[0x15, 1, 0, 1, 0, 0xad])[0], 0x15);
    assert_eq!(&request(&[0x14, 1, 0, 1])[4..6], &[0, 0xad]);
    request(&[6]);
    assert_eq!(&request(&[0x14, 1, 0, 1])[4..6], &[0, 0xab]);
    assert_eq!(&request(&[4, 1, 1, 0])[4..6], &[0x78, 0x4c]);
    // Start halfway through Base's last binding and end in Fn's first.
    let before = request(&[0x12, 0, 174, 6]);
    assert_eq!(request(&[0x13, 0, 175, 3, 4, 0xff, 0xff])[0], 0xff);
    assert_eq!(request(&[0x12, 0, 174, 6]), before);
    assert_eq!(request(&[0x13, 0, 175, 3, 4, 0x7e, 0])[0], 0x13);
    assert_eq!(&request(&[0x12, 0, 175, 3])[4..7], &[4, 0x7e, 0]);
}

#[test]
#[ignore = "set DITTOKEYS_GMMK to the existing keyboard-firmware/gmmk-pro directory"]
fn five_original_images_and_via_definition() {
    let path = std::path::PathBuf::from(std::env::var_os("DITTOKEYS_GMMK").unwrap());
    for (name, offset, actual) in [
        ("rev1_ansi_isycat", 53288, words::<Rev1, false>()),
        ("rev1_iso_isycat", 53304, words::<Rev1, false>()),
        ("rev2_ansi_isycat", 50328, words::<Rev2, false>()),
        ("rev2_iso_isycat", 50332, words::<Rev2, false>()),
        ("rev1_ansi_isycat_emdash", 55272, words::<Rev1, true>()),
    ] {
        let bytes = std::fs::read(path.join(format!("gmmk_pro_{name}.bin"))).unwrap();
        assert_eq!(actual.len(), 360);
        for (i, w) in actual.into_iter().enumerate() {
            let at = offset - 16 + i * 2;
            assert_eq!(
                w,
                u16::from_le_bytes([bytes[at], bytes[at + 1]]),
                "{name} word {i}"
            );
        }
    }
    let via: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.join("gmmk_pro_isycat.json")).unwrap()).unwrap();
    assert_eq!(via["matrix"]["rows"], ROWS);
    assert_eq!(via["matrix"]["cols"], COLS);
    assert_eq!(via["vendorId"], format!("0x{VID:04X}"));
    assert_eq!(via["productId"], format!("0x{PID:04X}"));
    let mut session = isycat_gmmk_pro::Session::<Rev1>::default();
    let mut fields = BTreeSet::new();
    for menu in via["menus"].as_array().unwrap() {
        for group in menu["content"].as_array().unwrap() {
            for control in group["content"].as_array().unwrap() {
                let id = &control["content"];
                let channel = id[1].as_u64().unwrap() as u8;
                let field = id[2].as_u64().unwrap() as u8;
                let mut packet = [0; 32];
                packet[..3].copy_from_slice(&[8, channel, field]);
                session.via(0, &mut packet, |_| false);
                assert_eq!(packet[0], 8, "{control}");
                fields.insert((channel, field));
            }
        }
    }
    assert_eq!(fields.len(), 63);
    let names: Vec<_> = via["customKeycodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["shortName"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "PP_TD", "AltGr SE", "LED Zone", "TH 1", "TH 2", "TH 3", "TH 4"
        ]
    );
    let positions = via["layouts"]["keymap"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| row.as_array().unwrap())
        .filter_map(|s| s.as_str())
        .map(|s| s.lines().next().unwrap().to_string())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        positions,
        KEYS.iter()
            .map(|k| format!("{},{}", k.index / COLS, k.index % COLS))
            .collect()
    );
}
