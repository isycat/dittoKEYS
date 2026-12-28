use ak820_pro::legacy::{self, Error, WireMap};
use isycat_ak820_pro::{DEFAULT, ENCODER};
use keyboard_core::Binding;

fn defaults() -> WireMap {
    WireMap::export(&DEFAULT, &ENCODER).unwrap()
}
fn command(w: &mut WireMap, request: &[u8]) -> [u8; 32] {
    let mut p = [0; 32];
    p[..request.len()].copy_from_slice(request);
    w.packet_with_defaults(&mut p, &DEFAULT, &ENCODER).unwrap();
    p
}

#[test]
fn legacy_actions_cannot_be_editor_text_or_tap_actions() {
    for code in 0x7e00..=0x7e1a {
        let binding = legacy::decode(code).unwrap();
        assert_eq!(binding.shift, None);
        assert!(!(0x7e00..=0x7e1f).contains(&binding.code));
        assert_eq!(legacy::encode(binding), Ok(code));
        assert!(legacy::decode(binding.code).is_err());
    }
    for code in 0x7e10..=0x7e1f {
        assert_eq!(
            legacy::encode(Binding {
                code,
                ..Binding::NONE
            }),
            Err(Error::Text)
        );
    }
    for code in [0x7e1b, 0x7e1f, 0x7fff, 0xffff] {
        assert_eq!(legacy::decode(code), Err(Error::UnsupportedCode(code)));
    }
    let text = DEFAULT.keys[1][39];
    assert_eq!(text.code, 0x7e11);
    assert_eq!(text.text(false), Some("ö"));
    let animation = legacy::decode(text.code).unwrap();
    assert_eq!(animation.name, "AnimationToggle");
    assert_eq!(animation.text(false), None);
    assert_eq!(legacy::encode(text), Err(Error::Text));
}

#[test]
fn layer_actions_preserve_modifier_and_tap_bits() {
    for (wire, editor) in [
        (0x4004, 0x4004),
        (0x414f, 0x424f),
        (0x43a0, 0x44a0),
        (0x503f, 0x505f),
        (0x5067, 0x5087),
        (0x5201, 0x5202),
        (0x5223, 0x5224),
        (0x5241, 0x5242),
        (0x5262, 0x5263),
        (0x5282, 0x5283),
        (0x52a1, 0x52a1),
        (0x52c3, 0x52c4),
    ] {
        let b = legacy::decode(wire).unwrap();
        assert_eq!(b.code, editor);
        assert_eq!(legacy::encode(b), Ok(wire));
    }
    for code in [0x4404, 0x5087, 0x5224, 0x5265, 0x52df] {
        assert_eq!(legacy::decode(code), Err(Error::Layer));
    }
    for code in [
        0x4104, 0x5031, 0x5201, 0x5221, 0x5261, 0x5281, 0x52c1, 0x5225,
    ] {
        assert_eq!(
            legacy::encode(Binding {
                code,
                ..Binding::NONE
            }),
            Err(Error::Layer)
        );
    }
}

#[test]
fn edited_matrix_and_knob_round_trip_while_preserving_private_altgr() {
    let mut wire = defaults();
    assert_eq!(command(&mut wire, &[0x11])[1], 4);
    assert_eq!(&command(&mut wire, &[1])[1..3], &[0, 12]);
    assert_eq!(&command(&mut wire, &[4, 0, 5, 10])[4..6], &[0x52, 0x21]);
    assert_eq!(&command(&mut wire, &[4, 1, 2, 1])[4..6], &[0x7e, 1]);
    assert_eq!(&command(&mut wire, &[0x14, 0, 0, 0])[4..6], &[0, 0xaa]);
    assert_eq!(&command(&mut wire, &[0x14, 0, 0, 1])[4..6], &[0, 0xa9]);
    command(&mut wire, &[5, 1, 2, 1, 0x7e, 0x11]);
    command(&mut wire, &[0x15, 2, 0, 0, 0x52, 0x23]);
    command(&mut wire, &[0x15, 2, 0, 1, 0x7e, 0x12]);
    // Cross the Windows/Fn boundary, editing three adjacent bytes.
    command(&mut wire, &[0x13, 0, 179, 3, 4, 0x52, 0x61]);
    assert_eq!(
        &command(&mut wire, &[0x12, 0, 179, 3])[4..7],
        &[4, 0x52, 0x61]
    );
    let (mut map, mut turns) = (DEFAULT.clone(), ENCODER);
    map.keys[1][0] = map.keys[1][39];
    map.layers[1].parent = 3;
    turns[1] = [0x7e11, 0x5221];
    let private = (map.keys[1], map.layers[1], turns[1]);
    wire.apply_with_defaults(&mut map, &mut turns, &DEFAULT);
    assert_eq!((map.keys[1], map.layers[1], turns[1]), private);
    assert_eq!(map.keys[0][89].code, 4);
    assert_eq!(map.keys[2][0].code, 0x5262);
    assert_eq!(map.keys[2][31].name, "AnimationToggle");
    assert_eq!(map.keys[2][31].shift, None);
    assert_eq!(turns[3], [0x5224, legacy::decode(0x7e12).unwrap().code]);
    assert_eq!(&wire.encoder()[8..12], &[0x7e, 0x12, 0x52, 0x23]);
    assert_eq!(WireMap::export(&map, &turns).unwrap(), wire);
    command(&mut wire, &[6]);
    wire.apply_with_defaults(&mut map, &mut turns, &DEFAULT);
    assert_eq!((map.keys[1], map.layers[1], turns[1]), private);
    assert_eq!(WireMap::export(&map, &turns).unwrap(), defaults());
}

