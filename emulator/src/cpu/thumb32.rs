//! The 32-bit instructions.
use super::{Cpu, Fault, LR, PC, SP, shift};

/// ThumbExpandImm with its carry out. `None` for the unpredictable forms.
fn expand(imm12: u32, carry: bool) -> Option<(u32, bool)> {
    let byte = imm12 & 255;
    if imm12 >> 10 != 0 {
        let result = (byte | 128).rotate_right(imm12 >> 7);
        return Some((result, result >> 31 != 0));
    }
    let kind = imm12 >> 8;
    if kind != 0 && byte == 0 {
        return None;
    }
    Some((
        byte * [1, 0x0001_0001, 0x0100_0100, 0x0101_0101][kind as usize],
        carry,
    ))
}

impl<D> Cpu<D> {
    pub(super) fn wide(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        match a >> 9 & 0x3f {
            0x34 if a & 1 << 6 == 0 => self.multiple(first, second),
            0x34 => self.dual_or_exclusive(first, second),
            // Shifted register
            0x35 if b & 1 << 15 == 0 => {
                let by = b >> 10 & 0x1c | b >> 6 & 3;
                let value = self.r((b & 15) as usize);
                let carry = self.state.flags.c;
                let (value, carry) = match (b >> 4 & 3, by) {
                    // RRX
                    (3, 0) => (value >> 1 | u32::from(carry) << 31, value & 1 != 0),
                    (1 | 2, 0) => shift(value, b >> 4 & 3, 32, carry),
                    (kind, by) => shift(value, kind, by, carry),
                };
                if a >> 5 & 15 == 6 {
                    // PKHBT, PKHTB. The shift is LSL or ASR.
                    if a & 1 << 4 != 0 || b & 1 << 4 != 0 || b >> 8 & 15 == 15 || a & 15 == 15 {
                        return self.bad(first, second);
                    }
                    let other = self.r((a & 15) as usize);
                    let result = if b & 1 << 5 == 0 {
                        other & 0xffff | value & 0xffff_0000
                    } else {
                        other & 0xffff_0000 | value & 0xffff
                    };
                    self.set((b >> 8 & 15) as usize, result);
                    return Ok(());
                }
                self.operate(first, second, value, carry)
            }
            // Branches and control
            0x38..=0x3b if b & 1 << 15 != 0 => self.branch_or_control(first, second),
            // Modified immediate
            0x38 | 0x3a => {
                let imm12 = a << 1 & 0x800 | b >> 4 & 0x700 | b & 255;
                match expand(imm12, self.state.flags.c) {
                    Some((value, carry)) => self.operate(first, second, value, carry),
                    None => self.bad(first, second),
                }
            }
            0x39 | 0x3b => self.plain_immediate(first, second),
            0x3c => self.single(first, second),
            0x3d => self.register_or_multiply(first, second),
            _ => self.bad(first, second),
        }
    }

    /// The data processing common to both kinds of second operand.
    fn operate(&mut self, first: u16, second: u16, value: u32, carry: bool) -> Result<(), Fault> {
        let (op, flags) = (first >> 5 & 15, first >> 4 & 1 != 0);
        let (n, d) = (usize::from(first & 15), usize::from(second >> 8 & 15));
        let test = d == PC;
        if test && !(flags && matches!(op, 0 | 4 | 8 | 13)) {
            return self.bad(first, second);
        }
        let a = self.r(n);
        let borrow = self.state.flags.c;
        let logical = match op {
            0 => a & value,
            1 => a & !value,
            2 if n == PC => value,
            2 => a | value,
            3 if n == PC => !value,
            3 => a | !value,
            4 => a ^ value,
            _ => {
                let result = match op {
                    8 => self.add(a, value, false, flags),
                    10 => self.add(a, value, borrow, flags),
                    11 => self.add(a, !value, borrow, flags),
                    13 => self.add(a, !value, true, flags),
                    14 => self.add(!a, value, true, flags),
                    _ => return self.bad(first, second),
                };
                if !test {
                    self.set(d, result);
                }
                return Ok(());
            }
        };
        if test {
            self.set_nz(logical);
            self.state.flags.c = carry;
        } else {
            self.logical(d, logical, carry, flags);
        }
        Ok(())
    }

