// SPDX-License-Identifier: MPL-2.0
//! One instruction per step (crate header, quirks 5 to 8 and 10).
//!
//! The cycle counts are `single-source (MAME)` \[5] and that source calls
//! them estimates (U-4421).

use crate::{
    alu::{self, Width},
    bus::{Access, Bus},
    state::{PORT_BASE, SHORT_CALL_BASE, SYS_SPC, Sm85, Standby, flag},
    table::{Entry, Evidence, Mnemonic, Mode, Shape, TABLE, UNARY, pair_register},
};

/// What a call to [`Sm85::step`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Step {
    /// The instruction ran for this many system-clock cycles.
    Done { opcode: u8, cycles: u8 },
    /// The core is in HALT or STOP and executed nothing.
    Standby(Standby),
    /// The byte is no instruction. The program counter is on it. The
    /// board raises the illegal-instruction interrupt; which address the
    /// core pushes for it is U-4425.
    Illegal { opcode: u8 },
    /// The form is not established (U-4422). The program counter is on
    /// its opcode and the core's state is unchanged. The board saw the
    /// reads made before the form was refused.
    Unsupported { opcode: u8 },
}

/// The base of the absolute form of the indexed bit instructions \[5].
const BIT_PAGE: u16 = 0xff00;

/// Cycles of a memory form by addressing mode \[5].
#[derive(Clone, Copy)]
struct ModeCycles {
    indirect: u8,
    increment: u8,
    absolute: u8,
    indexed: u8,
    decrement: u8,
}

const fn mode_cycles(
    indirect: u8,
    increment: u8,
    absolute: u8,
    indexed: u8,
    decrement: u8,
) -> ModeCycles {
    ModeCycles {
        indirect,
        increment,
        absolute,
        indexed,
        decrement,
    }
}

const REG_ALU: ModeCycles = mode_cycles(7, 8, 10, 8, 9);
const REG_LOAD: ModeCycles = mode_cycles(6, 7, 10, 7, 8);
const REG_STORE: ModeCycles = mode_cycles(8, 8, 10, 9, 9);
const PAIR_BYTE: ModeCycles = mode_cycles(8, 13, 11, 15, 13);
const PAIR_WORD: ModeCycles = mode_cycles(11, 16, 14, 18, 16);
const IMM_COMPARE: ModeCycles = mode_cycles(7, 7, 11, 11, 7);
const IMM_MOVE: ModeCycles = mode_cycles(6, 6, 10, 10, 6);

impl ModeCycles {
    /// The count for an operand byte. In the indexed mode a register
    /// field of zero means no index register \[1] p. 77.
    const fn of(self, operand: u8) -> u8 {
        match Mode::from_operand(operand) {
            Mode::Indirect => self.indirect,
            Mode::PostIncrement => self.increment,
            Mode::Indexed if operand.trailing_zeros() >= 3 => self.absolute,
            Mode::Indexed => self.indexed,
            Mode::PreDecrement => self.decrement,
        }
    }
}

fn relative(pc: u16, offset: u8) -> u16 {
    pc.wrapping_add_signed(i16::from(i8::from_ne_bytes([offset])))
}

const fn middle(operand: u8) -> u8 {
    (operand >> 3) & 7
}

