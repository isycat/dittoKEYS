#![no_std]

#[derive(Debug, Clone, Copy)]
pub struct Key {
    pub id: &'static str,
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Optional second rectangle (relative x, relative y, width, height), in key units.
    pub secondary: Option<[f32; 4]>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    pub name: &'static str,
    pub parent: usize,
    pub fallback_mods: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    pub code: u16,
    pub name: &'static str,
    pub shift: Option<&'static str>,
}
impl Binding {
    pub const TRANSPARENT: Self = Self {
        code: 1,
        name: "Transparent",
        shift: None,
    };
    pub const NONE: Self = Self {
        code: 0,
        name: "None",
        shift: None,
    };
    pub fn text(self, shift: bool) -> Option<&'static str> {
        if self.shift.is_some() {
            Some(if shift {
                self.shift.unwrap_or(self.name)
            } else {
                self.name
            })
        } else {
            None
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub binding: Binding,
    pub mods: u8,
    pub source: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keymap<const L: usize, const N: usize> {
    pub layers: [Layer; L],
    pub keys: [[Binding; N]; L],
}
impl<const L: usize, const N: usize> Keymap<L, N> {
    pub fn resolve(&self, mut layer: usize, key: usize) -> Option<Resolved> {
        let mut mods = 0;
        for _ in 0..L {
            let info = self.layers.get(layer)?;
            let binding = *self.keys[layer].get(key)?;
            if binding.code & 0xff != 1 || binding.code > 0x1fff {
                return Some(Resolved {
                    binding,
                    mods,
                    source: layer,
                });
            }
            let m = (binding.code >> 8) as u8;
            mods |= info.fallback_mods | if m & 16 != 0 { (m & 15) << 4 } else { m };
            if layer == 0 {
                return Some(Resolved {
                    binding: Binding::NONE,
                    mods: 0,
                    source: 0,
                });
            }
            layer = info.parent;
        }
        None
    }
    pub fn set_parent(&mut self, layer: usize, parent: usize) -> bool {
        if layer == 0 || layer >= L {
            return false;
        }
        let mut id = parent;
        for _ in 0..L {
            if id == layer || id >= L {
                return false;
            }
            if id == 0 {
                self.layers[layer].parent = parent;
                return true;
            }
            id = self.layers[id].parent;
        }
        false
    }
}

pub mod engine;
pub mod lighting;
pub mod macros;
pub mod typing;
#[cfg(feature = "via")]
pub mod via;
