//! Offline translation between the reference VIA v12 buffers and the editor.
//! The wire layer order is Windows, Windows Fn, Mac, Mac Fn. The editor
//! additionally owns an AltGr layer at index 1 which never goes on this wire.
use crate::board::{COLS, DEFAULT, ENCODER, KEYS, Map, ROWS};
use keyboard_core::Binding;

const LAYERS: [usize; 4] = [0, 2, 3, 4];
const CELLS: usize = ROWS * COLS;
pub const MATRIX_BYTES: usize = LAYERS.len() * CELLS * 2;
pub const ENCODER_BYTES: usize = LAYERS.len() * 4;
pub type Turns = [[u16; 2]; ENCODER.len()];

// The 27 keyboard-specific codes include 0x7e10..0x7e1a.
// The core consumes those as text and some earlier codes as tap gestures.
// Keep this board's actions in a separate, editor-only range.
const WIRE_BASE: u16 = 0x7e00;
const EDITOR_BASE: u16 = 0x7f00;
const CUSTOM: [&str; 27] = [
    "ScreenToggle",
    "Bluetooth1",
    "Bluetooth2",
    "Bluetooth3",
    "Dongle",
    "Pair",
    "RGBM_TOG",
    "RGBM_MOD",
    "RGBM_RMOD",
    "RGBM_HUI",
    "RGBM_HUD",
    "RGBM_SAI",
    "RGBM_SAD",
    "RGBM_VAI",
    "RGBM_VAD",
    "RGBM_SPI",
    "RGBM_SPD",
    "AnimationToggle",
    "ScreenMedia",
    "PlayNext",
    "SwedishAltGr",
    "LedZones",
    "TapHold1",
    "TapHold2",
    "TapHold3",
    "TapHold4",
    "GameMode",
];
pub(crate) const BT1: u16 = EDITOR_BASE + 1;
pub(crate) const BT2: u16 = EDITOR_BASE + 2;
pub(crate) const BT3: u16 = EDITOR_BASE + 3;
pub(crate) const DONGLE: u16 = EDITOR_BASE + 4;
pub(crate) const PAIR: u16 = EDITOR_BASE + 5;
pub(crate) const PLAY_NEXT: u16 = EDITOR_BASE + 19;

const fn editor_action(code: u16) -> u16 {
    if code < WIRE_BASE {
        return code;
    }
    assert!(code < WIRE_BASE + CUSTOM.len() as u16);
    EDITOR_BASE + (code - WIRE_BASE)
}

pub const fn editor_turns<const N: usize>(mut raw: [[u16; 2]; N]) -> [[u16; 2]; N] {
    let mut layer = 0;
    while layer < raw.len() {
        raw[layer] = [editor_action(raw[layer][0]), editor_action(raw[layer][1])];
        layer += 1;
    }
    raw
}

pub const fn editor_defaults(mut map: Map) -> Map {
    let mut layer = 0;
    while layer < map.keys.len() {
        let mut i = 0;
        while i < CELLS {
            let b = &mut map.keys[layer][i];
            // Generated layer numbers already include AltGr. Only relocate
            // declared custom actions. Real text carries a shift string.
            if b.shift.is_none() {
                b.code = editor_action(b.code);
            }
            i += 1;
        }
        layer += 1;
    }
    map
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Length,
    Layer,
    Text,
    UnusedSwitch,
    UnsupportedCode(u16),
    Packet,
}

