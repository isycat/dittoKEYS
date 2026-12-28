//! A small Cortex-M4 interpreter for replaying firmware images offline.
//!
//! It runs the integer Thumb-2 instructions of ARMv7E-M in Thread mode and
//! counts instructions, not cycles. Exceptions, the floating-point unit and
//! the system peripherals are not modeled: private peripheral bus addresses
//! are ordinary memory that callers can hook. Anything outside that, such as
//! an undefined encoding or an unmapped address, stops the run with a
//! [`Fault`] instead of guessing.
mod dsp;
mod thumb;
mod thumb32;

#[cfg(test)]
mod tests;

use std::{ops::RangeInclusive, rc::Rc};

const PAGE: usize = 4096;
const SP: usize = 13;
const LR: usize = 14;
const PC: usize = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    R0,
    R1,
    R2,
    R4,
    Sp,
    Lr,
    Pc,
    Primask,
}
impl Reg {
    fn index(self) -> usize {
        match self {
            Self::R0 => 0,
            Self::R1 => 1,
            Self::R2 => 2,
            Self::R4 => 4,
            Self::Sp => SP,
            Self::Lr => LR,
            Self::Pc => PC,
            Self::Primask => unreachable!("PRIMASK is not a core register"),
        }
    }
}

/// What firmware may do with a page. Every mapped page is readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights {
    write: bool,
    execute: bool,
}
impl Rights {
    pub const READ: Self = Self {
        write: false,
        execute: false,
    };
    pub const READ_WRITE: Self = Self {
        write: true,
        execute: false,
    };
    pub const READ_EXECUTE: Self = Self {
        write: false,
        execute: true,
    };
    pub const ALL: Self = Self {
        write: true,
        execute: true,
    };
}

/// Why a run could not continue. `pc` is the instruction at fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Unmapped {
        pc: u32,
        address: u32,
    },
    ReadOnly {
        pc: u32,
        address: u32,
    },
    Unaligned {
        pc: u32,
        address: u32,
    },
    NotExecutable {
        pc: u32,
    },
    /// A branch to an address without the Thumb bit.
    NotThumb {
        pc: u32,
        target: u32,
    },
    /// An undefined, unpredictable or unsupported encoding.
    Instruction {
        pc: u32,
        first: u16,
        second: u16,
    },
    DivideByZero {
        pc: u32,
    },
}

/// One data access, seen by hooks before it takes effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub write: bool,
    pub address: u64,
    pub size: usize,
    /// The value to be stored. Zero for a read.
    pub value: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    Read,
    Write,
    Both,
}

struct Page {
    rights: Rights,
    bytes: [u8; PAGE],
}
type CodeHook<D> = Rc<dyn Fn(&mut Cpu<D>)>;
type MemoryHook<D> = Rc<dyn Fn(&mut Cpu<D>, Access)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Flags {
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    q: bool,
    ge: u8,
}

/// Everything an interrupt handler has to leave as it found it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// R15 is the address of the next instruction.
    r: [u32; 16],
    flags: Flags,
    /// ITSTATE for the next instruction, zero outside an IT block.
    it: u8,
    primask: bool,
    faultmask: bool,
    basepri: u8,
    exclusive: bool,
}

pub struct Cpu<D> {
    state: Context,
    /// Address of the instruction being executed.
    at: u32,
    pages: Vec<Option<Box<Page>>>,
    code: Vec<(Option<u32>, CodeHook<D>)>,
    memory: Vec<(On, RangeInclusive<u64>, MemoryHook<D>)>,
    stop: bool,
    data: D,
}

impl<D> Cpu<D> {
    pub fn new(data: D) -> Self {
        Self {
            state: Context::default(),
            at: 0,
            pages: (0..1 << 20).map(|_| None).collect(),
            code: Vec::new(),
            memory: Vec::new(),
            stop: false,
            data,
        }
    }
    pub fn get_data(&self) -> &D {
        &self.data
    }
    pub fn get_data_mut(&mut self) -> &mut D {
        &mut self.data
    }

