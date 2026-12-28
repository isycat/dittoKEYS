//! Personal GMMK Pro keymap, shared across both revisions and both plates.
#![no_std]
#![forbid(unsafe_code)]

// Physical board names and USB releases belong to the revision wrapper.
#[allow(
    dead_code,
    clippy::large_const_arrays,
    reason = "Board requires generated keymaps as associated constants"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/map.rs"));
    include!(concat!(env!("OUT_DIR"), "/settings.rs"));
}

pub use generated::{
    COLS, DEFAULT, ENCODER, KEYS, Map, ORIGINAL, PID, ROWS, SETTINGS, TIMING, VID,
};

use gmmk_pro::Board;
pub mod lighting;
mod session;
pub use session::Session;
#[cfg(feature = "via")]
pub mod via;

/// Keep the physical plate and revision selected by the board crate.
/// EM_DASH selects the newer bindings, without changing the MCU or pins.
#[derive(Clone, Copy)]
pub struct Personal<B, const EM_DASH: bool = false>(core::marker::PhantomData<B>);

impl<B: Board<3>, const EM_DASH: bool> Board<5> for Personal<B, EM_DASH> {
    const DEFAULT: Map = if EM_DASH { DEFAULT } else { ORIGINAL };
    const ENCODER: [[u16; 2]; 5] = ENCODER;
    const KEYS: &'static [keyboard_core::Key] = B::KEYS;
    const REVISION: u8 = B::REVISION;

    fn valid_action(code: u16) -> bool {
        matches!(code, 0x7013 | 0x7820..=0x782a | 0x7e07 | 0x7e09..=0x7e0d)
            || Self::DEFAULT.keys[1]
                .iter()
                .any(|b| b.shift.is_some() && b.code == code)
    }
}

pub type Keyboard<B, const EM_DASH: bool = false> =
    gmmk_pro::runtime::Keyboard<Personal<B, EM_DASH>, 5>;

// Return directly into the session's keyboard field. Inlining the nested
// constructor created a second report queue on the WB32's small stack.
#[inline(never)]
pub fn keyboard<B: Board<3>, const EM_DASH: bool>() -> Keyboard<B, EM_DASH> {
    Keyboard::new(SETTINGS, TIMING.key_ms)
}

/// Resolve the input engine's text slot against the compiled AltGr presets.
pub fn text(slot: usize, shifted: bool) -> Option<&'static str> {
    if slot >= 16 {
        return None;
    }
    DEFAULT.keys[1]
        .iter()
        .find(|binding| binding.code == 0x7e10 + slot as u16)?
        .text(shifted)
}