    fn plain_immediate(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        let (n, d) = ((a & 15) as usize, (b >> 8 & 15) as usize);
        let imm12 = a << 1 & 0x800 | b >> 4 & 0x700 | b & 255;
        let imm16 = (a & 15) << 12 | imm12;
        // Bit field position and the width minus one, or the last bit.
        let (lsb, last) = (b >> 10 & 0x1c | b >> 6 & 3, b & 31);
        // The bit field and saturating forms have two bits that must be zero.
        let field = a & 1 << 8 != 0;
        if d == PC || field && (a & 1 << 10 != 0 || b & 1 << 5 != 0) {
            return self.bad(first, second);
        }
        let base = if n == PC { self.r(PC) & !3 } else { self.r(n) };
        let result = match a >> 4 & 31 {
            0 => base.wrapping_add(imm12),
            10 => base.wrapping_sub(imm12),
            4 => imm16,
            12 => self.r(d) & 0xffff | imm16 << 16,
            // SBFX, UBFX
            kind @ (20 | 28) if lsb + last < 32 => {
                let top = self.r(n) << (31 - lsb - last);
                if kind == 20 {
                    ((top as i32) >> (31 - last)) as u32
                } else {
                    top >> (31 - last)
                }
            }
            // BFI, BFC
            22 if last >= lsb => {
                let mask = (u32::MAX >> (31 - (last - lsb))) << lsb;
                let from = if n == PC { 0 } else { self.r(n) << lsb };
                self.r(d) & !mask | from & mask
            }
            16 | 18 | 24 | 26 => return self.saturate(first, second),
            _ => return self.bad(first, second),
        };
        self.set(d, result);
        Ok(())
    }

    fn branch_or_control(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        let sign = a >> 10 & 1;
        if b & 1 << 12 != 0 {
            // B.W, BL. J1 and J2 are inverted unless the sign is set.
            let i1 = b >> 13 & 1 ^ sign ^ 1;
            let i2 = b >> 11 & 1 ^ sign ^ 1;
            let offset = sign << 24 | i1 << 23 | i2 << 22 | (a & 0x3ff) << 12 | (b & 0x7ff) << 1;
            let target = self
                .r(PC)
                .wrapping_add((((offset << 7) as i32) >> 7) as u32);
            if b & 1 << 14 != 0 {
                self.set(LR, self.state.r[PC] | 1);
            }
            self.branch(target);
            return Ok(());
        }
        if b & 1 << 14 != 0 {
            return self.bad(first, second); // BLX to ARM code
        }
        let code = a >> 6 & 15;
        if code < 14 {
            let offset = sign << 20
                | (b >> 11 & 1) << 19
                | (b >> 13 & 1) << 18
                | (a & 0x3f) << 12
                | (b & 0x7ff) << 1;
            if self.condition(code) {
                self.branch(
                    self.r(PC)
                        .wrapping_add((((offset << 11) as i32) >> 11) as u32),
                );
            }
            return Ok(());
        }
        let d = (b >> 8 & 15) as usize;
        match a >> 4 & 0x7f {
            0x38 => self.write_special(first, second),
            0x3a if matches!(b & 255, 0 | 1 | 4) => Ok(()), // NOP, YIELD, SEV
            // CLREX, DSB, DMB, ISB
            0x3b if matches!(b >> 4 & 15, 2 | 4..=6) => {
                if b >> 4 & 15 == 2 {
                    self.state.exclusive = false;
                }
                Ok(())
            }
            0x3e if a & 15 == 15 && d != PC && d != SP => {
                let state = &self.state;
                let f = state.flags;
                let value = match b & 255 {
                    0..=3 => {
                        [f.n, f.z, f.c, f.v, f.q]
                            .into_iter()
                            .fold(0, |word, bit| word << 1 | u32::from(bit))
                            << 27
                            | u32::from(f.ge) << 16
                    }
                    // IPSR and EPSR read as zero in Thread mode.
                    5..=7 | 20 => 0,
                    8 => state.r[SP],
                    16 => state.primask.into(),
                    17 | 18 => state.basepri.into(),
                    19 => state.faultmask.into(),
                    _ => return self.bad(first, second),
                };
                self.set(d, value);
                Ok(())
            }
            _ => self.bad(first, second),
        }
    }

    /// MSR
    fn write_special(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let value = self.r(usize::from(first & 15));
        let state = &mut self.state;
        match second & 255 {
            0..=3 => {
                if second & 1 << 11 != 0 {
                    state.flags.n = value >> 31 != 0;
                    state.flags.z = value >> 30 & 1 != 0;
                    state.flags.c = value >> 29 & 1 != 0;
                    state.flags.v = value >> 28 & 1 != 0;
                    state.flags.q = value >> 27 & 1 != 0;
                }
                if second & 1 << 10 != 0 {
                    state.flags.ge = (value >> 16 & 15) as u8;
                }
            }
            8 => state.r[SP] = value & !3,
            16 => state.primask = value & 1 != 0,
            17 => state.basepri = value as u8,
            18 => {
                let new = value as u8;
                if new != 0 && (state.basepri == 0 || new < state.basepri) {
                    state.basepri = new;
                }
            }
            19 => state.faultmask = value & 1 != 0,
            // Only the privileged main stack is modeled.
            20 if value == 0 => {}
            _ => return self.bad(first, second),
        }
        Ok(())
    }

