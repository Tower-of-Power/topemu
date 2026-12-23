// SPDX-License-Identifier: MPL-2.0

use top_state::{pod_enum, pod_struct};

use crate::decode::{Address, Condition, Effect, Index, Offset, PROGRAMS, Slot, Value, Word};

pub(crate) const C: u8 = 0x01;
pub(crate) const Z: u8 = 0x02;
pub(crate) const I: u8 = 0x04;
pub(crate) const H: u8 = 0x08;
pub(crate) const B: u8 = 0x10;
pub(crate) const P: u8 = 0x20;
pub(crate) const V: u8 = 0x40;
pub(crate) const N: u8 = 0x80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Registers {
    pub pc: u16,
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub psw: u8,
}

/// All zero, the base of a partial register file.
impl Default for Registers {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Registers {
    /// A, X, Y and PSW hold zero at power-on (register map §1). PC and SP are
    /// placeholders: [`crate::Smp`] loads the reset vector and `$FF`.
    pub const ZERO: Self = Self {
        pc: 0,
        a: 0,
        x: 0,
        y: 0,
        sp: 0,
        psw: 0,
    };
}

/// The pending bus cycle before the board supplies its read byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read(u16),
    Write(u16, u8),
    Internal,
}

/// One completed bus cycle. Dummy reads are real read strobes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cycle {
    Read(u16, u8),
    Write(u16, u8),
    Internal,
}

/// Classification of the next pending bus cycle for debugger observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CycleRole {
    /// Instruction opcode fetch at `PC`.
    OpcodeFetch,
    /// Instruction operand fetch at `PC`.
    OperandFetch,
    /// Read whose byte is discarded: at `PC` (implied, branch, or stack dummy
    /// fetch) or at the target of a store before its write.
    DummyRead,
    /// Data, stack, or vector read.
    DataRead,
    /// Data or stack write.
    DataWrite,
    /// Internal idle cycle.
    Internal,
}

