//! The 16-bit instructions.
use super::{Cpu, Fault, LR, PC, SP, shift};

impl<D> Cpu<D> {
    pub(super) fn narrow(&mut self, op16: u16, in_block: bool) -> Result<(), Fault> {
        let op = u32::from(op16);
        let low = |at: u32| (op >> at & 7) as usize;
        let (d, n, m) = (low(0), low(3), low(6));
        // Most of these set the flags only outside an IT block.
        let flags = !in_block;
        match op >> 11 {
            // LSL, LSR, ASR (immediate). A right shift by zero means 32.
            kind @ 0..=2 => {
                let by = match op >> 6 & 31 {
                    0 if kind != 0 => 32,
                    by => by,
                };
                let (result, carry) = shift(self.r(n), kind, by, self.state.flags.c);
                self.logical(d, result, carry, flags);
            }
            // ADD, SUB with a register or a 3-bit immediate
            3 => {
                let b = if op & 1 << 10 != 0 {
                    m as u32
                } else {
                    self.r(m)
                };
                let result = if op & 1 << 9 != 0 {
                    self.add(self.r(n), !b, true, flags)
                } else {
                    self.add(self.r(n), b, false, flags)
                };
                self.set(d, result);
            }
            kind @ 4..=7 => {
                let (d, imm) = (low(8), op & 255);
                match kind {
                    4 => self.logical(d, imm, self.state.flags.c, flags),
                    5 => {
                        self.add(self.r(d), !imm, true, true);
                    }
                    6 => {
                        let result = self.add(self.r(d), imm, false, flags);
                        self.set(d, result);
                    }
                    _ => {
                        let result = self.add(self.r(d), !imm, true, flags);
                        self.set(d, result);
                    }
                }
            }
            8 if op & 1 << 10 == 0 => self.data_processing(op, flags),
            8 => return self.high_registers(op16),
            // LDR (literal)
            9 => {
                let value = self.load((self.r(PC) & !3) + (op & 255) * 4, 4)?;
                self.set(low(8), value);
            }
            10 | 11 => {
                let address = self.r(n).wrapping_add(self.r(m));
                match op >> 9 & 7 {
                    0 => self.store(address, 4, self.r(d))?,
                    1 => self.store(address, 2, self.r(d))?,
                    2 => self.store(address, 1, self.r(d))?,
                    kind => {
                        let value = match kind {
                            3 => self.load(address, 1)? as i8 as u32,
                            4 => self.load(address, 4)?,
                            5 => self.load(address, 2)?,
                            6 => self.load(address, 1)?,
                            _ => self.load(address, 2)? as i16 as u32,
                        };
                        self.set(d, value);
                    }
                }
            }
            // STR, LDR, STRB, LDRB, STRH, LDRH (immediate)
            kind @ 12..=17 => {
                let size = [4, 1, 2][(kind as usize - 12) / 2];
                let address = self.r(n).wrapping_add((op >> 6 & 31) * size as u32);
                if kind & 1 == 0 {
                    self.store(address, size, self.r(d))?;
                } else {
                    let value = self.load(address, size)?;
                    self.set(d, value);
                }
            }
            // STR, LDR relative to SP
            18 => self.store(self.r(SP).wrapping_add((op & 255) * 4), 4, self.r(low(8)))?,
            19 => {
                let value = self.load(self.r(SP).wrapping_add((op & 255) * 4), 4)?;
                self.set(low(8), value);
            }
            // ADR, ADD (SP plus immediate)
            20 => self.set(low(8), (self.r(PC) & !3) + (op & 255) * 4),
            21 => self.set(low(8), self.r(SP).wrapping_add((op & 255) * 4)),
            22 | 23 => return self.miscellaneous(op16, in_block),
            24 | 25 if op & 255 == 0 => return self.bad(op16, 0),
            // STM, LDM. The base is written back unless LDM loads it.
            24 => self.store_multiple(low(8), op & 255, false, true)?,
            25 => self.load_multiple(low(8), op & 255, false, op & 1 << low(8) == 0)?,
            26 | 27 => match op >> 8 & 15 {
                14 | 15 => return self.bad(op16, 0), // UDF, SVC
                code if !in_block => {
                    if self.condition(code) {
                        self.branch(self.r(PC).wrapping_add((op as u8 as i8 as u32) << 1));
                    }
                }
                _ => return self.bad(op16, 0),
            },
            // B
            _ => self.branch(self.r(PC).wrapping_add((((op << 21) as i32) >> 20) as u32)),
        }
        Ok(())
    }

    /// Write a result whose flags are N, Z and the shifter's carry.
    pub(super) fn logical(&mut self, d: usize, result: u32, carry: bool, flags: bool) {
        self.set(d, result);
        if flags {
            self.set_nz(result);
            self.state.flags.c = carry;
        }
    }

    fn data_processing(&mut self, op: u32, flags: bool) {
        let (d, m) = ((op & 7) as usize, (op >> 3 & 7) as usize);
        let (a, b, carry) = (self.r(d), self.r(m), self.state.flags.c);
        match op >> 6 & 15 {
            0 => self.logical(d, a & b, carry, flags),
            1 => self.logical(d, a ^ b, carry, flags),
            kind @ (2 | 3 | 4 | 7) => {
                let kind = if kind == 7 { 3 } else { kind - 2 };
                let (result, carry) = shift(a, kind, b & 255, carry);
                self.logical(d, result, carry, flags);
            }
            5 => {
                let result = self.add(a, b, carry, flags);
                self.set(d, result);
            }
            6 => {
                let result = self.add(a, !b, carry, flags);
                self.set(d, result);
            }
            8 => self.set_nz(a & b),
            9 => {
                let result = self.add(!b, 0, true, flags);
                self.set(d, result);
            }
            10 => {
                self.add(a, !b, true, true);
            }
            11 => {
                self.add(a, b, false, true);
            }
            12 => self.logical(d, a | b, carry, flags),
            13 => self.logical(d, a.wrapping_mul(b), carry, flags),
            14 => self.logical(d, a & !b, carry, flags),
            _ => self.logical(d, !b, carry, flags),
        }
    }