    /// LDM and STM
    fn multiple(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (n, list) = (usize::from(first & 15), u32::from(second));
        let writeback = first & 1 << 5 != 0;
        let load = first & 1 << 4 != 0;
        let before = match first >> 7 & 3 {
            1 => false,
            2 => true,
            _ => return self.bad(first, second),
        };
        let invalid = 1 << SP | if load { 0 } else { 1 << PC };
        if n == PC
            || list & invalid != 0
            || list.count_ones() < 2
            || list >> n & 1 != 0 && writeback
        {
            return self.bad(first, second);
        }
        if load {
            self.load_multiple(n, list, before, writeback)
        } else {
            self.store_multiple(n, list, before, writeback)
        }
    }

    /// LDRD, STRD, the exclusives and the table branches
    fn dual_or_exclusive(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        let load = a & 1 << 4 != 0;
        let (n, t, t2) = (
            (a & 15) as usize,
            (b >> 12) as usize,
            (b >> 8 & 15) as usize,
        );
        let offset = (b & 255) * 4;
        if a & (1 << 8 | 1 << 5) != 0 {
            let base = if n == PC { self.r(PC) & !3 } else { self.r(n) };
            let moved = if a & 1 << 7 != 0 {
                base.wrapping_add(offset)
            } else {
                base.wrapping_sub(offset)
            };
            let address = if a & 1 << 8 != 0 { moved } else { base };
            let writeback = a & 1 << 5 != 0;
            if t == PC || t2 == PC || writeback && (n == PC || n == t || n == t2) {
                return self.bad(first, second);
            }
            self.aligned(address, 4)?;
            if load {
                let low = self.load(address, 4)?;
                let high = self.load(address.wrapping_add(4), 4)?;
                self.set(t, low);
                self.set(t2, high);
            } else {
                self.store(address, 4, self.r(t))?;
                self.store(address.wrapping_add(4), 4, self.r(t2))?;
            }
            if writeback {
                self.set(n, moved);
            }
            return Ok(());
        }
        let form = b >> 4 & 15;
        if a & 1 << 7 != 0 && load && form < 2 && b >> 8 == 0xf0 {
            // TBB, TBH
            let index = self.r((b & 15) as usize);
            let half = if form == 0 {
                self.load(self.r(n).wrapping_add(index), 1)?
            } else {
                self.load(self.r(n).wrapping_add(index << 1), 2)?
            };
            self.branch(self.r(PC).wrapping_add(half * 2));
            return Ok(());
        }
        // LDREX and STREX have an offset. The byte and halfword forms keep
        // the status register of a store in the low bits instead.
        let (size, address, status) = if a & 1 << 7 == 0 {
            (4, self.r(n).wrapping_add(offset), t2)
        } else {
            match form {
                4 => (1, self.r(n), (b & 15) as usize),
                5 => (2, self.r(n), (b & 15) as usize),
                _ => return self.bad(first, second),
            }
        };
        // The fields that a form does not use are all ones.
        let unused = match (load, size) {
            (true, 4) => t2 == PC,
            (true, _) => t2 == PC && b & 15 == 15,
            (false, 4) => true,
            (false, _) => t2 == PC,
        };
        if !unused || n == PC || t == PC || !load && (status == PC || status == n || status == t) {
            return self.bad(first, second);
        }
        self.aligned(address, size)?;
        if load {
            let value = self.load(address, size)?;
            self.set(t, value);
            self.state.exclusive = true;
        } else {
            let open = std::mem::take(&mut self.state.exclusive);
            if open {
                self.store(address, size, self.r(t))?;
            }
            self.set(status, u32::from(!open));
        }
        Ok(())
    }

