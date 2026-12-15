//! VIA dynamic keymap commands. The caller owns transport and persistence.
use super::{Binding, Keymap};

pub fn handle<const L: usize, const N: usize>(
    map: &mut Keymap<L, N>,
    defaults: &Keymap<L, N>,
    cols: usize,
    packet: &mut [u8; 32],
) {
    if !dispatch(map, defaults, cols, packet) {
        packet[0] = 0xff
    }
}
fn dispatch<const L: usize, const N: usize>(
    map: &mut Keymap<L, N>,
    defaults: &Keymap<L, N>,
    cols: usize,
    p: &mut [u8; 32],
) -> bool {
    let lookup = |code| {
        defaults
            .keys
            .iter()
            .flatten()
            .find(|b| b.code == code)
            .copied()
            .unwrap_or(Binding {
                code,
                name: "VIA",
                shift: None,
            })
    };
    match p[0] {
        1 => p[1..3].copy_from_slice(&12u16.to_be_bytes()),
        4 | 5 => {
            let [l, r, c] = [p[1] as usize, p[2] as usize, p[3] as usize];
            if l >= L || c >= cols || cols > N || r >= N / cols {
                return false;
            }
            let b = &mut map.keys[l][r * cols + c];
            if p[0] == 4 {
                p[4..6].copy_from_slice(&b.code.to_be_bytes())
            } else {
                *b = lookup(u16::from_be_bytes([p[4], p[5]]))
            }
        }
        6 => map.keys = defaults.keys,
        0x0c => p[1] = 0,
        0x0d => p[1..3].fill(0),
        0x11 => p[1] = L as u8,
        0x12 | 0x13 => {
            let start = u16::from_be_bytes([p[1], p[2]]) as usize;
            let size = p[3] as usize;
            if size > 28 || start + size > L * N * 2 {
                return false;
            }
            let read = p[0] == 0x12;
            for (offset, byte) in (start..start + size).zip(&mut p[4..]) {
                let i = offset / 2;
                let b = &mut map.keys[i / N][i % N];
                let mut bytes = b.code.to_be_bytes();
                if read {
                    *byte = bytes[offset % 2]
                } else {
                    bytes[offset % 2] = *byte;
                    *b = lookup(u16::from_be_bytes(bytes))
                }
            }
        }
        _ => return false,
    }
    true
}
