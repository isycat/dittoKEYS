use ak820_pro::board::*;
use ak820_pro::legacy::{self, WireMap};
use std::collections::BTreeMap;
#[path = "../src/pins.rs"]
mod pins;

// QMK stores compiled defaults little endian, VIA sends big endian.
fn swap_words(bytes: &[u8]) -> Vec<u8> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|[a, b]| [*b, *a])
        .collect()
}

#[test]
fn all_360_bindings_and_separate_altgr_layer() {
    let wire = WireMap::export(&DEFAULT, &ENCODER).unwrap();
    let table = swap_words(wire.matrix());
    assert_eq!(table.len(), 720);
    let digest = table.iter().fold(2166136261u32, |h, &v| {
        (h ^ u32::from(v)).wrapping_mul(16777619)
    });
    assert_eq!(digest, 0xa385f1d1);
    assert_eq!(
        DEFAULT.layers.map(|l| l.name),
        ["base", "altgr", "fn", "mac", "mac_fn"]
    );
    assert_eq!(legacy::encode(DEFAULT.keys[0][84]), Ok(0x7e14));
    assert_eq!(DEFAULT.keys[0][85].code, 0x5222);
    assert_eq!(legacy::encode(DEFAULT.keys[0][14]), Ok(0x7e13));
    for layer in [2, 3, 4] {
        assert_eq!(DEFAULT.keys[layer][14].code, 0xa8);
    }
    for (index, plain, shift) in [(46, "å", "Å"), (39, "ö", "Ö"), (33, "ä", "Ä")] {
        let action = DEFAULT.resolve(1, index).unwrap().binding;
        assert_eq!(action.text(false), Some(plain));
        assert_eq!(action.text(true), Some(shift));
    }
    assert_eq!(DEFAULT.resolve(1, 31).unwrap().mods, 0x40);
    assert_eq!(DEFAULT.resolve(4, 84).unwrap().binding.code, 0xe7);
}

fn geometry(json: &[u8]) -> BTreeMap<usize, (f64, f64, f64)> {
    let doc: serde_json::Value = serde_json::from_slice(json).unwrap();
    assert_eq!(doc["matrix"]["rows"], 6);
    assert_eq!(doc["matrix"]["cols"], 15);
    assert_eq!(doc["vendorId"], "0x0C45");
    assert_eq!(doc["productId"], "0x8009");
    let mut keys = BTreeMap::new();
    let mut y = 0.;
    for row in doc["layouts"]["keymap"].as_array().unwrap() {
        let mut x = 0.;
        let mut w = 1.;
        for cell in row.as_array().unwrap() {
            if let Some(label) = cell.as_str() {
                let (r, c) = label.lines().next().unwrap().split_once(',').unwrap();
                let index = r.parse::<usize>().unwrap() * COLS + c.parse::<usize>().unwrap();
                assert_eq!(label.ends_with("e0"), index == 14);
                assert!(keys.insert(index, (x, y, w)).is_none());
                x += w;
                w = 1.;
            } else {
                x += cell["x"].as_f64().unwrap_or(0.);
                y += cell["y"].as_f64().unwrap_or(0.);
                w = cell["w"].as_f64().unwrap_or(1.);
            }
        }
        y += 1.;
    }
    keys
}
fn compiled() -> BTreeMap<usize, (f64, f64, f64)> {
    KEYS.iter()
        .map(|k| (k.index, (k.x as f64, k.y as f64, k.width as f64)))
        .collect()
}

#[test]
fn matrix_and_panel_constraints() {
    assert_eq!((ROWS, COLS, KEYS.len()), (6, 15, 82));
    assert_eq!((VID, PID), (0x0c45, 0x8009));
    assert_eq!(compiled()[&88], (14.25, 5.5, 1.));
    assert_eq!(compiled()[&73], (14.25, 4.5, 1.));
    assert_eq!(compiled()[&14], (15.5, 0., 1.));
    assert_eq!(
        LCD_V1,
        Lcd {
            madctl: 0xa8,
            inversion: false
        }
    );
    assert_eq!(
        LCD_V2,
        Lcd {
            madctl: 0x68,
            inversion: true
        }
    );
    assert_eq!((LCD_CS.port, LCD_CS.bit), (b'B', 8));
    assert_eq!((LCD_DC.port, LCD_DC.bit), (b'D', 14));
    assert_eq!((LCD_RESET.port, LCD_RESET.bit), (b'A', 17));
    assert_eq!((LCD_BACKLIGHT.port, LCD_BACKLIGHT.bit), (b'A', 16));
    assert_eq!((SPI0_SCK.port, SPI0_SCK.bit), (b'D', 0));
    assert_eq!((SPI0_MOSI.port, SPI0_MOSI.bit), (b'D', 2));
    assert_eq!(
        STROBE.map(|p| (p.port, p.bit)),
        [
            (b'B', 14),
            (b'B', 15),
            (b'B', 19),
            (b'D', 19),
            (b'A', 19),
            (b'A', 18)
        ]
    );
    assert_eq!(
        READ.map(|p| p.bit),
        [4, 5, 0, 1, 2, 3, 6, 7, 4, 5, 6, 7, 14, 8, 9]
    );
    assert_eq!(READ.map(|p| p.port), *b"AACCCCAACCCCCCC");
    #[cfg(feature = "via")]
    assert_eq!(geometry(VIA_LAYOUT.as_bytes()), compiled());
}

