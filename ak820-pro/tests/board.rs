use ak820_pro::board::*;
use std::collections::BTreeMap;
#[path = "../src/pins.rs"]
mod pins;

#[test]
fn generic_keymap_and_via_reset_keep_the_board_defaults() {
    use ak820_pro::legacy::WireMap;
    for layer in [0, 3] {
        assert_eq!(DEFAULT.keys[layer][13].code, 0x4c); // Delete
        assert_eq!(DEFAULT.keys[layer][14].code, 0xa8); // Mute
        assert_eq!(DEFAULT.keys[layer][29].code, 0x4a); // Home
        assert_eq!(DEFAULT.keys[layer][45].code, 0x39); // Caps Lock
    }
    assert_eq!(DEFAULT.keys[0][76].code, 0xe3);
    assert_eq!(DEFAULT.keys[0][84].code, 0xe6);
    assert!(DEFAULT.keys[1].iter().all(|key| key.shift.is_none()));
    let stock = WireMap::export(&DEFAULT, &ENCODER).unwrap();
    let mut edited = stock.clone();
    let mut packet = [0; 32];
    packet[..6].copy_from_slice(&[5, 0, 0, 0, 0, 4]);
    edited.packet(&mut packet).unwrap();
    assert_ne!(edited, stock);
    packet[0] = 6;
    edited.packet(&mut packet).unwrap();
    assert_eq!(edited, stock);
}

#[cfg(feature = "via")]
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
        ("tx: B7", "tx: B3"),
        ("rx: B6", "rx: B7"),
        ("mosi: B11", "mosi: B3"),
        ("sck: D0", "sck: D1"),
        ("offset: [1, 2]", "offset: [2, 1]"),
        ("size: [128, 128]", "size: [128, 160]"),
        ("inversion: false", "inversion: true"),
        ("0xA8", "0xA8, cs: B6"),
    ] {
        let board = BOARD.replace(from, to);
        assert!(pins::generate(&board, LAYOUT).is_err(), "{from} -> {to}");
    }
    assert!(pins::generate(BOARD, &LAYOUT.replacen("m: [0, 0]", "m: [0, 1]", 1)).is_err());
    assert!(pins::generate(BOARD, &LAYOUT.replacen("led: [0, 0]", "led: [0, 1]", 1)).is_err());
}