fn translate(code: u16, import: bool) -> Result<u16, Error> {
    // Layer-bearing QMK actions have three different operand widths.
    let (shift, mask) = match code {
        0x4000..=0x4fff => (8, 15),                   // LT
        0x5000..=0x51ff => (5, 15),                   // LM
        0x5200..=0x529f | 0x52c0..=0x52df => (0, 31), // TO, MO, DF, TG, OSL, TT
        0x0000..=0x3fff
        | 0x52a0..=0x52bf
        | 0x5600..=0x57ff
        | 0x7000..=0x74ff
        | 0x7700..=0x777f
        | 0x7800..=0x78ff
        | 0x7c00..=0x7dff => return Ok(code),
        _ => {
            let (source, dest) = if import {
                (WIRE_BASE, EDITOR_BASE)
            } else {
                (EDITOR_BASE, WIRE_BASE)
            };
            if (source..source + CUSTOM.len() as u16).contains(&code) {
                return Ok(dest + (code - source));
            }
            if !import && (0x7e10..=0x7e1f).contains(&code) {
                return Err(Error::Text);
            }
            return Err(Error::UnsupportedCode(code));
        }
    };
    let layer = usize::from((code >> shift) & mask);
    let next = if import {
        LAYERS.get(layer).copied()
    } else {
        LAYERS.iter().position(|&n| n == layer)
    }
    .ok_or(Error::Layer)?;
    Ok((code & !(mask << shift)) | ((next as u16) << shift))
}

pub fn decode(code: u16) -> Result<Binding, Error> {
    decode_with_defaults(code, &DEFAULT)
}

fn decode_with_defaults(code: u16, defaults: &Map) -> Result<Binding, Error> {
    let code = translate(code, true)?;
    let named = defaults
        .keys
        .iter()
        .flatten()
        .find(|k| k.code == code && k.shift.is_none());
    Ok(named.copied().unwrap_or_else(|| Binding {
        code,
        shift: None,
        name: code
            .checked_sub(EDITOR_BASE)
            .and_then(|i| CUSTOM.get(usize::from(i)))
            .copied()
            .unwrap_or("VIA"),
    }))
}

pub fn encode(binding: Binding) -> Result<u16, Error> {
    if binding.shift.is_some() {
        return Err(Error::Text);
    }
    translate(binding.code, false)
}

const POPULATED: [bool; CELLS] = {
    let mut result = [false; CELLS];
    let mut i = 0;
    while i < KEYS.len() {
        result[KEYS[i].index] = true;
        i += 1;
    }
    result
};

fn cell(index: usize, code: u16) -> Result<(), Error> {
    if code != 0 && !POPULATED[index % CELLS] {
        return Err(Error::UnusedSwitch);
    }
    Ok(())
}

fn read(bytes: &[u8], index: usize) -> u16 {
    u16::from_be_bytes([bytes[2 * index], bytes[2 * index + 1]])
}
fn write(bytes: &mut [u8], index: usize, code: u16) {
    bytes[2 * index..2 * index + 2].copy_from_slice(&code.to_be_bytes());
}

/// Validated big-endian matrix and encoder buffers in QMK EEPROM order.
/// Direction 1 is clockwise on the wire and the first word in each pair.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WireMap {
    matrix: [u8; MATRIX_BYTES],
    encoder: [u8; ENCODER_BYTES],
}