    /// The program counter reads as the next instruction to execute, or
    /// inside a hook as the one about to execute.
    pub fn reg(&self, reg: Reg) -> u64 {
        match reg {
            Reg::Primask => self.state.primask.into(),
            _ => self.state.r[reg.index()].into(),
        }
    }
    pub fn set_reg(&mut self, reg: Reg, value: u64) {
        let value = u32::try_from(value).expect("32-bit register value");
        match reg {
            Reg::Primask => self.state.primask = value & 1 != 0,
            Reg::Sp => self.state.r[SP] = value & !3,
            _ => self.state.r[reg.index()] = value,
        }
    }
    pub fn context(&self) -> Context {
        self.state.clone()
    }
    pub fn restore(&mut self, context: Context) {
        self.state = context;
    }

    /// Map zeroed memory. Whole 4 KiB pages only.
    pub fn mem_map(&mut self, base: u64, len: usize, rights: Rights) {
        for page in self.page_range(base, len) {
            assert!(
                page.replace(Box::new(Page {
                    rights,
                    bytes: [0; PAGE],
                }))
                .is_none(),
                "mapped twice"
            );
        }
    }
    pub fn mem_unmap(&mut self, base: u64, len: usize) {
        for page in self.page_range(base, len) {
            page.take().expect("not mapped");
        }
    }
    pub fn mem_protect(&mut self, base: u64, len: usize, rights: Rights) {
        for page in self.page_range(base, len) {
            page.as_mut().expect("not mapped").rights = rights;
        }
    }
    fn page_range(&mut self, base: u64, len: usize) -> &mut [Option<Box<Page>>] {
        let base = base as usize;
        assert!(base.is_multiple_of(PAGE) && len.is_multiple_of(PAGE));
        &mut self.pages[base / PAGE..(base + len) / PAGE]
    }
    fn page(&self, address: u32) -> Result<&Page, Fault> {
        self.pages[address as usize / PAGE]
            .as_deref()
            .ok_or(Fault::Unmapped {
                pc: self.at,
                address,
            })
    }
    fn page_mut(&mut self, address: u32) -> Result<&mut Page, Fault> {
        let pc = self.at;
        self.pages[address as usize / PAGE]
            .as_deref_mut()
            .ok_or(Fault::Unmapped { pc, address })
    }

    /// Read memory from the host. Hooks do not run.
    pub fn mem_read(&self, address: u64, out: &mut [u8]) -> Result<(), Fault> {
        for (i, byte) in out.iter_mut().enumerate() {
            let address = address as u32 + i as u32;
            *byte = self.page(address)?.bytes[address as usize % PAGE];
        }
        Ok(())
    }
    pub fn mem_read_as_vec(&self, address: u64, len: usize) -> Result<Vec<u8>, Fault> {
        let mut bytes = vec![0; len];
        self.mem_read(address, &mut bytes)?;
        Ok(bytes)
    }
    /// Write memory from the host, whatever its rights. Hooks do not run.
    pub fn mem_write(&mut self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        for (i, &byte) in bytes.iter().enumerate() {
            let address = address as u32 + i as u32;
            self.page_mut(address)?.bytes[address as usize % PAGE] = byte;
        }
        Ok(())
    }

    /// Call `hook` before the instruction at `address`, or before every
    /// instruction. Hooks run in the order they were added. They do not see
    /// an instruction that its IT block skips, so counts taken here leave it
    /// out. The recorded timings and the comparison limits rely on that.
    pub fn hook_code(&mut self, address: Option<u32>, hook: impl Fn(&mut Self) + 'static) {
        self.code.push((address, Rc::new(hook)));
    }
    /// Call `hook` before each load or store that starts in `range`. A read
    /// hook can still change what the load will see.
    pub fn hook_memory(
        &mut self,
        on: On,
        range: RangeInclusive<u64>,
        hook: impl Fn(&mut Self, Access) + 'static,
    ) {
        self.memory.push((on, range, Rc::new(hook)));
    }
    /// Stop the run from a code hook, before the instruction executes.
    pub fn stop(&mut self) {
        self.stop = true;
    }

