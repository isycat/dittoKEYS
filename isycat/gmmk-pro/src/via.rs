//! QMK's four dynamic layers exclude dittoKEYS' dedicated AltGr layer.
//! Translate at the packet boundary so the regular scanner and storage always
//! see the input engine's native layer and action codes.
use crate::{COLS, Keyboard, Personal, ROWS};
use crate::{
    Session,
    lighting::{Lighting, ScrollTarget},
};
use gmmk_pro::Board;
use keyboard_core::engine::Settings;

// VIA v3 effect numbers, in keyboard_core::lighting::EFFECTS order.
const EFFECTS: [u8; keyboard_core::lighting::EFFECTS.len()] =
    [1, 5, 12, 13, 14, 15, 19, 23, 34, 41];

impl<B: Board<3>, const DASH: bool> Session<B, DASH> {
    /// Process one 32-byte packet. A custom save request is reported to
    /// the storage owner before acknowledging it to VIA.
    pub fn via(&mut self, now: u32, p: &mut [u8; 32], save: impl FnOnce(&mut Self) -> bool) {
        self.lights.painting(now);
        match p[0] {
            7 | 8 => {
                if setting(self.keyboard.settings_mut(), &mut self.lights, now, p).is_none() {
                    p[0] = 0xff;
                }
            }
            9 => {
                if !matches!(p[1], 0 | 3) || !save(self) {
                    p[0] = 0xff;
                }
            }
            _ => handle(&mut self.keyboard, p),
        }
    }
}

fn setting(s: &mut Settings, lights: &mut Lighting, now: u32, p: &mut [u8; 32]) -> Option<()> {
    let [cmd, channel, id, a, b, ..] = *p;
    let write = cmd == 7;
    let v = &mut p[3..5];
    let byte = |field: &mut u8, v: &mut [u8]| if write { *field = a } else { v[0] = *field };
    let flag = |field: &mut bool, v: &mut [u8]| {
        if write {
            *field = a != 0
        } else {
            v[0] = u8::from(*field)
        }
    };
    let color = |field: &mut [u8; 3], v: &mut [u8]| {
        if write {
            field[..2].copy_from_slice(v)
        } else {
            v.copy_from_slice(&field[..2])
        }
    };
    let light = &mut lights.light;
    if channel == 3 {
        match id {
            1 => byte(&mut light.hsv[2], v),
            2 if !write => {
                v[0] = if light.zone == 3 {
                    0
                } else {
                    *EFFECTS.get(usize::from(light.effect))?
                }
            }
            2 if a == 0 => light.zone = 3,
            2 => {
                light.effect = EFFECTS.iter().position(|&n| n == a)? as u8;
                if light.zone == 3 {
                    light.zone = 0;
                }
            }
            3 => byte(&mut light.speed, v),
            4 => color(&mut light.hsv, v),
            _ => return None,
        }
        return Some(());
    }
    if channel != 0 {
        return None;
    }
    if let Some(i) = crate::generated::GROUPS.iter().position(|&n| n == id) {
        let bit = 1 << i;
        if write {
            s.groups = (s.groups & !bit) | if a == 0 { 0 } else { bit };
        } else {
            v[0] = u8::from(s.groups & bit != 0);
        }
        return Some(());
    }
    match id {
        1 if !write || a <= 3 => byte(&mut light.zone, v),
        2 if !write => v[0] = u8::from(light.scroll.is_some()),
        2 if a == 0 => {
            if let Some(hsv) = light.scroll.take() {
                lights.scroll_hsv = hsv;
            }
        }
        2 => {
            light.scroll.get_or_insert(lights.scroll_hsv);
        }
        3 | 4 => {
            let hsv = light.scroll.as_mut().unwrap_or(&mut lights.scroll_hsv);
            if id == 3 {
                color(hsv, v)
            } else {
                byte(&mut hsv[2], v)
            }
        }
        6 => flag(&mut s.altgr_enabled, v),
        7 | 59 => {
            let (time, min) = if id == 7 {
                (&mut s.dance_ms, 10)
            } else {
                (&mut s.hold_ms, 5)
            };
            if !write {
                v[0] = (*time / 10) as u8;
            } else if (min..=100).contains(&a) {
                *time = u32::from(a) * 10;
            } else {
                return None;
            }
        }
        11 => flag(&mut s.plain_ralt, v),
        12 => flag(&mut s.altgr_extra, v),
        13 if !write || a <= 4 => byte(&mut light.under, v),
        14 => color(&mut light.under_hsv, v),
        15 => byte(&mut light.under_hsv[2], v),
        16 if write => lights.painting_since = (a != 0).then_some(now),
        16 => v[0] = u8::from(lights.painting_since.is_some()),
        17 if !write || a <= 15 => byte(&mut lights.brush, v),
        19 => flag(&mut light.show_paint, v),
        20 if !write => v[0] = 0,
        20 if a == 1 => lights.paint.fill(0),
        20 if a == 2 => lights.paint.fill(lights.brush),
        21..=35 => color(&mut lights.palette[usize::from(id - 21)], v),
        36..=50 => byte(&mut lights.palette[usize::from(id - 36)][2], v),
        51..=58 => {
            let pair = &mut s.tap_hold[usize::from((id - 51) % 4)];
            let code = if id < 55 { &mut pair.0 } else { &mut pair.1 };
            if !write {
                v.copy_from_slice(&code.to_be_bytes());
            } else {
                let raw = u16::from_be_bytes([a, b]);
                // Tap/Hold generates HID reports. Layer and keyboard
                // actions would have no effect when sent as reports.
                if raw != 0 && (raw > 0x1fff || !matches!(b,4..=0xa4|0xa8..=0xae|0xe0..=0xe7)) {
                    return None;
                }
                *code = raw;
            }
        }
        60 if !write => v[0] = lights.target as u8,
        60 => {
            lights.target = *([
                ScrollTarget::KeyOrBars,
                ScrollTarget::Bars,
                ScrollTarget::Both,
            ]
            .get(usize::from(a))?)
        }
        _ => return None,
    }
    Some(())
}

