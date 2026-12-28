use ak820_pro::board::*;
use ak820_pro::lcd::Revision;
use ak820_pro::legacy::{self, WireMap};
use isycat_ak820_pro::{DEFAULT, ENCODER};
use std::collections::BTreeMap;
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
#[ignore = "set AK820_REFERENCE to a local copy of a local ak820-pro reference directory"]
fn owner_geometry_keymaps_and_panel_initialization() {
    use std::{fs, path::PathBuf};
    let root = PathBuf::from(std::env::var_os("AK820_REFERENCE").unwrap());
    owner_assets(&root.join("lcd-assets"));
    for name in ["ak820_pro_isycat.json", "ak820_pro_isycat_keymap-only.json"] {
        assert_eq!(geometry(&fs::read(root.join(name)).unwrap()), compiled());
    }
    for (v, panel) in [(1, Revision::V1), (2, Revision::V2)] {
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
            owner.apply_with_defaults(&mut map, &mut turns, &DEFAULT);
            assert_eq!(map, DEFAULT);
            assert_eq!(turns, ENCODER);
            assert_eq!(WireMap::export(&map, &turns).unwrap(), owner);
            let mut init = vec![];
            panel
                .initialization(|cmd, data, delay| {
                    init.extend([
                        cmd,
                        delay.try_into().unwrap(),
                        data.len().try_into().unwrap(),
                    ]);
                    init.extend_from_slice(data);
                    Ok(())
                })
                .unwrap();
            assert_eq!(bin.windows(init.len()).filter(|w| *w == init).count(), 1);
        }
    }
}

fn owner_assets(root: &std::path::Path) {
    use ak820_pro::assets::{ASSET_BASE, Asset, Error, Storage};
    use std::fs;
    struct Dump(Vec<u8>);
    impl Storage for Dump {
        fn read(&mut self, addr: u32, dst: &mut [u8]) -> Result<(), Error> {
            let start = (addr - ASSET_BASE) as usize;
            dst.copy_from_slice(&self.0[start..start + dst.len()]);
            Ok(())
        }
    }
    let mut dump = Dump(fs::read(root.join("flash_assets.bin")).unwrap());
    for (id, name) in [
        "2_4_g_icon_24x24",
        "Iosevka-Medium-20",
        "Iosevka-Regular-30",
        "apple_icon_24x24",
        "bluetooth_icon_24x24",
        "cable_icon_24x24",
        "sonixqmk",
        "windows_icon_24x24",
        "zz_picture",
    ]
    .into_iter()
    .enumerate()
    {
        let asset = Asset::find(&mut dump, id as u16).unwrap();
        let glyphs = matches!(id, 1 | 2);
        let first = if glyphs { 32 } else { 0 };
        let last = if glyphs { 126 } else { 0 };
        let start = (asset.tile_address(first).unwrap() - ASSET_BASE) as usize;
        let (w, h) = asset.size();
        let end = (asset.tile_address(last).unwrap() - ASSET_BASE) as usize
            + usize::from(w) * usize::from(h) * 2;
        let raw = fs::read(root.join("raw").join(format!("{name}.raw"))).unwrap();
        // Raw tiles are in SPI display order, the flash pack stores
        // little-endian words for the original DMA path.
        let packed = swap_words(&dump.0[start..end]);
        let width = usize::from(w) * 2;
        let height = usize::from(h);
        let count = usize::from(last - first + 1);
        assert_eq!(packed.len(), raw.len());
        // The raw font is a horizontal atlas of 95 glyphs. In the flash
        // pack each glyph occupies a contiguous tile.
        for glyph in 0..count {
            for row in 0..height {
                let src = (glyph * height + row) * width;
                let dst = (row * count + glyph) * width;
                assert_eq!(
                    &packed[src..src + width],
                    &raw[dst..dst + width],
                    "asset {name}"
                );
            }
        }
        assert_eq!(asset.tile_address(last + 1), Err(Error::Bounds));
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
    // PFPA UART at +8. OR in 0xc0 << 2 (TX2) and 0xc0 << 4 (RX2).
    assert_eq!(
        &bin[0x709a..0x70b4],
        &[
            0xc0, 0x22, 0x99, 0x68, 0x92, 0, 0x0a, 0x43, 0x9a, 0x60, 0xc0, 0x22, 0x99, 0x68, 0x12,
            1, 0x0a, 0x43, 0x9a, 0x60, 0x70, 0x47, 0, 0x20, 4, 0x40
        ]
    );
    // SPI1 MISO and MOSI use PFPA SPI bits 8 and 10 respectively.
    assert_eq!(literal(0x5e22, 3), 0x4004_2000);
    for (pc, shift) in [(0x5e2c, 1), (0x5e3a, 3)] {
        assert_eq!(half(pc), 0x2280);
        assert_eq!(half(pc + 2), 0x12 | (shift << 6));
        assert_eq!(half(pc + 4), 0x430a);
        assert_eq!(half(pc + 6), 0x611a);
    }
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