/// The board's effect for a single SPC700 cycle. Reads, writes and idles
/// each occur exactly once when using [`Cpu::step_cycle`].
pub trait Bus {
    fn read(&mut self, address: u16) -> u8;
    fn write(&mut self, address: u16, value: u8);
    fn idle(&mut self);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Halt {
    #[default]
    Sleep,
    Stop,
}
pod_enum!(Halt: u8 { Sleep = 0, Stop = 1 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reg {
    A,
    X,
    Y,
    Sp,
    Psw,
}

/// Cycle-resumable SPC700 state. Clone captures the pending micro-operation
/// and all of its latches. The board owns bus service and elapsed time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cpu {
    registers: Registers,
    opcode: Option<u8>,
    opcode_pc: u16,
    row: u8,
    lo: u8,
    hi: u8,
    ptr_lo: u8,
    ptr_hi: u8,
    data: u8,
    source: u8,
    word_carry: bool,
    halt: Option<Halt>,
}

pod_struct!(Registers {
    1 => pc: u16, 2 => a: u8, 3 => x: u8, 4 => y: u8, 5 => sp: u8, 6 => psw: u8,
});

pod_struct!(Cpu {
    1 => registers: Registers, 2 => opcode: Option<u8>, 3 => row: u8,
    4 => lo: u8, 5 => hi: u8, 6 => ptr_lo: u8, 7 => ptr_hi: u8, 8 => data: u8,
    9 => source: u8, 10 => word_carry: bool, 11 => halt: Option<Halt>, 12 => opcode_pc: u16,
});

impl Cpu {
    /// Check the saved micro-operation before using it as a program index.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `PROGRAMS` has 256 entries indexed by `u8`.
    #[must_use]
    pub fn valid_continuation(&self) -> bool {
        self.opcode.map_or(self.row == 0, |op| {
            self.halt.is_none() && usize::from(self.row) < PROGRAMS[usize::from(op)].len
        })
    }

    #[must_use]
    pub const fn new(registers: Registers) -> Self {
        Self {
            registers,
            opcode: None,
            opcode_pc: registers.pc,
            row: 0,
            lo: 0,
            hi: 0,
            ptr_lo: 0,
            ptr_hi: 0,
            data: 0,
            source: 0,
            word_carry: false,
            halt: None,
        }
    }

    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.registers
    }

    /// Address of the current opcode, or the next fetch at a boundary.
    #[must_use]
    pub const fn instruction_address(&self) -> u16 {
        if self.opcode.is_some() {
            self.opcode_pc
        } else {
            self.registers.pc
        }
    }

    #[must_use]
    pub const fn instruction_boundary(&self) -> bool {
        self.opcode.is_none()
    }

    #[must_use]
    pub const fn halted(&self) -> Option<Halt> {
        self.halt
    }

    /// Replace architectural registers at an instruction boundary.
    /// Returns `false` if an instruction is currently in flight.
    #[must_use]
    pub fn debug_set_registers(&mut self, regs: Registers) -> bool {
        if !self.instruction_boundary() {
            return false;
        }
        self.registers = regs;
        self.opcode_pc = regs.pc;
        true
    }

    /// Semantic role of the next pending cycle, or `None` while halted.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `PROGRAMS` has 256 entries and `self.row`
    /// stays within the active program length.
    #[must_use]
    pub fn next_cycle_role(&self) -> Option<CycleRole> {
        if self.halt.is_some() {
            return None;
        }
        let Some(opcode) = self.opcode else {
            return Some(CycleRole::OpcodeFetch);
        };
        let row = PROGRAMS[usize::from(opcode)].rows[usize::from(self.row)];
        Some(match (row.address, row.write) {
            (Address::Idle, _) => CycleRole::Internal,
            (Address::Immediate, None) => CycleRole::OperandFetch,
            (Address::Pc, None) => CycleRole::DummyRead,
            (_, Some(_)) => CycleRole::DataWrite,
            (_, None) if matches!(row.effect, Effect::None) => CycleRole::DummyRead,
            (_, None) => CycleRole::DataRead,
        })
    }

    /// The request remains stable until [`Self::complete_cycle`].
    ///
    /// # Panics
    ///
    /// Never panics by construction; `PROGRAMS` has 256 entries and `self.row`
    /// stays within the active program length.
    #[must_use]
    pub fn request(&self) -> Option<Access> {
        if self.halt.is_some() {
            return None;
        }
        let Some(opcode) = self.opcode else {
            return Some(Access::Read(self.registers.pc));
        };
        let row = PROGRAMS[usize::from(opcode)].rows[usize::from(self.row)];
        Some(match (row.address, row.write) {
            (Address::Idle, _) => Access::Internal,
            (address, Some(value)) => Access::Write(self.address(address), self.value(value)),
            (address, None) => Access::Read(self.address(address)),
        })
    }

    /// Retire the pending cycle after the board applies its effect. Supply
    /// the sampled byte on reads and zero on writes or internal cycles.
    /// Returns true at instruction retirement, including halt entry.
    ///
    /// # Panics
    ///
    /// Never panics by construction; `PROGRAMS` has 256 entries and `self.row`
    /// stays within the active program length.
    #[must_use]
    pub fn complete_cycle(&mut self, data: u8) -> bool {
        if self.halt.is_some() {
            return false;
        }
        let Some(opcode) = self.opcode else {
            self.opcode_pc = self.registers.pc;
            self.registers.pc = self.registers.pc.wrapping_add(1);
            self.opcode = Some(data);
            return false;
        };
        let program = &PROGRAMS[usize::from(opcode)];
        let row = program.rows[usize::from(self.row)];
        match row.address {
            Address::Immediate => self.registers.pc = self.registers.pc.wrapping_add(1),
            Address::Push => self.registers.sp = self.registers.sp.wrapping_sub(1),
            Address::Pull => self.registers.sp = self.registers.sp.wrapping_add(1),
            Address::PostX => self.registers.x = self.registers.x.wrapping_add(1),
            _ => {}
        }
        self.row += 1;
        if self.effect(row.effect, data) && usize::from(self.row) < program.len {
            return false;
        }
        self.opcode = None;
        self.row = 0;
        true
    }

    /// Apply and retire one bus cycle. A dormant CPU offers no cycles.
    #[must_use]
    pub fn step_cycle(&mut self, bus: &mut impl Bus) -> Option<Cycle> {
        let (cycle, data) = match self.request()? {
            Access::Read(address) => {
                let data = bus.read(address);
                (Cycle::Read(address, data), data)
            }
            Access::Write(address, value) => {
                bus.write(address, value);
                (Cycle::Write(address, value), 0)
            }
            Access::Internal => {
                bus.idle();
                (Cycle::Internal, 0)
            }
        };
        let _ = self.complete_cycle(data);
        Some(cycle)
    }

    fn address(&self, address: Address) -> u16 {
        match address {
            Address::Immediate | Address::Pc => self.registers.pc,
            Address::Direct(offset, index) => {
                let offset = match offset {
                    Offset::Operand => self.lo,
                    Offset::Next => self.lo.wrapping_add(1),
                    Offset::Zero => 0,
                };
                self.direct(offset.wrapping_add(self.index(index)))
            }
            Address::PostX => self.direct(self.registers.x),
            Address::Absolute(index, displacement) => self
                .absolute()
                .wrapping_add(u16::from(self.index(index)) + u16::from(displacement)),
            Address::Pointer(index) => u16::from_le_bytes([self.ptr_lo, self.ptr_hi])
                .wrapping_add(u16::from(self.index(index))),
            Address::Bit => self.absolute() & 0x1fff,
            Address::Push => 0x100 | u16::from(self.registers.sp),
            Address::Pull => 0x100 | u16::from(self.registers.sp.wrapping_add(1)),
            Address::Vector(vector) => vector,
            Address::Idle => unreachable!("internal cycles have no address"),
        }
    }

    fn index(&self, index: Index) -> u8 {
        match index {
            Index::None => 0,
            Index::X => self.registers.x,
            Index::Y => self.registers.y,
        }
    }

    fn direct(&self, offset: u8) -> u16 {
        (u16::from(self.registers.psw & P) << 3) | u16::from(offset)
    }

    fn absolute(&self) -> u16 {
        u16::from_le_bytes([self.lo, self.hi])
    }

    fn value(&self, value: Value) -> u8 {
        match value {
            Value::Register(reg) => self.reg(reg),
            Value::Data => self.data,
            Value::Source => self.source,
            Value::PcLo => self.registers.pc.to_le_bytes()[0],
            Value::PcHi => self.registers.pc.to_le_bytes()[1],
        }
    }

    fn effect(&mut self, effect: Effect, byte: u8) -> bool {
        match effect {
            Effect::None => {}
            Effect::Latch(slot) => match slot {
                Slot::Lo => self.lo = byte,
                Slot::Hi => self.hi = byte,
                Slot::PtrLo => self.ptr_lo = byte,
                Slot::PtrHi => self.ptr_hi = byte,
                Slot::Data => self.data = byte,
                Slot::Source => self.source = byte,
            },
            Effect::Load(reg) => {
                self.set_reg(reg, byte);
                self.nz(byte);
            }
            Effect::Pull(reg) => self.set_reg(reg, byte),
            Effect::Transfer(from, to) => {
                let value = self.reg(from);
                self.set_reg(to, value);
                if to != Reg::Sp {
                    self.nz(value);
                }
            }
            Effect::Flags(mask, value) => self.set_flag(mask, value),
            Effect::ToggleCarry => self.set_flag(C, !self.flag(C)),
            Effect::Binary(op, reg) => {
                let (left, right) = reg.map_or((byte, self.source), |reg| (self.reg(reg), byte));
                let result = self.binary(op, left, right);
                if let Some(reg) = reg {
                    self.set_reg(reg, result);
                } else {
                    self.data = result;
                }
            }
            Effect::Modify(op, reg) => {
                let value = reg.map_or(byte, |reg| self.reg(reg));
                let result = self.modify(op, value);
                if let Some(reg) = reg {
                    self.set_reg(reg, result);
                } else {
                    self.data = result;
                }
            }
            Effect::TestSet(set) => {
                let a = self.registers.a;
                self.nz(a.wrapping_sub(byte));
                self.data = if set { byte | a } else { byte & !a };
            }
            Effect::Bit(op) => {
                self.data = self.bit(op, byte, 1 << (self.hi >> 5));
            }
            Effect::Word(op) => {
                let value = u16::from_le_bytes([self.data, byte]);
                self.word(op, value);
            }
            Effect::WordStep { increment, high } => self.word_step(byte, increment, high),
            Effect::Branch(condition) => {
                self.source = byte;
                return self.branch_taken(condition);
            }
            Effect::Relative => {
                self.registers.pc = self
                    .registers
                    .pc
                    .wrapping_add_signed(i16::from(i8::from_ne_bytes([self.source])));
            }
            Effect::JumpImmediate => {
                self.registers.pc = u16::from_le_bytes([self.lo, byte]);
            }
            Effect::JumpPointer(word) => {
                self.registers.pc = match word {
                    Word::Absolute => self.absolute(),
                    Word::Page => u16::from_le_bytes([self.lo, 0xff]),
                    Word::Read => u16::from_le_bytes([self.ptr_lo, byte]),
                };
            }
            Effect::Break => {
                self.registers.pc = u16::from_le_bytes([self.ptr_lo, byte]);
                self.set_flag(B, true);
                self.set_flag(I, false);
            }
            Effect::Div => self.div(),
            Effect::Mul => self.mul(),
            Effect::Decimal(add) => self.decimal(add),
            Effect::Halt(halt) => self.halt = Some(halt),
        }
        true
    }

    fn word_step(&mut self, byte: u8, increment: bool, high: bool) {
        self.data = if high && !self.word_carry {
            byte
        } else if increment {
            byte.wrapping_add(1)
        } else {
            byte.wrapping_sub(1)
        };
        if high {
            self.nz_word(u16::from_le_bytes([self.source, self.data]));
        } else {
            self.source = self.data;
            self.word_carry = if increment { byte == 0xff } else { byte == 0 };
        }
    }

    fn branch_taken(&mut self, condition: Condition) -> bool {
        match condition {
            Condition::Always => true,
            Condition::Flag(mask, set) => self.flag(mask) == set,
            Condition::Bit(mask, set) => (self.data & mask != 0) == set,
            Condition::NotEqual => self.registers.a != self.data,
            Condition::Nonzero => self.data != 0,
            Condition::DecrementY => {
                self.registers.y = self.registers.y.wrapping_sub(1);
                self.registers.y != 0
            }
        }
    }

    pub(crate) fn reg(&self, reg: Reg) -> u8 {
        match reg {
            Reg::A => self.registers.a,
            Reg::X => self.registers.x,
            Reg::Y => self.registers.y,
            Reg::Sp => self.registers.sp,
            Reg::Psw => self.registers.psw,
        }
    }

    pub(crate) fn set_reg(&mut self, reg: Reg, value: u8) {
        match reg {
            Reg::A => self.registers.a = value,
            Reg::X => self.registers.x = value,
            Reg::Y => self.registers.y = value,
            Reg::Sp => self.registers.sp = value,
            Reg::Psw => self.registers.psw = value,
        }
    }

    pub(crate) fn flag(&self, mask: u8) -> bool {
        self.registers.psw & mask != 0
    }

    pub(crate) fn set_flag(&mut self, mask: u8, value: bool) {
        if value {
            self.registers.psw |= mask;
        } else {
            self.registers.psw &= !mask;
        }
    }
}
