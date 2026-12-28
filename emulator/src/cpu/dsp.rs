//! Multiplication, division and the DSP extension.
use super::{Cpu, Fault, PC};

fn half(value: u32, top: bool) -> i64 {
    i64::from(if top {
        (value >> 16) as i16
    } else {
        value as i16
    })
}

impl<D> Cpu<D> {
    /// An accumulation that sets Q when it overflows 32 signed bits.
    fn accumulate(&mut self, total: i64) -> u32 {
        self.state.flags.q |= i32::try_from(total).is_err();
        total as u32
    }

    /// The multiplications with a 32-bit result
    pub(super) fn multiply(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (n, m) = (
            self.r(usize::from(first & 15)),
            self.r(usize::from(second & 15)),
        );
        let (a, d) = (usize::from(second >> 12), usize::from(second >> 8 & 15));
        let (kind, form) = (first >> 4 & 7, second >> 4 & 15);
        if usize::from(first & 15) == PC {
            return self.bad(first, second);
        }
        let plus = if a == PC { 0 } else { self.r(a) };
        let signed = |value: u32| i64::from(value as i32);
        let (n_top, m_top) = (form & 2 != 0, form & 1 != 0);
        let result = match (kind, form) {
            (0, 0) => n.wrapping_mul(m).wrapping_add(plus),
            (0, 1) if a != PC => plus.wrapping_sub(n.wrapping_mul(m)),
            // SMLABB and its relatives, SMULBB
            (1, 0..=3) => self.accumulate(half(n, n_top) * half(m, m_top) + signed(plus)),
            // SMLAD, SMLSD. Bit zero swaps the halves of the second operand.
            (2 | 4, 0 | 1) => {
                let low = half(n, false) * half(m, m_top);
                let high = half(n, true) * half(m, !m_top);
                let sum = if kind == 2 { low + high } else { low - high };
                self.accumulate(sum + signed(plus))
            }
            // SMLAWB, SMLAWT
            (3, 0 | 1) => self.accumulate(((signed(n) * half(m, m_top)) >> 16) + signed(plus)),
            // SMMLA, SMMLS. Bit zero rounds.
            (5 | 6, 0 | 1) if kind == 5 || a != PC => {
                let product = signed(n) * signed(m);
                let base = signed(plus) << 32;
                let total = if kind == 5 {
                    base.wrapping_add(product)
                } else {
                    base.wrapping_sub(product)
                };
                (total.wrapping_add(i64::from(form) << 31) >> 32) as u32
            }
            // USAD8, USADA8
            (7, 0) => n
                .to_le_bytes()
                .into_iter()
                .zip(m.to_le_bytes())
                .fold(plus, |sum, (x, y)| sum.wrapping_add(x.abs_diff(y).into())),
            _ => return self.bad(first, second),
        };
        self.set(d, result);
        Ok(())
    }

    /// The multiplications with a 64-bit result, and division
    pub(super) fn long(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (n, m) = (
            self.r(usize::from(first & 15)),
            self.r(usize::from(second & 15)),
        );
        let (low, high) = (usize::from(second >> 12), usize::from(second >> 8 & 15));
        let (kind, form) = (first >> 4 & 7, second >> 4 & 15);
        if usize::from(first & 15) == PC {
            return self.bad(first, second);
        }
        if let (1 | 3, 15) = (kind, form) {
            if low != PC {
                return self.bad(first, second);
            }
            // Hardware gives zero unless CCR.DIV_0_TRP is set. Neither image
            // relies on that, so treat it as a mistake.
            if m == 0 {
                return Err(Fault::DivideByZero { pc: self.at });
            }
            let result = if kind == 1 {
                (n as i32).wrapping_div(m as i32) as u32
            } else {
                n / m
            };
            self.set(high, result);
            return Ok(());
        }
        if low == PC || low == high {
            return self.bad(first, second);
        }
        let signed = |value: u32| i64::from(value as i32);
        let old = u64::from(self.r(high)) << 32 | u64::from(self.r(low));
        let (n_top, m_top) = (form & 2 != 0, form & 1 != 0);
        let result = match (kind, form) {
            (0, 0) => (signed(n) * signed(m)) as u64,
            (2, 0) => u64::from(n) * u64::from(m),
            (4, 0) => old.wrapping_add((signed(n) * signed(m)) as u64),
            (6, 0) => old.wrapping_add(u64::from(n) * u64::from(m)),
            // UMAAL
            (6, 6) => {
                u64::from(n) * u64::from(m) + u64::from(self.r(low)) + u64::from(self.r(high))
            }
            // SMLALBB and its relatives
            (4, 8..=11) => old.wrapping_add((half(n, n_top) * half(m, m_top)) as u64),
            // SMLALD, SMLSLD
            (4 | 5, 12 | 13) => {
                let first = half(n, false) * half(m, m_top);
                let second = half(n, true) * half(m, !m_top);
                let sum = if kind == 4 {
                    first + second
                } else {
                    first - second
                };
                old.wrapping_add(sum as u64)
            }
            _ => return self.bad(first, second),
        };
        self.set(low, result as u32);
        self.set(high, (result >> 32) as u32);
        Ok(())
    }