#[test]
fn malformed_or_unrepresentable_edits_never_partially_apply() {
    let mut wire = defaults();
    let before = wire.clone();
    for invalid in [
        &[5, 4, 0, 0, 0, 4][..],
        &[5, 1, 6, 0, 0, 4],
        &[5, 0, 0, 15, 0, 4],
        &[5, 1, 3, 12, 0, 4],
        &[5, 0, 0, 1, 0x7e, 0x1b],
        &[0x13, 0, 0, 4, 0, 4, 0x52, 0x24],
        &[0x13, 0, 1, 0],
        &[0x12, 2, 207, 2],
        &[0x12, 0, 0, 29],
        &[0x13, 255, 255, 28],
        &[0x15, 0, 1, 1, 0, 4],
        &[0x15, 0, 0, 2, 0, 4],
        &[0x14, 4, 0, 1],
        &[0x15, 3, 0, 1, 0x7f, 0x11],
        &[0x15, 0, 0, 1, 0x52, 0x24],
    ] {
        let mut p = [0; 32];
        p[..invalid.len()].copy_from_slice(invalid);
        assert!(wire.packet(&mut p).is_err(), "{invalid:?}");
        assert_eq!(p[0], 0xff);
        assert_eq!(wire, before);
    }
    assert_eq!(
        WireMap::from_bytes(&wire.matrix()[..719], wire.encoder()),
        Err(Error::Length)
    );
    assert_eq!(
        WireMap::from_bytes(wire.matrix(), &wire.encoder()[..15]),
        Err(Error::Length)
    );
    let mut turns = ENCODER;
    turns[2][1] = 0x7e11;
    assert_eq!(WireMap::export(&DEFAULT, &turns), Err(Error::Text));
    let mut map = DEFAULT.clone();
    map.keys[2][0] = map.keys[1][39];
    assert_eq!(WireMap::export(&map, &ENCODER), Err(Error::Text));
    map.keys[2][0] = Binding::NONE;
    map.layers[4].parent = 0;
    assert_eq!(WireMap::export(&map, &ENCODER), Err(Error::Layer));
}

#[test]
fn full_via_transfer_restores_every_matrix_word_and_knob_direction() {
    let mut source = defaults();
    let mut copy =
        WireMap::from_bytes(&[0; legacy::MATRIX_BYTES], &[0; legacy::ENCODER_BYTES]).unwrap();
    for offset in (0..legacy::MATRIX_BYTES).step_by(28) {
        let size = (legacy::MATRIX_BYTES - offset).min(28);
        let [hi, lo] = (offset as u16).to_be_bytes();
        let mut p = command(&mut source, &[0x12, hi, lo, size as u8]);
        p[0] = 0x13;
        copy.packet(&mut p).unwrap();
    }
    for layer in 0..4 {
        for dir in 0..2 {
            let mut p = command(&mut source, &[0x14, layer, 0, dir]);
            p[0] = 0x15;
            copy.packet(&mut p).unwrap();
        }
    }
    assert_eq!(copy, source);
}