    /// ADD, CMP and MOV on any register, BX and BLX
    fn high_registers(&mut self, op16: u16) -> Result<(), Fault> {
        let op = u32::from(op16);
        let (d, m) = ((op & 7 | op >> 4 & 8) as usize, (op >> 3 & 15) as usize);
        match op >> 8 & 3 {
            1 => {
                self.add(self.r(d), !self.r(m), true, true);
            }
            3 => {
                let target = self.r(m);
                if op & 7 != 0 || m == PC {
                    return self.bad(op16, 0);
                }
                if op & 1 << 7 != 0 {
                    self.set(LR, self.at.wrapping_add(2) | 1);
                }
                self.interwork(target)?;
            }
            kind => {
                let result = if kind == 0 {
                    self.r(d).wrapping_add(self.r(m))
                } else {
                    self.r(m)
                };
                if d == PC {
                    self.branch(result);
                } else {
                    self.set(d, result);
                }
            }
        }
        Ok(())
    }

    fn miscellaneous(&mut self, op16: u16, in_block: bool) -> Result<(), Fault> {
        let op = u32::from(op16);
        let (d, m) = ((op & 7) as usize, (op >> 3 & 7) as usize);
        match op >> 8 & 15 {
            // ADD, SUB (SP and immediate)
            0 if op & 1 << 7 == 0 => self.set(SP, self.r(SP).wrapping_add((op & 127) * 4)),
            0 => self.set(SP, self.r(SP).wrapping_sub((op & 127) * 4)),
            // CBZ, CBNZ
            1 | 3 | 9 | 11 if !in_block => {
                if (self.r(d) == 0) == (op & 1 << 11 == 0) {
                    let offset = op >> 2 & 0x3e | op >> 3 & 0x40;
                    self.branch(self.r(PC).wrapping_add(offset));
                }
            }
            // SXTH, SXTB, UXTH, UXTB
            2 => {
                let value = self.r(m);
                let result = match op >> 6 & 3 {
                    0 => value as i16 as u32,
                    1 => value as i8 as u32,
                    2 => value & 0xffff,
                    _ => value & 0xff,
                };
                self.set(d, result);
            }
            4 | 5 | 12 | 13 if op & 511 == 0 => return self.bad(op16, 0),
            // PUSH, POP
            4 | 5 => self.store_multiple(SP, op & 255 | (op & 256) << 6, true, true)?,
            12 | 13 => self.load_multiple(SP, op & 255 | (op & 256) << 7, false, true)?,
            // CPSIE, CPSID
            6 if op & 0xec == 0x60 => {
                let mask = op & 16 != 0;
                if op & 1 != 0 {
                    self.state.faultmask = mask;
                }
                if op & 2 != 0 {
                    self.state.primask = mask;
                }
            }
            // REV, REV16, REVSH
            10 => {
                let value = self.r(m);
                let result = match op >> 6 & 3 {
                    0 => value.swap_bytes(),
                    1 => value.swap_bytes().rotate_left(16),
                    3 => (value as u16).swap_bytes() as i16 as u32,
                    _ => return self.bad(op16, 0),
                };
                self.set(d, result);
            }
            // IT
            15 if op & 15 != 0 => {
                if in_block || op >> 4 & 15 == 15 {
                    return self.bad(op16, 0);
                }
                self.state.it = op as u8;
            }
            // NOP, YIELD, SEV. Nothing models a wake-up from WFE or WFI.
            15 if matches!(op >> 4 & 15, 0 | 1 | 4) => {}
            _ => return self.bad(op16, 0),
        }
        Ok(())
    }

    /// STMIA, or STMDB when `before`
    pub(super) fn store_multiple(
        &mut self,
        n: usize,
        list: u32,
        before: bool,
        writeback: bool,
    ) -> Result<(), Fault> {
        let base = self.r(n);
        let bytes = 4 * list.count_ones();
        let mut address = if before {
            base.wrapping_sub(bytes)
        } else {
            base
        };
        let end = if before {
            address
        } else {
            base.wrapping_add(bytes)
        };
        self.aligned(address, 4)?;
        for i in (0..15).filter(|i| list >> i & 1 != 0) {
            self.store(address, 4, self.r(i))?;
            address = address.wrapping_add(4);
        }
        if writeback {
            self.set(n, end);
        }
        Ok(())
    }

    /// LDMIA, or LDMDB when `before`
    pub(super) fn load_multiple(
        &mut self,
        n: usize,
        list: u32,
        before: bool,
        writeback: bool,
    ) -> Result<(), Fault> {
        let base = self.r(n);
        let bytes = 4 * list.count_ones();
        let mut address = if before {
            base.wrapping_sub(bytes)
        } else {
            base
        };
        let end = if before {
            address
        } else {
            base.wrapping_add(bytes)
        };
        self.aligned(address, 4)?;
        let mut words = [0; 16];
        for (i, word) in words.iter_mut().enumerate() {
            if list >> i & 1 != 0 {
                *word = self.load(address, 4)?;
                address = address.wrapping_add(4);
            }
        }
        if writeback {
            self.set(n, end);
        }
        for (i, &word) in words.iter().enumerate() {
            if list >> i & 1 != 0 {
                self.set_loaded(i, word)?;
            }
        }
        Ok(())
    }
}