const LAYERS: [u8; 4] = [0, 2, 3, 4];
const CELLS: usize = COLS * ROWS;

fn wire<const DASH: bool>(code: u16) -> Option<u16> {
    Some(match code {
        0x5221 => 0x7e01,
        0x7e07 | 0x7e09..=0x7e0d => code - 7,
        0x7820..=0x782a if DASH => code + 0x22,
        0x5200..=0x521f | 0x5220..=0x523f | 0x5260..=0x527f => {
            (code & !31) | LAYERS.iter().position(|&i| i == (code & 31) as u8)? as u16
        }
        0x7e00..=0x7eff => return None,
        _ => code,
    })
}

fn engine<const DASH: bool>(code: u16) -> Option<u16> {
    let code = match code {
        0x7e01 => 0x5221,
        0x7e00..=0x7e06 => code + 7,
        0x7842..=0x784c if DASH => code - 0x22,
        0x5200..=0x521f | 0x5220..=0x523f | 0x5260..=0x527f => {
            (code & !31) | u16::from(*LAYERS.get((code & 31) as usize)?)
        }
        0x7e07..=0x7eff => return None,
        _ => code,
    };
    Some(code)
}

/// Handle one VIA keymap or encoder packet using the original definition.
pub fn handle<B: Board<3>, const DASH: bool>(kbd: &mut Keyboard<B, DASH>, p: &mut [u8; 32]) {
    if dispatch(kbd, p).is_none() {
        p[0] = 0xff;
    }
}

fn dispatch<B: Board<3>, const DASH: bool>(
    kbd: &mut Keyboard<B, DASH>,
    p: &mut [u8; 32],
) -> Option<()> {
    match p[0] {
        0x11 => p[1] = LAYERS.len() as u8,
        4 | 5 | 0x14 | 0x15 => {
            let mut q = *p;
            q[1] = *LAYERS.get(usize::from(p[1]))?;
            if p[0] == 5 {
                q[4..6].copy_from_slice(
                    &engine::<DASH>(u16::from_be_bytes([p[4], p[5]]))?.to_be_bytes(),
                );
            }
            kbd.via(&mut q);
            if q[0] == 0xff {
                return None;
            }
            match p[0] {
                4 => p[4..6].copy_from_slice(
                    &wire::<DASH>(u16::from_be_bytes([q[4], q[5]]))?.to_be_bytes(),
                ),
                0x14 => p[4..6].copy_from_slice(&q[4..6]),
                _ => {}
            }
        }
        0x12 | 0x13 => {
            let read = p[0] == 0x12;
            let start = usize::from(u16::from_be_bytes([p[1], p[2]]));
            let size = usize::from(p[3]);
            let end = start + size;
            if size > 28 || end > LAYERS.len() * CELLS * 2 {
                return None;
            }
            // Unaligned writes can touch 15 words. Validate them all before
            // changing anything, even when crossing from Base to Fn.
            let mut pending = [0u16; 15];
            let cells = start / 2..end.div_ceil(2);
            let request = |i: usize| {
                let mut q = [0u8; 32];
                q[..4].copy_from_slice(&[
                    4,
                    LAYERS[i / CELLS],
                    ((i % CELLS) / COLS) as u8,
                    (i % COLS) as u8,
                ]);
                q
            };
            for (i, dest) in cells.clone().zip(&mut pending) {
                let mut q = request(i);
                kbd.via(&mut q);
                if q[0] == 0xff {
                    return None;
                }
                let mut bytes = wire::<DASH>(u16::from_be_bytes([q[4], q[5]]))?.to_be_bytes();
                for (j, byte) in bytes.iter_mut().enumerate() {
                    let at = i * 2 + j;
                    if (start..end).contains(&at) {
                        let data = &mut p[4 + (at - start)];
                        if read {
                            *data = *byte;
                        } else {
                            *byte = *data;
                        }
                    }
                }
                if p[0] == 0x13 {
                    *dest = engine::<DASH>(u16::from_be_bytes(bytes))?;
                    if !gmmk_pro::runtime::valid_key::<Personal<B, DASH>, 5>(*dest) {
                        return None;
                    }
                }
            }
            if p[0] == 0x13 {
                for (i, word) in cells.zip(pending) {
                    let mut q = request(i);
                    q[0] = 5;
                    q[4..6].copy_from_slice(&word.to_be_bytes());
                    kbd.via(&mut q);
                    if q[0] == 0xff {
                        return None;
                    }
                }
            }
        }
        _ => kbd.via(p),
    }
    Some(())
}