    /// SSAT, USAT and their halfword forms
    pub(super) fn saturate(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let value = self.r(usize::from(first & 15));
        let by = u32::from(second >> 10 & 0x1c | second >> 6 & 3);
        let unsigned = first & 1 << 7 != 0;
        let right = first & 1 << 5 != 0;
        let bits = u32::from(second & 31);
        let (low, high) = if unsigned {
            (0, (1i64 << bits) - 1)
        } else {
            (-(1i64 << bits), (1i64 << bits) - 1)
        };
        if right && by == 0 && bits > 15 {
            return self.bad(first, second);
        }
        let mut clamp = |value: i64| {
            self.state.flags.q |= !(low..=high).contains(&value);
            value.clamp(low, high) as u32
        };
        let result = if right && by == 0 {
            clamp(half(value, false)) & 0xffff | clamp(half(value, true)) << 16
        } else if right {
            clamp(i64::from(value as i32 >> by))
        } else {
            clamp(i64::from((value << by) as i32))
        };
        self.set(usize::from(second >> 8 & 15), result);
        Ok(())
    }

    /// QADD, QDADD, QSUB, QDSUB
    pub(super) fn saturating(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let n = i64::from(self.r(usize::from(first & 15)) as i32);
        let m = i64::from(self.r(usize::from(second & 15)) as i32);
        let clamp = |value: i64| value.clamp(i32::MIN.into(), i32::MAX.into());
        let doubled = if second & 1 << 4 != 0 { n * 2 } else { n };
        let term = clamp(doubled);
        let total = if second & 1 << 5 != 0 {
            m - term
        } else {
            m + term
        };
        self.state.flags.q |= term != doubled || clamp(total) != total;
        self.set(usize::from(second >> 8 & 15), clamp(total) as u32);
        Ok(())
    }

    /// SEL
    pub(super) fn select(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let mask = (0..4)
            .filter(|i| self.state.flags.ge >> i & 1 != 0)
            .fold(0u32, |mask, i| mask | 0xff << (8 * i));
        let result =
            self.r(usize::from(first & 15)) & mask | self.r(usize::from(second & 15)) & !mask;
        self.set(usize::from(second >> 8 & 15), result);
        Ok(())
    }

    /// The parallel additions and subtractions on bytes and halfwords
    pub(super) fn parallel(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (n, m) = (
            self.r(usize::from(first & 15)),
            self.r(usize::from(second & 15)),
        );
        let unsigned = second & 1 << 6 != 0;
        let lane = |word: u32, at: u32, width: u32| {
            let top = word << (32 - width - at);
            if unsigned {
                i64::from(top >> (32 - width))
            } else {
                i64::from(top as i32 >> (32 - width))
            }
        };
        // Each lane is an addition or subtraction of two source lanes.
        let (width, lanes): (u32, &[(u32, u32, bool)]) = match first >> 4 & 7 {
            0 => (
                8,
                &[(0, 0, true), (8, 8, true), (16, 16, true), (24, 24, true)],
            ),
            4 => (
                8,
                &[
                    (0, 0, false),
                    (8, 8, false),
                    (16, 16, false),
                    (24, 24, false),
                ],
            ),
            1 => (16, &[(0, 0, true), (16, 16, true)]),
            5 => (16, &[(0, 0, false), (16, 16, false)]),
            2 => (16, &[(0, 16, false), (16, 0, true)]), // ASX
            6 => (16, &[(0, 16, true), (16, 0, false)]), // SAX
            _ => return self.bad(first, second),
        };
        let (mut result, mut ge) = (0, 0);
        for &(at, other, plus) in lanes {
            let (x, y) = (lane(n, at, width), lane(m, other, width));
            let value = if plus { x + y } else { x - y };
            let value = match second >> 4 & 3 {
                0 => {
                    // An unsigned sum sets GE on carry, the rest when the
                    // result is not negative.
                    let limit = if unsigned && plus { 1 << width } else { 0 };
                    if value >= limit {
                        ge |= (if width == 8 { 1 } else { 3 }) << (at / 8);
                    }
                    value
                }
                1 if unsigned => value.clamp(0, (1 << width) - 1),
                1 => value.clamp(-1 << (width - 1), (1 << (width - 1)) - 1),
                2 => value >> 1,
                _ => return self.bad(first, second),
            };
            result |= (value as u32 & (u32::MAX >> (32 - width))) << at;
        }
        if second >> 4 & 3 == 0 {
            self.state.flags.ge = ge;
        }
        self.set(usize::from(second >> 8 & 15), result);
        Ok(())
    }
}