#[test]
fn reject_overlaps_and_inconsistent_panel_variants() {
    pins::generate(BOARD, LAYOUT).unwrap();
    assert!(pins::generate(BOARD, &LAYOUT.replacen("at: [0, 0]", "at: [1, 0]", 1)).is_err());
    for (from, to) in [
        ("A17", "C14"),
        ("B8", "D14"),
        ("B1,", "D1,"),
        ("B19", "A20"),
        ("A11", "A16"),
        ("0x68", "0xA8"),
        ("inversion: true", "inversion: false"),
        ("inversion: false", "inversion: true"),
        ("0xA8", "0xA8, cs: B6"),
    ] {
        let board = BOARD.replace(from, to);
        assert!(pins::generate(&board, LAYOUT).is_err(), "{from} -> {to}");
    }
    assert!(pins::generate(BOARD, &LAYOUT.replacen("m: [0, 0]", "m: [0, 1]", 1)).is_err());
    assert!(pins::generate(BOARD, &LAYOUT.replacen("led: [0, 0]", "led: [0, 1]", 1)).is_err());
}

#[test]
#[ignore = "set AK820_REFERENCE to a local copy of the owner's ak820-pro reference directory"]
fn owner_geometry_keymaps_and_panel_initialization() {
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("AK820_REFERENCE").unwrap());
    for name in ["ak820_pro_isycat.json", "ak820_pro_isycat_keymap-only.json"] {
        assert_eq!(geometry(&fs::read(root.join(name)).unwrap()), compiled());
    }
    for (v, panel) in [(1, LCD_V1), (2, LCD_V2)] {
        for suffix in ["", "_emdash"] {
            let bin = fs::read(root.join(format!("ak820pro_isycat_lcd-v{v}{suffix}.bin"))).unwrap();
            play_next_reference(&bin, !suffix.is_empty());
            let wire = WireMap::export(&DEFAULT, &ENCODER).unwrap();
            let table = swap_words(wire.matrix());
            let positions: Vec<_> = bin
                .windows(table.len())
                .enumerate()
                .filter(|(_, w)| *w == table)
                .map(|(i, _)| i)
                .collect();
            assert_eq!(positions.len(), 1);
            let start = positions[0];
            let enc = &bin[start - 16..start];
            assert_eq!(enc, swap_words(wire.encoder()));
            let owner =
                WireMap::from_bytes(&swap_words(&bin[start..start + 720]), &swap_words(enc))
                    .unwrap();
            let (mut map, mut turns) = (DEFAULT.clone(), ENCODER);
            map.keys[0].fill(keyboard_core::Binding::NONE);
            turns[0] = [0; 2];
            owner.apply(&mut map, &mut turns);
            assert_eq!(map, DEFAULT);
            assert_eq!(turns, ENCODER);
            assert_eq!(WireMap::export(&map, &turns).unwrap(), owner);
            let mut init = vec![0x3a, 0, 1, 5];
            if panel.inversion {
                init.extend([0x21, 0, 0]);
            }
            init.extend([0x11, 120, 0, 0x29, 20, 0, 0x36, 0, 1, panel.madctl]);
            assert_eq!(bin.windows(init.len()).filter(|w| *w == init).count(), 1);
        }
    }
}

// Inspect the known builds as data only. Resolve Thumb literal loads from
// their instruction sites so an unrelated constant cannot pass the check.
fn play_next_reference(bin: &[u8], emdash: bool) {
    let half = |pc: usize| u16::from_le_bytes(bin[pc..pc + 2].try_into().unwrap());
    let literal = |pc: usize, reg: u16| {
        let op = half(pc);
        assert_eq!(op >> 8, 0x48 + reg);
        let address = ((pc + 4) & !3) + usize::from(op & 0xff) * 4;
        u32::from_le_bytes(bin[address..address + 4].try_into().unwrap())
    };
    // The configuration initializer stores a word at offset eight.
    let cfg = literal(0x78ea, 4);
    assert_eq!(half(0x7906), 0x60a3); // str r3, [r4, #8]
    assert_eq!(literal(0x7902, 3) as u8, 30);
    let next = if emdash { 0x829c } else { 0x8300 };
    assert_eq!(literal(next - 36, 3), 0x7e13);
    assert_eq!(half(next - 6), 0x2b01); // cmp r3, #1
    assert_eq!(half(next - 4), 0xd800); // bhi to Next
    assert_eq!(half(next), 0x20ab);
    let timeout = if emdash { 0x8f18 } else { 0x8f64 };
    assert_eq!(literal(timeout, 4), cfg);
    // Load config[8], multiply by ten and compare elapsed milliseconds.
    for (i, op) in [0x7a22, 0x0093, 0x189b, 0x005b, 0x4298, 0xda00]
        .into_iter()
        .enumerate()
    {
        assert_eq!(half(timeout + 2 + i * 2), op);
    }
    assert_eq!(half(timeout + 0x100), 0x20ae); // Play/Pause
}