impl Sm85 {
    /// Execute one instruction.
    ///
    /// Accesses reach the bus in the order written here. The order inside
    /// an instruction is not documented.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Step {
        if self.state.standby != Standby::Running {
            return Step::Standby(self.state.standby);
        }
        let start = self.state.registers.pc;
        let opcode = self.fetch(bus, Access::Opcode);
        let entry = TABLE[usize::from(opcode)];
        if entry.mnemonic == Mnemonic::Illegal {
            self.state.registers.pc = start;
            return Step::Illegal { opcode };
        }
        let cycles = if entry.evidence == Evidence::Open {
            None
        } else {
            self.execute(bus, opcode, entry)
        };
        if let Some(cycles) = cycles {
            Step::Done { opcode, cycles }
        } else {
            self.state.registers.pc = start;
            Step::Unsupported { opcode }
        }
    }

    fn set_flag(&mut self, mask: u8, on: bool) {
        let ps1 = &mut self.state.registers.ps1;
        *ps1 = if on { *ps1 | mask } else { *ps1 & !mask };
    }

    fn carry(&self) -> bool {
        self.state.registers.ps1 & flag::C != 0
    }

    fn operand<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.fetch(bus, Access::Operand)
    }

    /// Fetch a register-file address.
    fn file<B: Bus>(&mut self, bus: &mut B) -> u16 {
        u16::from(self.operand(bus))
    }

    /// A cost that depends on the stack pointer width.
    const fn stack_cycles(&self, narrow: u8, wide: u8) -> u8 {
        if self.state.registers.sys & SYS_SPC == 0 {
            narrow
        } else {
            wide
        }
    }

    fn register<B: Bus>(&self, bus: &mut B, number: u8) -> u8 {
        self.load(bus, u16::from(number), Access::Register)
    }

    fn pair<B: Bus>(&self, bus: &mut B, code: u8) -> u16 {
        self.load_word(bus, u16::from(pair_register(code)), Access::Register)
    }

    /// Read a word, high byte at the lower address: the layout of a word
    /// in the register file \[1] Fig. 1.
    fn load_word<B: Bus>(&self, bus: &mut B, address: u16, access: Access) -> u16 {
        let high = self.load(bus, address, access);
        let low = self.load(bus, address.wrapping_add(1), access);
        u16::from_be_bytes([high, low])
    }

    fn store_word<B: Bus>(&mut self, bus: &mut B, address: u16, value: u16, access: Access) {
        let [high, low] = value.to_be_bytes();
        self.store(bus, address, high, access);
        self.store(bus, address.wrapping_add(1), low, access);
    }

    /// The address a memory form through one register reaches. The
    /// displacement is one byte and the sum may leave page zero \[5].
    fn through_register<B: Bus>(&mut self, bus: &mut B, operand: u8) -> u16 {
        let number = operand & 7;
        let cell = u16::from(number);
        match Mode::from_operand(operand) {
            Mode::Indirect => u16::from(self.register(bus, number)),
            Mode::PostIncrement => {
                let base = self.register(bus, number);
                self.store(bus, cell, base.wrapping_add(1), Access::Register);
                u16::from(base)
            }
            Mode::Indexed => {
                let displacement = u16::from(self.operand(bus));
                if number == 0 {
                    displacement
                } else {
                    displacement + u16::from(self.register(bus, number))
                }
            }
            Mode::PreDecrement => {
                let moved = self.register(bus, number).wrapping_sub(1);
                self.store(bus, cell, moved, Access::Register);
                u16::from(moved)
            }
        }
    }

    /// The address a memory form through a register pair reaches. The
    /// pointer moves by the size of the data.
    fn through_pair<B: Bus>(&mut self, bus: &mut B, operand: u8, size: u16) -> u16 {
        let code = operand & 7;
        let cell = u16::from(pair_register(code));
        match Mode::from_operand(operand) {
            Mode::Indirect => self.pair(bus, code),
            Mode::PostIncrement => {
                let base = self.pair(bus, code);
                self.store_word(bus, cell, base.wrapping_add(size), Access::Register);
                base
            }
            Mode::Indexed => {
                let displacement = self.fetch_word(bus);
                if code == 0 {
                    displacement
                } else {
                    displacement.wrapping_add(self.pair(bus, code))
                }
            }
            Mode::PreDecrement => {
                let moved = self.pair(bus, code).wrapping_sub(size);
                self.store_word(bus, cell, moved, Access::Register);
                moved
            }
        }
    }

    /// Run a byte operation of [`crate::table::ALU`] on a destination.
    /// Returns `None` for any other mnemonic, with nothing changed.
    fn byte_operation<B: Bus>(
        &mut self,
        bus: &mut B,
        operation: Mnemonic,
        address: u16,
        access: Access,
        src: u8,
    ) -> Option<()> {
        let dst = self.load(bus, address, access);
        let ps1 = self.state.registers.ps1;
        let outcome = alu::binary(operation, Width::Byte, dst.into(), src.into(), ps1)?;
        self.state.registers.ps1 = outcome.ps1;
        if outcome.store {
            self.store(bus, address, outcome.value.to_le_bytes()[0], access);
        }
        Some(())
    }

    /// As [`Sm85::byte_operation`] for [`crate::table::ALU_WORD`].
    fn word_operation<B: Bus>(
        &mut self,
        bus: &mut B,
        operation: Mnemonic,
        address: u16,
        src: u16,
    ) -> Option<()> {
        let dst = self.load_word(bus, address, Access::File);
        let ps1 = self.state.registers.ps1;
        let outcome = alu::binary(operation, Width::Word, dst, src, ps1)?;
        self.state.registers.ps1 = outcome.ps1;
        if outcome.store {
            self.store_word(bus, address, outcome.value, Access::File);
        }
        Some(())
    }

    /// Run one of the sixteen one-operand operations on an address.
    /// Returns its cycles for the register-file form.
    fn unary_operation<B: Bus>(
        &mut self,
        bus: &mut B,
        operation: Mnemonic,
        address: u16,
        access: Access,
    ) -> Option<u8> {
        match operation {
            Mnemonic::Clr => {
                self.store(bus, address, 0, access);
                return Some(4);
            }
            Mnemonic::Push => {
                let cycles = self.stack_cycles(10, 12);
                let value = self.load(bus, address, access);
                self.push(bus, value);
                return Some(cycles);
            }
            Mnemonic::Pop => {
                let cycles = self.stack_cycles(8, 9);
                let value = self.pop(bus);
                self.store(bus, address, value, access);
                return Some(cycles);
            }
            _ => {}
        }
        let value = self.load(bus, address, access);
        let (value, ps1) = alu::unary(operation, value, self.state.registers.ps1)?;
        self.state.registers.ps1 = ps1;
        self.store(bus, address, value, access);
        Some(match operation {
            Mnemonic::Neg => 5,
            Mnemonic::Swap => 7,
            _ => 4,
        })
    }

    /// Cycles of the one-operand operations through a register.
    const fn unary_indirect_cycles(&self, operation: Mnemonic) -> u8 {
        match operation {
            Mnemonic::Neg => 8,
            Mnemonic::Srl | Mnemonic::Sra | Mnemonic::Sll => 6,
            Mnemonic::Swap => 9,
            Mnemonic::Push => self.stack_cycles(8, 13),
            Mnemonic::Pop => self.stack_cycles(11, 12),
            _ => 7,
        }
    }

    fn branch(&mut self, taken: bool, offset: u8) -> u8 {
        if taken {
            self.state.registers.pc = relative(self.state.registers.pc, offset);
            4
        } else {
            0
        }
    }

    fn call<B: Bus>(&mut self, bus: &mut B, target: u16) {
        let next = self.state.registers.pc;
        self.push_word(bus, next);
        self.state.registers.pc = target;
    }

    /// The operand of the indexed bit instructions: the address, the bit
    /// mask and the extra cycles of the form without an index register.
    fn indexed_bit<B: Bus>(&mut self, bus: &mut B) -> (u16, u8, bool) {
        let operand = self.operand(bus);
        let displacement = u16::from(self.operand(bus));
        let index = middle(operand);
        let address = if index == 0 {
            BIT_PAGE + displacement
        } else {
            displacement + u16::from(self.register(bus, index))
        };
        (address, 1 << (operand & 7), index == 0)
    }

    fn write_bit<B: Bus>(
        &mut self,
        bus: &mut B,
        address: u16,
        access: Access,
        mask: u8,
        set: bool,
    ) {
        let value = self.load(bus, address, access);
        let value = if set { value | mask } else { value & !mask };
        self.store(bus, address, value, access);
    }

    /// BMOV, BCMP, BAND, BOR and BXOR between flag B and a file bit.
    fn bit_transfer<B: Bus>(&mut self, bus: &mut B, transfer: bool) -> Option<u8> {
        let operand = self.operand(bus);
        let file = self.file(bus);
        let mask = 1u8 << (operand & 7);
        let own = self.state.registers.ps1 & flag::B != 0;
        let selector = operand >> 6;
        if transfer && selector == 1 {
            self.write_bit(bus, file, Access::File, mask, own);
            return Some(6);
        }
        if transfer && selector > 1 {
            return None;
        }
        let bit = self.load(bus, file, Access::File) & mask != 0;
        if !transfer && selector == 0 {
            // BCMP: Z tells whether the two bits are equal; B stays.
            self.set_flag(flag::Z, own == bit);
        } else {
            let result = match (transfer, selector) {
                (true, _) => bit,
                (false, 1) => own && bit,
                (false, 2) => own || bit,
                (false, _) => own != bit,
            };
            self.set_flag(flag::B, result);
            self.set_flag(flag::Z, !result);
        }
        self.set_flag(flag::V, false);
        Some(6)
    }

    /// The target of the indirect JMP and CALL, and whether the form has
    /// an address and an index: `rr`, `@nn` or `@nn(r)`.
    fn indirect_target<B: Bus>(&mut self, bus: &mut B) -> Option<(u16, bool, bool)> {
        let operand = self.operand(bus);
        match operand >> 6 {
            0 => Some((self.pair(bus, operand & 7), false, false)),
            1 => {
                let table = self.fetch_word(bus);
                let index = middle(operand);
                let address = if index == 0 {
                    table
                } else {
                    table.wrapping_add(self.register(bus, index).into())
                };
                let target = self.load_word(bus, address, Access::Data);
                Some((target, true, index != 0))
            }
            _ => None,
        }
    }

    /// Execute a decoded instruction and return its cycles, or `None`
    /// with nothing changed but the program counter for a form that is
    /// not established.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per operand shape keeps the executor comparable with the table"
    )]
    fn execute<B: Bus>(&mut self, bus: &mut B, opcode: u8, entry: Entry) -> Option<u8> {
        use Mnemonic as M;
        use Shape as S;
        let low3 = opcode & 7;
        let cycles = match (entry.mnemonic, entry.shape) {
            (M::Nop, S::Implied) => 2,
            (M::Clrc | M::Setc, S::Implied) => {
                self.set_flag(flag::C, entry.mnemonic == M::Setc);
                2
            }
            (M::Comc, S::Implied) => {
                self.set_flag(flag::C, !self.carry());
                2
            }
            (M::Ei | M::Di, S::Implied) => {
                self.set_flag(flag::I, entry.mnemonic == M::Ei);
                2
            }
            (M::Halt, S::Implied) => {
                self.state.standby = Standby::Halted;
                2
            }
            (M::Stop, S::Implied) => {
                self.state.standby = Standby::Stopped;
                2
            }
            (M::Ret, S::Implied) => {
                self.state.registers.pc = self.pop_word(bus);
                self.stack_cycles(8, 10)
            }
            (M::Iret, S::Implied) => {
                // PS1 first, then PC [1] p. 135.
                self.state.registers.ps1 = self.pop(bus);
                self.state.registers.pc = self.pop_word(bus);
                self.stack_cycles(10, 12)
            }
            (M::Call, S::Absolute) => {
                let target = self.fetch_word(bus);
                self.call(bus, target);
                self.stack_cycles(10, 12)
            }
            (M::Cals, S::ShortCall) => {
                let low = self.file(bus);
                self.call(bus, SHORT_CALL_BASE | (u16::from(opcode & 15) << 8) | low);
                self.stack_cycles(9, 12)
            }
            (M::Jmp, S::ConditionAbsolute) => {
                let target = self.fetch_word(bus);
                if self.condition(opcode & 15) {
                    self.state.registers.pc = target;
                }
                6
            }
            (M::Jmp, S::Indirect) => {
                let (target, absolute, indexed) = self.indirect_target(bus)?;
                self.state.registers.pc = target;
                match (absolute, indexed) {
                    (false, _) => 7,
                    (true, false) => 15,
                    (true, true) => 19,
                }
            }
            (M::Call, S::Indirect) => {
                let (target, absolute, indexed) = self.indirect_target(bus)?;
                self.call(bus, target);
                match (absolute, indexed) {
                    (false, _) => self.stack_cycles(11, 14),
                    (true, false) => self.stack_cycles(19, 22),
                    (true, true) => self.stack_cycles(23, 26),
                }
            }
            (M::Br, S::ConditionRelative) => {
                let offset = self.operand(bus);
                let taken = self.condition(opcode & 15);
                4 + self.branch(taken, offset)
            }
            (M::Dbnz, S::RegRelative) => {
                let offset = self.operand(bus);
                let value = self.register(bus, low3).wrapping_sub(1);
                self.store(bus, low3.into(), value, Access::Register);
                6 + self.branch(value != 0, offset)
            }
            (M::Bbc | M::Bbs, S::FileBitRelative) => {
                let file = self.file(bus);
                let offset = self.operand(bus);
                let set = self.load(bus, file, Access::File) & (1 << low3) != 0;
                6 + self.branch(set == (entry.mnemonic == M::Bbs), offset)
            }
            (M::Bbc | M::Bbs, S::IndexBitRelative) => {
                let (address, mask, absolute) = self.indexed_bit(bus);
                let offset = self.operand(bus);
                let set = self.load(bus, address, Access::Data) & mask != 0;
                let taken = self.branch(set == (entry.mnemonic == M::Bbs), offset);
                10 + taken + if absolute { 2 } else { 0 }
            }
            (M::Bclr | M::Bset, S::IndexBit) => {
                let (address, mask, absolute) = self.indexed_bit(bus);
                let set = entry.mnemonic == M::Bset;
                self.write_bit(bus, address, Access::Data, mask, set);
                if absolute { 12 } else { 8 }
            }
            (M::Bclr | M::Bset, S::FileBit) => {
                let file = self.file(bus);
                let set = entry.mnemonic == M::Bset;
                self.write_bit(bus, file, Access::File, 1 << low3, set);
                4
            }
            (M::Bmov, S::BitFile) => self.bit_transfer(bus, true)?,
            (M::Group, S::BitFile) => self.bit_transfer(bus, false)?,
            (M::Btst, S::FileImm) => {
                // Z is the result of the AND and V is cleared; S stays [5].
                let file = self.file(bus);
                let mask = self.operand(bus);
                let clear = self.load(bus, file, Access::File) & mask == 0;
                self.set_flag(flag::Z, clear);
                self.set_flag(flag::V, false);
                6
            }
            // Moves change no flag [5].
            (M::Mov, S::RegImm) => {
                let value = self.operand(bus);
                self.store(bus, low3.into(), value, Access::Register);
                4
            }
            (M::Mov, S::PortImm) => {
                let value = self.operand(bus);
                self.store(bus, PORT_BASE + u16::from(low3), value, Access::File);
                4
            }
            (M::Mov, S::Ps0Imm) => {
                self.state.registers.ps0 = self.operand(bus);
                4
            }
            (M::Mov, S::RegFile { store }) => {
                let file = self.file(bus);
                if store {
                    let value = self.register(bus, low3);
                    self.store(bus, file, value, Access::File);
                } else {
                    let value = self.load(bus, file, Access::File);
                    self.store(bus, low3.into(), value, Access::Register);
                }
                4
            }
            (M::Mov, S::FileFile) => {
                let src = self.file(bus);
                let dst = self.file(bus);
                let value = self.load(bus, src, Access::File);
                self.store(bus, dst, value, Access::File);
                6
            }
            (M::Mov, S::ImmFile) => {
                let value = self.operand(bus);
                let dst = self.file(bus);
                self.store(bus, dst, value, Access::File);
                6
            }
            (M::Movw, S::PairImm16) => {
                let value = self.fetch_word(bus);
                let pair = u16::from(pair_register(low3));
                self.store_word(bus, pair, value, Access::Register);
                6
            }
            (M::Movw, S::FilePairPair) => {
                let src = self.file(bus);
                let dst = self.file(bus);
                let value = self.load_word(bus, src, Access::File);
                self.store_word(bus, dst, value, Access::File);
                8
            }
            (M::Movw, S::FilePairImm16) => {
                let file = self.file(bus);
                let value = self.fetch_word(bus);
                self.store_word(bus, file, value, Access::File);
                9
            }
            (M::Movw, S::PairPair) => {
                let operand = self.operand(bus);
                // The notes call a mode field other than zero illegal here.
                if operand >> 6 != 0 {
                    return None;
                }
                let value = self.pair(bus, operand & 7);
                let dst = u16::from(pair_register(middle(operand)));
                self.store_word(bus, dst, value, Access::Register);
                7
            }
            (M::Movw, S::PairPairMemory { store }) => {
                let operand = self.operand(bus);
                let target = self.through_pair(bus, operand, 2);
                let pair = middle(operand);
                if store {
                    let value = self.pair(bus, pair);
                    self.store_word(bus, target, value, Access::Data);
                } else {
                    let value = self.load_word(bus, target, Access::Data);
                    let cell = u16::from(pair_register(pair));
                    self.store_word(bus, cell, value, Access::Register);
                }
                PAIR_WORD.of(operand)
            }
            (M::Movm, S::Masked { immediate }) => {
                // dst = (dst AND mask) OR src [1] p. 134.
                let file = self.file(bus);
                let mask = self.operand(bus);
                let third = self.operand(bus);
                let src = if immediate {
                    third
                } else {
                    self.load(bus, third.into(), Access::File)
                };
                let value = (self.load(bus, file, Access::File) & mask) | src;
                self.store(bus, file, value, Access::File);
                if immediate { 8 } else { 9 }
            }
            (M::Incw | M::Decw, S::FilePair) => {
                let file = self.file(bus);
                let value = self.load_word(bus, file, Access::File);
                let down = entry.mnemonic == M::Decw;
                let ps1 = self.state.registers.ps1;
                let (value, ps1) = alu::step(Width::Word, value, down, ps1);
                self.state.registers.ps1 = ps1;
                self.store_word(bus, file, value, Access::File);
                8
            }
            (M::Pushw, S::FilePair) => {
                let cycles = self.stack_cycles(9, 12);
                let file = self.file(bus);
                let value = self.load_word(bus, file, Access::File);
                self.push_word(bus, value);
                cycles
            }
            (M::Popw, S::FilePair) => {
                let cycles = self.stack_cycles(13, 12);
                let file = self.file(bus);
                let value = self.pop_word(bus);
                self.store_word(bus, file, value, Access::File);
                cycles
            }
            (M::Exts, S::FilePair) => {
                // The low byte's sign fills the high byte.
                let file = self.file(bus);
                let low = self.load(bus, file.wrapping_add(1), Access::File);
                let high = if low & 0x80 == 0 { 0 } else { 0xff };
                self.store(bus, file, high, Access::File);
                6
            }
            (M::Mult, S::FileIntoPair | S::ImmIntoPair) => {
                // The low byte of the destination pair is a factor and
                // the pair takes the product.
                let first = self.operand(bus);
                let pair = self.file(bus);
                let src = if entry.shape == S::ImmIntoPair {
                    first
                } else {
                    self.load(bus, first.into(), Access::File)
                };
                let factor = self.load(bus, pair | 1, Access::File);
                let product = u16::from(factor) * u16::from(src);
                self.store_word(bus, pair, product, Access::File);
                self.set_flag(flag::Z, product == 0);
                self.set_flag(flag::V, false);
                24
            }
            (M::Div, S::FilePairPair | S::ImmIntoPair) => {
                // The divisor is one byte: the immediate, or the low byte
                // of the source pair, whose high byte takes the remainder.
                let first = self.operand(bus);
                let pair = self.file(bus);
                let immediate = entry.shape == S::ImmIntoPair;
                let divisor = if immediate {
                    first
                } else {
                    self.load(bus, u16::from(first) + 1, Access::File)
                };
                let dividend = self.load_word(bus, pair, Access::File);
                let outcome = dividend
                    .checked_div(divisor.into())
                    .zip(dividend.checked_rem(divisor.into()));
                if let Some((quotient, remainder)) = outcome {
                    if !immediate {
                        let [remainder, _] = remainder.to_le_bytes();
                        self.store(bus, first.into(), remainder, Access::File);
                    }
                    self.store_word(bus, pair, quotient, Access::File);
                }
                self.set_flag(flag::Z, outcome.is_some_and(|(quotient, _)| quotient == 0));
                self.set_flag(flag::V, outcome.is_none());
                if immediate { 44 } else { 47 }
            }
            (M::Group, S::UnaryIndirect) => {
                let operand = self.operand(bus);
                if operand >> 6 != 0 {
                    return None;
                }
                let operation = UNARY[usize::from(((opcode & 1) << 3) | (operand & 7))];
                let target = self.register(bus, middle(operand));
                self.unary_operation(bus, operation, target.into(), Access::Data)?;
                self.unary_indirect_cycles(operation)
            }
            (operation, S::File) => {
                let file = self.file(bus);
                self.unary_operation(bus, operation, file, Access::File)?
            }
            (operation, S::FilePairPair) => {
                let src = self.file(bus);
                let dst = self.file(bus);
                let src = self.load_word(bus, src, Access::File);
                self.word_operation(bus, operation, dst, src)?;
                match operation {
                    M::Cmpw => 9,
                    M::Andw | M::Orw | M::Xorw => 14,
                    _ => 10,
                }
            }
            (operation, S::FilePairImm16) => {
                let dst = self.file(bus);
                let src = self.fetch_word(bus);
                self.word_operation(bus, operation, dst, src)?;
                match operation {
                    M::Cmpw => 9,
                    M::Andw | M::Orw | M::Xorw => 13,
                    _ => 10,
                }
            }
            (operation, S::RegMemory { .. } | S::RegPairMemory { .. }) => {
                let operand = self.operand(bus);
                let paired = matches!(entry.shape, S::RegPairMemory { .. });
                let target = if paired {
                    self.through_pair(bus, operand, 1)
                } else {
                    self.through_register(bus, operand)
                };
                let register = middle(operand);
                let store = matches!(
                    entry.shape,
                    S::RegMemory { store: true } | S::RegPairMemory { store: true }
                );
                let cycles = if store {
                    let value = self.register(bus, register);
                    self.store(bus, target, value, Access::Data);
                    REG_STORE
                } else {
                    let value = self.load(bus, target, Access::Data);
                    let cell = u16::from(register);
                    if operation == M::Mov {
                        self.store(bus, cell, value, Access::Register);
                        REG_LOAD
                    } else {
                        self.byte_operation(bus, operation, cell, Access::Register, value)?;
                        REG_ALU
                    }
                };
                let cycles = if paired { PAIR_BYTE } else { cycles };
                cycles.of(operand)
            }
            (operation, S::MemoryImm) => {
                let operand = self.operand(bus);
                let target = self.through_register(bus, operand);
                let value = self.operand(bus);
                if operation == M::Mov {
                    self.store(bus, target, value, Access::Data);
                    IMM_MOVE.of(operand)
                } else {
                    self.byte_operation(bus, operation, target, Access::Data, value)?;
                    IMM_COMPARE.of(operand)
                }
            }
            (operation, S::RegReg) => {
                let operand = self.operand(bus);
                // Neither source gives bits 7..6 a meaning in this row.
                if operand >> 6 != 0 {
                    return None;
                }
                let src = self.register(bus, operand & 7);
                let dst = u16::from(middle(operand));
                self.byte_operation(bus, operation, dst, Access::Register, src)?;
                5
            }
            (operation, S::FileFile) => {
                let src = self.file(bus);
                let dst = self.file(bus);
                let src = self.load(bus, src, Access::File);
                self.byte_operation(bus, operation, dst, Access::File, src)?;
                6
            }
            (operation, S::ImmFile) => {
                let src = self.operand(bus);
                let dst = self.file(bus);
                self.byte_operation(bus, operation, dst, Access::File, src)?;
                6
            }
            _ => return None,
        };
        Some(cycles)
    }
}