    /// Run from `begin` until the program counter reaches `until`, a hook
    /// stops the run, or `limit` instructions have executed.
    ///
    /// Beginning where the last run stopped continues it, even in the
    /// middle of an IT block. Another address starts afresh.
    pub fn run(&mut self, begin: u64, until: u64, limit: Option<u64>) -> Result<(), Fault> {
        let begin = begin as u32 & !1;
        if self.state.r[PC] != begin {
            self.state.r[PC] = begin;
            self.state.it = 0;
            self.state.exclusive = false;
        }
        let mut left = limit.unwrap_or(u64::MAX);
        self.stop = false;
        while left != 0 && u64::from(self.state.r[PC]) != until {
            self.at = self.state.r[PC];
            if self.executes() {
                for i in 0..self.code.len() {
                    if self.code[i].0.is_none_or(|address| address == self.at) {
                        let hook = Rc::clone(&self.code[i].1);
                        hook(self);
                    }
                }
            }
            if std::mem::take(&mut self.stop) {
                break;
            }
            self.step()?;
            left -= 1;
        }
        Ok(())
    }

    fn fetch(&self, address: u32) -> Result<u16, Fault> {
        let page = self.page(address)?;
        if !page.rights.execute {
            return Err(Fault::NotExecutable { pc: self.at });
        }
        let i = address as usize % PAGE;
        Ok(u16::from_le_bytes([page.bytes[i], page.bytes[i + 1]]))
    }
    fn hooks(&mut self, access: Access) {
        for i in 0..self.memory.len() {
            let (on, range, _) = &self.memory[i];
            let wanted = match on {
                On::Read => !access.write,
                On::Write => access.write,
                On::Both => true,
            };
            if wanted && range.contains(&access.address) {
                let hook = Rc::clone(&self.memory[i].2);
                hook(self, access);
            }
        }
    }
    fn load(&mut self, address: u32, size: usize) -> Result<u32, Fault> {
        self.hooks(Access {
            write: false,
            address: address.into(),
            size,
            value: 0,
        });
        let offset = address as usize % PAGE;
        let mut word = [0; 4];
        if offset + size <= PAGE {
            word[..size].copy_from_slice(&self.page(address)?.bytes[offset..offset + size]);
        } else {
            self.mem_read(address.into(), &mut word[..size])?;
        }
        Ok(u32::from_le_bytes(word))
    }
    fn store(&mut self, address: u32, size: usize, value: u32) -> Result<(), Fault> {
        let value = value & (u32::MAX >> (32 - 8 * size));
        self.hooks(Access {
            write: true,
            address: address.into(),
            size,
            value,
        });
        let pc = self.at;
        for (i, byte) in value.to_le_bytes()[..size].iter().enumerate() {
            let address = address.wrapping_add(i as u32);
            let page = self.page_mut(address)?;
            if !page.rights.write {
                return Err(Fault::ReadOnly { pc, address });
            }
            page.bytes[address as usize % PAGE] = *byte;
        }
        Ok(())
    }
    /// LDM, STM, LDRD, STRD and the exclusives fault on an unaligned word.
    fn aligned(&self, address: u32, size: usize) -> Result<(), Fault> {
        if address.is_multiple_of(size as u32) {
            Ok(())
        } else {
            Err(Fault::Unaligned {
                pc: self.at,
                address,
            })
        }
    }