impl WireMap {
    pub fn from_bytes(matrix: &[u8], encoder: &[u8]) -> Result<Self, Error> {
        let value = Self {
            matrix: matrix.try_into().map_err(|_| Error::Length)?,
            encoder: encoder.try_into().map_err(|_| Error::Length)?,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn matrix(&self) -> &[u8; MATRIX_BYTES] {
        &self.matrix
    }
    pub fn encoder(&self) -> &[u8; ENCODER_BYTES] {
        &self.encoder
    }

    fn validate(&self) -> Result<(), Error> {
        for i in 0..MATRIX_BYTES / 2 {
            let code = read(&self.matrix, i);
            cell(i, code)?;
            translate(code, true)?;
        }
        for i in 0..ENCODER_BYTES / 2 {
            translate(read(&self.encoder, i), true)?;
        }
        Ok(())
    }

    pub fn export(map: &Map, turns: &Turns) -> Result<Self, Error> {
        let mut out = Self {
            matrix: [0; MATRIX_BYTES],
            encoder: [0; ENCODER_BYTES],
        };
        for (wire, editor) in LAYERS.into_iter().enumerate() {
            // The four-layer format has no editable parent metadata.
            if map.layers[editor] != DEFAULT.layers[editor] {
                return Err(Error::Layer);
            }
            for (i, &binding) in map.keys[editor].iter().enumerate() {
                let code = encode(binding)?;
                cell(i, code)?;
                write(&mut out.matrix, wire * CELLS + i, code);
            }
            for (dir, &code) in turns[editor].iter().enumerate() {
                write(
                    &mut out.encoder,
                    wire * 2 + (1 - dir),
                    translate(code, false)?,
                );
            }
        }
        Ok(out)
    }

    /// The constructor and packet edits validate every code before this
    /// mutation. Never touch the private AltGr bindings, parent or knob.
    pub fn apply(&self, map: &mut Map, turns: &mut Turns) {
        self.apply_with_defaults(map, turns, &DEFAULT)
    }

    pub fn apply_with_defaults(&self, map: &mut Map, turns: &mut Turns, defaults: &Map) {
        for (wire, editor) in LAYERS.into_iter().enumerate() {
            map.layers[editor] = defaults.layers[editor];
            for (i, binding) in map.keys[editor].iter_mut().enumerate() {
                *binding = decode_with_defaults(read(&self.matrix, wire * CELLS + i), defaults)
                    .expect("validated VIA code");
            }
            for (dir, code) in turns[editor].iter_mut().enumerate() {
                *code = translate(read(&self.encoder, wire * 2 + (1 - dir)), true)
                    .expect("validated encoder");
            }
        }
    }

    /// Apply one offline VIA packet atomically. Reject writes that would
    /// temporarily form invalid words, including at a partial chunk edge.
    pub fn packet(&mut self, p: &mut [u8; 32]) -> Result<(), Error> {
        self.packet_with_defaults(p, &DEFAULT, &ENCODER)
    }

    pub fn packet_with_defaults(
        &mut self,
        p: &mut [u8; 32],
        defaults: &Map,
        turns: &Turns,
    ) -> Result<(), Error> {
        let mut next = self.clone();
        let result = next.edit(p, defaults, turns).and_then(|_| next.validate());
        if result.is_ok() {
            *self = next;
        } else {
            p[0] = 0xff;
        }
        result
    }

    fn edit(&mut self, p: &mut [u8; 32], defaults: &Map, turns: &Turns) -> Result<(), Error> {
        let [a, b, c] = [p[1], p[2], p[3]].map(usize::from);
        match p[0] {
            1 => p[1..3].copy_from_slice(&12u16.to_be_bytes()),
            0x11 => p[1] = LAYERS.len() as u8,
            4 | 5 if a < LAYERS.len() && b < ROWS && c < COLS => {
                let index = a * CELLS + b * COLS + c;
                if p[0] == 4 {
                    p[4..6].copy_from_slice(&read(&self.matrix, index).to_be_bytes());
                } else {
                    write(&mut self.matrix, index, u16::from_be_bytes([p[4], p[5]]));
                }
            }
            6 => *self = Self::export(defaults, turns)?,
            0x12 | 0x13 if (1..=28).contains(&c) => {
                let start = (a << 8) | b;
                let range = self.matrix.get_mut(start..start + c).ok_or(Error::Packet)?;
                if p[0] == 0x12 {
                    p[4..4 + c].copy_from_slice(range);
                } else {
                    range.copy_from_slice(&p[4..4 + c]);
                }
            }
            0x14 | 0x15 if a < LAYERS.len() && b == 0 && c < 2 => {
                let index = a * 2 + (1 - c);
                if p[0] == 0x14 {
                    p[4..6].copy_from_slice(&read(&self.encoder, index).to_be_bytes());
                } else {
                    write(&mut self.encoder, index, u16::from_be_bytes([p[4], p[5]]));
                }
            }
            _ => return Err(Error::Packet),
        }
        Ok(())
    }
}