    /// Loads and stores of one register
    fn single(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        let (n, t) = ((a & 15) as usize, (b >> 12) as usize);
        let load = a & 1 << 4 != 0;
        let signed = a & 1 << 8 != 0;
        let size = match a >> 5 & 3 {
            0 => 1,
            1 => 2,
            2 if !signed => 4,
            _ => return self.bad(first, second),
        };
        if signed && !load {
            return self.bad(first, second);
        }
        let base = self.r(n);
        let mut writeback = None;
        let address = if load && n == PC {
            let imm = b & 0xfff;
            if a & 1 << 7 != 0 {
                (base & !3).wrapping_add(imm)
            } else {
                (base & !3).wrapping_sub(imm)
            }
        } else if n == PC {
            return self.bad(first, second);
        } else if a & 1 << 7 != 0 {
            base.wrapping_add(b & 0xfff)
        } else if b & 1 << 11 != 0 {
            let (index, up, write) = (b & 1 << 10 != 0, b & 1 << 9 != 0, b & 1 << 8 != 0);
            if !index && !write {
                return self.bad(first, second);
            }
            let moved = if up {
                base.wrapping_add(b & 255)
            } else {
                base.wrapping_sub(b & 255)
            };
            // P, U and no W is the unprivileged form, the same access here.
            if write {
                if n == t {
                    return self.bad(first, second);
                }
                writeback = Some(moved);
            }
            if index { moved } else { base }
        } else if b >> 6 & 31 == 0 {
            base.wrapping_add(self.r((b & 15) as usize) << (b >> 4 & 3))
        } else {
            return self.bad(first, second);
        };
        if !load {
            if t == PC {
                return self.bad(first, second);
            }
            self.store(address, size, self.r(t))?;
        } else if t == PC && size != 4 {
            // PLD and PLI have no effect. The rest is unpredictable.
            if size == 2 || writeback.is_some() {
                return self.bad(first, second);
            }
        } else {
            let value = self.load(address, size)?;
            let value = match (signed, size) {
                (true, 1) => value as i8 as u32,
                (true, _) => value as i16 as u32,
                _ => value,
            };
            if let Some(moved) = writeback {
                self.set(n, moved);
            }
            return self.set_loaded(t, value);
        }
        if let Some(moved) = writeback {
            self.set(n, moved);
        }
        Ok(())
    }

    fn register_or_multiply(&mut self, first: u16, second: u16) -> Result<(), Fault> {
        let (a, b) = (u32::from(first), u32::from(second));
        let (n, d, m) = ((a & 15) as usize, (b >> 8 & 15) as usize, (b & 15) as usize);
        if m == PC || d == PC {
            return self.bad(first, second);
        }
        let form = b >> 4 & 15;
        if a & 1 << 8 != 0 {
            return if a & 1 << 7 == 0 {
                self.multiply(first, second)
            } else {
                self.long(first, second)
            };
        }
        if b >> 12 != 15 {
            return self.bad(first, second);
        }
        match (a >> 4 & 15, form) {
            // LSL, LSR, ASR, ROR (register)
            (kind @ 0..=7, 0) => {
                let by = self.r(m) & 255;
                let (result, carry) = shift(self.r(n), kind >> 1, by, self.state.flags.c);
                self.logical(d, result, carry, kind & 1 != 0);
                Ok(())
            }
            (kind @ 0..=5, 8..=11) => {
                let value = self.r(m).rotate_right(8 * (form & 3));
                let halves = |low: u32, high: u32| low & 0xffff | high << 16;
                let result = match kind {
                    0 => value as i16 as u32,
                    1 => value & 0xffff,
                    2 => halves(value as i8 as u32, (value >> 16) as i8 as u32),
                    3 => value & 0x00ff_00ff,
                    4 => value as i8 as u32,
                    _ => value & 0xff,
                };
                let base = if n == PC { 0 } else { self.r(n) };
                let result = if matches!(kind, 2 | 3) {
                    halves(
                        base.wrapping_add(result),
                        (base >> 16).wrapping_add(result >> 16),
                    )
                } else {
                    base.wrapping_add(result)
                };
                self.set(d, result);
                Ok(())
            }
            (8..=15, 0..=7) if n != PC => self.parallel(first, second),
            (9, 8..=11) if n == m => {
                let value = self.r(m);
                let result = match form {
                    8 => value.swap_bytes(),
                    9 => value.swap_bytes().rotate_left(16),
                    10 => value.reverse_bits(),
                    _ => (value as u16).swap_bytes() as i16 as u32,
                };
                self.set(d, result);
                Ok(())
            }
            (11, 8) if n == m => {
                self.set(d, self.r(m).leading_zeros());
                Ok(())
            }
            (8, 8..=11) if n != PC => self.saturating(first, second),
            (10, 8) if n != PC => self.select(first, second),
            _ => self.bad(first, second),
        }
    }
}
