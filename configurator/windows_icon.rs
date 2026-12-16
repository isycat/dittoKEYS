//! Write a Win32 resource file directly so builds need no external resource compiler.
use std::{env, fs, path::PathBuf};
#[path = "src/keyboard_icon.rs"]
mod keyboard_icon;

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    // Ordinal type and name, neutral language, no version or characteristics.
    for word in [
        data.len() as u32,
        32,
        (kind as u32) << 16 | 0xffff,
        (id as u32) << 16 | 0xffff,
        0,
        if kind == 0 { 0 } else { 0x1030 },
        0,
        0,
    ] {
        out.extend(word.to_le_bytes());
    }
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

pub fn embed() {
    const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
    for (i, size) in SIZES.into_iter().enumerate() {
        let id = (i + 1) as u16;
        // BITMAPINFOHEADER followed by bottom-up BGRA and a DWORD-aligned AND mask.
        let mut bitmap = Vec::new();
        for word in [40, size, 2 * size, 32 << 16 | 1, 0, 0, 0, 0, 0, 0] {
            bitmap.extend(word.to_le_bytes());
        }
        let pixels = keyboard_icon::rgba(size);
        for row in pixels.chunks_exact(size as usize * 4).rev() {
            for p in row.chunks_exact(4) {
                bitmap.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        bitmap.resize(bitmap.len() + (size.div_ceil(32) * 4 * size) as usize, 0);
        resource(&mut res, 3, id, &bitmap); // RT_ICON
        group.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        group.extend((bitmap.len() as u32).to_le_bytes());
        group.extend(id.to_le_bytes());
    }
    resource(&mut res, 14, 1, &group); // RT_GROUP_ICON
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("keyboard.res");
    fs::write(&path, res).unwrap();
    println!("cargo:rustc-link-arg-bin=dittoKEYS={}", path.display());
}
