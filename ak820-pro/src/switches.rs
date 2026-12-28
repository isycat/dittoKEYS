use crate::{
    Dispatcher, Layers, Platform, QueueError, Report,
    board::{COLS, ROWS},
    scan::Rows,
};

const CELLS: usize = ROWS * COLS;
const SWEDISH: u16 = 0x7f14;

/// Keep the action from key-down for the entire press, including when Fn,
/// AltGr, Shift or the Windows/Mac switch changes before key-up.
pub struct Switches {
    down: Rows,
    codes: [u16; CELLS],
    mods: [u8; CELLS],
    pending: Option<Report>,
}

impl Default for Switches {
    fn default() -> Self {
        Self {
            down: [0; ROWS],
            codes: [0; CELLS],
            mods: [0; CELLS],
            pending: None,
        }
    }
}

impl Switches {
    fn state(&self) -> (Report, Layers) {
        let mut report = Report::default();
        let mut layers = Layers::default();
        for (&code, &mods) in self.codes.iter().zip(&self.mods) {
            report.mods |= mods;
            match code {
                SWEDISH => layers.swedish = true,
                0x5222 | 0x5224 => layers.function = true,
                _ => report.add(code),
            }
        }
        layers.shift = report.mods & 0x22 != 0;
        (report, layers)
    }

    /// Route debounced edges to the shared dispatcher. The caller handles
    /// board actions that are neither HID reports nor radio shortcuts.
    /// On queue pressure call again with the same snapshot before advancing.
    pub fn update(
        &mut self,
        keys: Rows,
        d: &mut Dispatcher,
        now: u32,
        mut action: impl FnMut(u16, bool),
    ) -> Result<(), QueueError> {
        if let Some(report) = self.pending {
            d.report(report)?;
            self.pending = None;
        }
        if self.down == keys {
            return Ok(());
        }
        let (base, function) = match d.panel().platform {
            Platform::Windows => (0, 2),
            Platform::Mac => (3, 4),
        };
        // Release old bindings, then resolve layer keys and modifiers before
        // ordinary keys pressed in the same scan.
        for phase in 0..3 {
            for (row, &bits) in keys.iter().enumerate() {
                let mut changed = self.down[row] ^ bits;
                while changed != 0 {
                    let col = changed.trailing_zeros() as usize;
                    changed &= changed - 1;
                    let down = bits & (1 << col) != 0;
                    let i = row * COLS + col;
                    let priority = matches!(
                        d.map.keys[base][i].code,
                        SWEDISH | 0x5222 | 0x5224 | 0xe0..=0xe7
                    );
                    if phase
                        != (if !down {
                            0
                        } else if priority {
                            1
                        } else {
                            2
                        })
                    {
                        continue;
                    }
                    let (_, layers) = self.state();
                    let consumed = d.shortcut(row as u8, col as u8, down, layers, now)?;
                    if down && !consumed {
                        let layer = if layers.function {
                            function
                        } else if layers.swedish {
                            1
                        } else {
                            base
                        };
                        if let Some(resolved) = d.map.resolve(layer, i) {
                            self.codes[i] = resolved.binding.code;
                            self.mods[i] = resolved.mods;
                        }
                    }
                    let code = self.codes[i];
                    if code > 0x1fff && !matches!(code, SWEDISH | 0x5222 | 0x5224) {
                        action(code, down);
                    }
                    if !down {
                        self.codes[i] = 0;
                        self.mods[i] = 0;
                    }
                    self.down[row] ^= 1 << col;
                    let (report, _) = self.state();
                    self.pending = Some(report);
                    d.report(report)?;
                    self.pending = None;
                }
            }
        }
        Ok(())
    }
}
