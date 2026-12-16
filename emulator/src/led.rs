//! IS31FL3733 page selection, outputs, PWM writes and global current.
#[derive(Default)]
pub(super) struct Bus {
    chips: [Chip; 2],
    which: usize,
    register: Option<u8>,
}
#[derive(Default, Debug)]
struct Chip {
    unlocked: bool,
    page: u8,
    enabled: [u8; 24],
    lit: [u8; 24],
    peak: u8,
    history: Vec<(u64, u8)>,
    mode: u8,
    pages: usize,
    rejected: usize,
}
impl Bus {
    pub(super) fn select(&mut self, addr: u8) {
        self.which = match addr {
            0xa0 => 0,
            0xbe => 1,
            _ => panic!("invalid LED address {addr:02x}"),
        };
        self.register = None;
    }
    pub(super) fn current(&self) -> impl Iterator<Item = &[(u64, u8)]> {
        self.chips.iter().map(|c| c.history.as_slice())
    }
    pub(super) fn write(&mut self, value: u8, us: u64) {
        let Some(reg) = self.register else {
            self.register = Some(value);
            return;
        };
        let chip = &mut self.chips[self.which];
        self.register = Some(reg.wrapping_add(1));
        match (chip.page, reg) {
            (_, 0xfe) => chip.unlocked = value == 0xc5,
            (_, 0xfd) => {
                if chip.unlocked && value <= 3 {
                    chip.page = value;
                } else {
                    chip.rejected += 1;
                }
                chip.unlocked = false;
            }
            (0, 0..24) => chip.enabled[reg as usize] = value,
            (1, 0..192) => {
                if value != 0 {
                    chip.lit[usize::from(reg) / 8] |= 1 << (reg % 8);
                }
                if reg == 191 {
                    chip.pages += 1;
                }
            }
            (3, 0) => chip.mode = value,
            (3, 1) => {
                if chip.history.last().is_none_or(|&(_, v)| v != value) {
                    chip.history.push((us, value));
                }
                chip.peak = chip.peak.max(value);
            }
            _ => {}
        }
    }
    pub(super) fn verify(&self) {
        // Page 0 captured on v12. Every group of three SW lines drives
        // the same columns, one line per RGB component.
        let expected = [
            [0xfeb7, 0xffff, 0xffff, 0xfbff],
            [0x7fff, 0x7fff, 0x7bff, 0x7fff],
        ];
        // A profile may light only Esc, leaving the other driver completely dark.
        // Require PWM pages on both and actual output somewhere on the board.
        assert!(
            self.chips.iter().any(|c| c.lit.iter().any(|&v| v != 0)),
            "no active PWM data"
        );
        for (i, c) in self.chips.iter().enumerate() {
            assert_eq!(c.rejected, 0, "locked LED page change");
            assert_eq!(c.mode, 1, "expected normal PWM mode");
            assert!((1..=165).contains(&c.peak), "invalid global current");
            assert!(c.pages > 1, "missing PWM data on chip {i}");
            for (row, &bytes) in c.enabled.as_chunks::<2>().0.iter().enumerate() {
                assert_eq!(
                    u16::from_le_bytes(bytes),
                    expected[i][row / 3],
                    "LED chip {i} SW{} differs from v12",
                    row + 1
                );
            }
            assert!(
                c.lit.iter().zip(c.enabled).all(|(&lit, on)| lit & !on == 0),
                "PWM addressed an unwired output"
            );
        }
        println!(
            "All 357 LED channels match v12. Peak global current registers {:?}",
            self.chips.each_ref().map(|c| c.peak)
        );
    }
}
