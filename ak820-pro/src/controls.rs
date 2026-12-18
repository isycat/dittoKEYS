//! Sampled AK820 Pro inputs. No GPIO access or assumptions about scan rate.
use crate::Mode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Panel {
    pub mode: Mode,
    pub platform: Platform,
    /// Drive B18 high for active charging. This is independent of the
    /// radio's last battery percentage, including while typing over USB.
    pub charging: bool,
}

impl Panel {
    /// Read all pulled-up contacts from a single port B sample. Supply
    /// debounced levels, with bit n set for a high voltage on Bn.
    pub fn from_port_b(levels: u32) -> Self {
        let low = |pin: u8| levels & (1u32 << pin) == 0;
        // The Bluetooth contact wins if both are asserted. An inactive
        // dongle contact must never cancel an active Bluetooth selection.
        let mode = if low(12) {
            Mode::Bluetooth
        } else if low(13) {
            Mode::Dongle
        } else {
            Mode::Usb
        };
        Self {
            mode,
            platform: if low(1) {
                Platform::Windows
            } else {
                Platform::Mac
            },
            charging: low(16) && !low(17),
        }
    }
}

/// Default consumer usage for the knob switch, matrix row 0, column 14.
pub const MUTE: u16 = 0xe2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Clockwise,
    Counterclockwise,
}

impl Turn {
    /// Default across both platforms and their Fn layers. A keymap can
    /// replace this usage before calling Radio::consumer_tap.
    pub fn default_usage(self) -> u16 {
        match self {
            Self::Clockwise => 0xe9,
            Self::Counterclockwise => 0xea,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Knob {
    a: bool,
    b: bool,
    edges: i8,
}

impl Knob {
    /// Initialize from the actual levels on B2 (A) and A10 (B).
    pub fn new(a: bool, b: bool) -> Self {
        Self { a, b, edges: 0 }
    }

    /// Supply each quadrature sample in pin order. The AK820 Pro uses
    /// two transitions per step. Reversed edges cancel contact bounce.
    pub fn sample(&mut self, a: bool, b: bool) -> Option<Turn> {
        if (a, b) == (self.a, self.b) {
            return None;
        }
        let missed_edge = a != self.a && b != self.b;
        let clockwise = self.a == b;
        (self.a, self.b) = (a, b);
        if missed_edge {
            self.edges = 0;
            return None;
        }
        self.edges += if clockwise { 1 } else { -1 };
        if self.edges.abs() < 2 {
            return None;
        }
        self.edges = 0;
        Some(if clockwise {
            Turn::Clockwise
        } else {
            Turn::Counterclockwise
        })
    }
}