    /// A register as an operand. The PC reads four bytes ahead.
    fn r(&self, n: usize) -> u32 {
        if n == PC {
            self.at.wrapping_add(4)
        } else {
            self.state.r[n]
        }
    }
    /// Write a result register. Branches go through [`Cpu::branch`].
    fn set(&mut self, n: usize, value: u32) {
        debug_assert_ne!(n, PC);
        self.state.r[n] = if n == SP { value & !3 } else { value };
    }
    fn branch(&mut self, target: u32) {
        self.state.r[PC] = target & !1;
    }
    /// A branch that takes the instruction set from bit zero.
    fn interwork(&mut self, target: u32) -> Result<(), Fault> {
        if target & 1 == 0 {
            return Err(Fault::NotThumb {
                pc: self.at,
                target,
            });
        }
        self.branch(target);
        Ok(())
    }
    /// Put a loaded word in a register, where the PC means a branch.
    fn set_loaded(&mut self, n: usize, value: u32) -> Result<(), Fault> {
        if n == PC {
            self.interwork(value)
        } else {
            self.set(n, value);
            Ok(())
        }
    }
    fn bad<T>(&self, first: u16, second: u16) -> Result<T, Fault> {
        Err(Fault::Instruction {
            pc: self.at,
            first,
            second,
        })
    }

    fn set_nz(&mut self, value: u32) {
        self.state.flags.n = value >> 31 != 0;
        self.state.flags.z = value == 0;
    }
    /// `a + b + carry`, setting all four flags if asked.
    fn add(&mut self, a: u32, b: u32, carry: bool, flags: bool) -> u32 {
        let wide = u64::from(a) + u64::from(b) + u64::from(carry);
        let result = wide as u32;
        if flags {
            self.set_nz(result);
            self.state.flags.c = wide >> 32 != 0;
            self.state.flags.v = (a ^ result) & (b ^ result) & 1 << 31 != 0;
        }
        result
    }
    fn condition(&self, code: u32) -> bool {
        let f = self.state.flags;
        let holds = match code >> 1 {
            0 => f.z,
            1 => f.c,
            2 => f.n,
            3 => f.v,
            4 => f.c && !f.z,
            5 => f.n == f.v,
            6 => f.n == f.v && !f.z,
            _ => return true,
        };
        holds != (code & 1 != 0)
    }

    /// Whether the next instruction passes the condition of its IT block.
    fn executes(&self) -> bool {
        self.state.it == 0 || self.condition(u32::from(self.state.it >> 4))
    }

    fn step(&mut self) -> Result<(), Fault> {
        let first = self.fetch(self.at)?;
        let wide = first >> 11 >= 0b11101;
        let second = if wide {
            self.fetch(self.at.wrapping_add(2))?
        } else {
            0
        };
        self.state.r[PC] = self.at.wrapping_add(if wide { 4 } else { 2 });
        let it = self.state.it;
        let executes = self.executes();
        if it != 0 {
            // The low five bits shift left; the block ends once the three
            // lowest are used up.
            self.state.it = if it & 7 == 0 {
                0
            } else {
                it & 0xe0 | it << 1 & 0x1f
            };
        }
        if !executes {
            return Ok(());
        }
        if wide {
            self.wide(first, second)
        } else {
            self.narrow(first, it != 0)
        }
    }
}

/// Shift `value` as an immediate or register shift of `kind` LSL, LSR, ASR or
/// ROR does. Returns the result and the carry out.
fn shift(value: u32, kind: u32, by: u32, carry: bool) -> (u32, bool) {
    if by == 0 {
        return (value, carry);
    }
    match kind {
        0 if by < 32 => (value << by, value >> (32 - by) & 1 != 0),
        0 => (0, by == 32 && value & 1 != 0),
        1 if by < 32 => (value >> by, value >> (by - 1) & 1 != 0),
        1 => (0, by == 32 && value >> 31 != 0),
        2 => {
            let by = by.min(32);
            let sign = value as i32;
            ((sign >> by.min(31)) as u32, sign >> (by - 1) & 1 != 0)
        }
        _ => {
            let result = value.rotate_right(by % 32);
            (result, result >> 31 != 0)
        }
    }
}
