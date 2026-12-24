// SPDX-License-Identifier: MPL-2.0
//! One instruction per step (crate header, quirks 5 to 8).
//!
//! Only forms whose operand layout the notes \[2] state without a doubt
//! are executed. Every other form returns [`Step::Unsupported`] with the
//! program counter back on its opcode: the core never guesses an encoding.

use crate::{
    alu,
    bus::{Access, Bus},
    state::{PORT_BASE, SHORT_CALL_BASE, Sm85, Standby, flag},
    table::{Entry, Evidence, Mnemonic, Mode, Shape, TABLE, pair_register},
};

/// What a call to [`Sm85::step`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Step {
    /// The instruction ran. Its cycle count is not known (U-4421).
    Done { opcode: u8 },
    /// The core is in HALT or STOP and executed nothing.
    Standby(Standby),
    /// The byte is no instruction. The program counter is on it. The
    /// board raises the illegal-instruction interrupt; which address the
    /// core pushes for it is U-4425.
    Illegal { opcode: u8 },
    /// The form is not established (U-4422) or not written yet. The
    /// program counter is on its opcode and the core's state is unchanged.
    /// The board saw the reads made before the form was refused.
    Unsupported { opcode: u8 },
}

fn relative(pc: u16, offset: u8) -> u16 {
    pc.wrapping_add_signed(i16::from(i8::from_ne_bytes([offset])))
}

impl Sm85 {
    /// Execute one instruction.
    ///
    /// Accesses reach the bus in the order written here. The order inside
    /// an instruction is not documented; it becomes a contract only after
    /// the reference read.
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
        if entry.evidence == Evidence::Notes && self.execute(bus, opcode, entry) {
            Step::Done { opcode }
        } else {
            self.state.registers.pc = start;
            Step::Unsupported { opcode }
        }
    }

    fn set_flag(&mut self, mask: u8, on: bool) {
        let ps1 = &mut self.state.registers.ps1;
        *ps1 = if on { *ps1 | mask } else { *ps1 & !mask };
    }

    /// Run a byte operation of [`crate::table::ALU`] on a destination
    /// address. Returns false for any other mnemonic.
    fn alu_at<B: Bus>(
        &mut self,
        bus: &mut B,
        operation: Mnemonic,
        address: u16,
        access: Access,
        src: u8,
    ) -> bool {
        let dst = self.load(bus, address, access);
        let Some(outcome) = alu::byte(operation, dst, src, self.state.registers.ps1) else {
            return false;
        };
        self.state.registers.ps1 = outcome.ps1;
        if outcome.store {
            self.store(bus, address, outcome.value, access);
        }
        true
    }

    /// Read a word, high byte at the lower address: the layout of a word
    /// in the register file \[1] Fig. 1.
    fn load_pair<B: Bus>(&self, bus: &mut B, address: u16, access: Access) -> u16 {
        let high = self.load(bus, address, access);
        let low = self.load(bus, address.wrapping_add(1), access);
        u16::from_be_bytes([high, low])
    }

    fn store_pair<B: Bus>(&mut self, bus: &mut B, address: u16, value: u16, access: Access) {
        let [high, low] = value.to_be_bytes();
        self.store(bus, address, high, access);
        self.store(bus, address.wrapping_add(1), low, access);
    }

    /// Returns false, having changed nothing but the program counter, for
    /// a form this function does not execute.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per operand shape keeps the executor comparable with the table"
    )]
    fn execute<B: Bus>(&mut self, bus: &mut B, opcode: u8, entry: Entry) -> bool {
        use Mnemonic as M;
        use Shape as S;
        let low3 = opcode & 7;
        match (entry.mnemonic, entry.shape) {
            (M::Nop, S::Implied) => {}
            (M::Clrc, S::Implied) => self.set_flag(flag::C, false),
            (M::Setc, S::Implied) => self.set_flag(flag::C, true),
            (M::Comc, S::Implied) => self.state.registers.ps1 ^= flag::C,
            (M::Ei, S::Implied) => self.set_flag(flag::I, true),
            (M::Di, S::Implied) => self.set_flag(flag::I, false),
            (M::Halt, S::Implied) => self.state.standby = Standby::Halted,
            (M::Stop, S::Implied) => self.state.standby = Standby::Stopped,
            (M::Ret, S::Implied) => self.state.registers.pc = self.pop_word(bus),
            (M::Iret, S::Implied) => {
                // PS1 first, then PC [1] p. 135.
                self.state.registers.ps1 = self.pop(bus);
                self.state.registers.pc = self.pop_word(bus);
            }
            (M::Call, S::Absolute) => {
                let target = self.fetch_word(bus);
                let next = self.state.registers.pc;
                self.push_word(bus, next);
                self.state.registers.pc = target;
            }
            (M::Cals, S::ShortCall) => {
                let low = self.fetch(bus, Access::Operand);
                let next = self.state.registers.pc;
                self.push_word(bus, next);
                self.state.registers.pc =
                    SHORT_CALL_BASE | (u16::from(opcode & 15) << 8) | u16::from(low);
            }
            (M::Jmp, S::ConditionAbsolute) => {
                let target = self.fetch_word(bus);
                if self.condition(opcode & 15) {
                    self.state.registers.pc = target;
                }
            }
            (M::Br, S::ConditionRelative) => {
                // The offset counts from the next instruction: `inferred`
                // from the range the data book gives (U-4423).
                let offset = self.fetch(bus, Access::Operand);
                if self.condition(opcode & 15) {
                    self.state.registers.pc = relative(self.state.registers.pc, offset);
                }
            }
            (M::Dbnz, S::RegRelative) => {
                let offset = self.fetch(bus, Access::Operand);
                let address = self.register_address(low3);
                let value = self.load(bus, address, Access::Register).wrapping_sub(1);
                self.store(bus, address, value, Access::Register);
                if value != 0 {
                    self.state.registers.pc = relative(self.state.registers.pc, offset);
                }
            }
            // Moves leave PS1 alone here. The data book has no flag table
            // (U-4423).
            (M::Mov, S::RegImm) => {
                let value = self.fetch(bus, Access::Operand);
                let address = self.register_address(low3);
                self.store(bus, address, value, Access::Register);
            }
            (M::Mov, S::PortImm) => {
                let value = self.fetch(bus, Access::Operand);
                self.store(bus, PORT_BASE + u16::from(low3), value, Access::File);
            }
            (M::Mov, S::Ps0Imm) => {
                self.state.registers.ps0 = self.fetch(bus, Access::Operand);
            }
            (M::Mov, S::RegFile { store: false }) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load(bus, file, Access::File);
                let address = self.register_address(low3);
                self.store(bus, address, value, Access::Register);
            }
            (M::Mov, S::RegFile { store: true }) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let address = self.register_address(low3);
                let value = self.load(bus, address, Access::Register);
                self.store(bus, file, value, Access::File);
            }
            (M::Mov, S::FileFile) => {
                let src = u16::from(self.fetch(bus, Access::Operand));
                let dst = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load(bus, src, Access::File);
                self.store(bus, dst, value, Access::File);
            }
            (M::Mov, S::ImmFile) => {
                let value = self.fetch(bus, Access::Operand);
                let dst = u16::from(self.fetch(bus, Access::Operand));
                self.store(bus, dst, value, Access::File);
            }
            (M::Movw, S::PairImm16) => {
                let high = self.fetch(bus, Access::Operand);
                let low = self.fetch(bus, Access::Operand);
                let address = self.register_address(pair_register(low3));
                self.store(bus, address, high, Access::Register);
                self.store(bus, address.wrapping_add(1), low, Access::Register);
            }
            (M::Clr, S::File) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                self.store(bus, file, 0, Access::File);
            }
            (M::Push, S::File) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load(bus, file, Access::File);
                self.push(bus, value);
            }
            (M::Pop, S::File) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.pop(bus);
                self.store(bus, file, value, Access::File);
            }
            (M::Bclr | M::Bset, S::FileBit) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load(bus, file, Access::File);
                let mask = 1u8 << low3;
                let value = if entry.mnemonic == M::Bset {
                    value | mask
                } else {
                    value & !mask
                };
                self.store(bus, file, value, Access::File);
            }
            // INCW and DECW change no flag here (`inferred`, U-4423).
            (M::Incw | M::Decw, S::FilePair) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load_pair(bus, file, Access::File);
                let value = if entry.mnemonic == M::Incw {
                    value.wrapping_add(1)
                } else {
                    value.wrapping_sub(1)
                };
                self.store_pair(bus, file, value, Access::File);
            }
            (M::Pushw, S::FilePair) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load_pair(bus, file, Access::File);
                self.push_word(bus, value);
            }
            (M::Popw, S::FilePair) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.pop_word(bus);
                self.store_pair(bus, file, value, Access::File);
            }
            (M::Exts, S::FilePair) => {
                // The low byte's sign fills the high byte (`inferred` from
                // "sign-extend" on a pair, U-4423).
                let file = u16::from(self.fetch(bus, Access::Operand));
                let low = self.load(bus, file.wrapping_add(1), Access::File);
                let high = if low & 0x80 == 0 { 0 } else { 0xff };
                self.store(bus, file, high, Access::File);
            }
            (M::Movw, S::FilePairPair) => {
                let src = u16::from(self.fetch(bus, Access::Operand));
                let dst = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load_pair(bus, src, Access::File);
                self.store_pair(bus, dst, value, Access::File);
            }
            (M::Movw, S::FilePairImm16) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.fetch_word(bus);
                self.store_pair(bus, file, value, Access::File);
            }
            (M::Movm, S::Masked { immediate }) => {
                // dst = (dst AND mask) OR src [1] p. 134.
                let file = u16::from(self.fetch(bus, Access::Operand));
                let mask = self.fetch(bus, Access::Operand);
                let third = self.fetch(bus, Access::Operand);
                let src = if immediate {
                    third
                } else {
                    self.load(bus, u16::from(third), Access::File)
                };
                let value = (self.load(bus, file, Access::File) & mask) | src;
                self.store(bus, file, value, Access::File);
            }
            (M::Btst, S::FileImm) => {
                // AND for the flags only [1] p. 135. Z and S follow the
                // result; whether B is involved is not documented (U-4423).
                let file = u16::from(self.fetch(bus, Access::Operand));
                let mask = self.fetch(bus, Access::Operand);
                let value = self.load(bus, file, Access::File);
                let Some(outcome) = alu::byte(M::And, value, mask, self.state.registers.ps1) else {
                    return false;
                };
                self.state.registers.ps1 = outcome.ps1;
            }
            (operation, S::FilePairPair) => {
                let src_file = u16::from(self.fetch(bus, Access::Operand));
                let dst_file = u16::from(self.fetch(bus, Access::Operand));
                let src = self.load_pair(bus, src_file, Access::File);
                let dst = self.load_pair(bus, dst_file, Access::File);
                // DIV shares this shape and is not written: its operand
                // widths are ambiguous in the data book (U-4423).
                let Some(outcome) = alu::word(operation, dst, src, self.state.registers.ps1) else {
                    return false;
                };
                self.state.registers.ps1 = outcome.ps1;
                if outcome.store {
                    self.store_pair(bus, dst_file, outcome.value, Access::File);
                }
            }
            (operation, S::File) => {
                let file = u16::from(self.fetch(bus, Access::Operand));
                let value = self.load(bus, file, Access::File);
                let Some((value, ps1)) = alu::unary(operation, value, self.state.registers.ps1)
                else {
                    return false;
                };
                self.state.registers.ps1 = ps1;
                self.store(bus, file, value, Access::File);
            }
            (operation, S::RegMemory { store }) => {
                let operand = self.fetch(bus, Access::Operand);
                let pointer = self.register_address(operand & 7);
                let register = self.register_address((operand >> 3) & 7);
                let mode = Mode::from_operand(operand);
                // R0 cannot index [1] p. 77. What the encoding does then
                // is not documented (U-4422).
                if mode == Mode::Indexed && operand.trailing_zeros() >= 3 {
                    return false;
                }
                let base = self.load(bus, pointer, Access::Register);
                // The pointer is one byte, so the target is in page zero
                // [1] Table 2, and the index wraps inside it.
                let target = match mode {
                    Mode::Indirect => base,
                    Mode::PostIncrement => {
                        self.store(bus, pointer, base.wrapping_add(1), Access::Register);
                        base
                    }
                    Mode::PreDecrement => {
                        let moved = base.wrapping_sub(1);
                        self.store(bus, pointer, moved, Access::Register);
                        moved
                    }
                    Mode::Indexed => base.wrapping_add(self.fetch(bus, Access::Operand)),
                };
                let target = u16::from(target);
                if operation != M::Mov {
                    let src = self.load(bus, target, Access::Data);
                    return self.alu_at(bus, operation, register, Access::Register, src);
                }
                if store {
                    let value = self.load(bus, register, Access::Register);
                    self.store(bus, target, value, Access::Data);
                } else {
                    let value = self.load(bus, target, Access::Data);
                    self.store(bus, register, value, Access::Register);
                }
            }
            // Rows 30..3C go through a register pair. The notes [2] show
            // only the plain indirect mode for them, so a mode field other
            // than zero is refused (U-4422). A word in memory is taken
            // high byte first, like a word in the register file
            // (`inferred`, U-4423).
            (operation, S::RegPairMemory { store }) => {
                let operand = self.fetch(bus, Access::Operand);
                if Mode::from_operand(operand) != Mode::Indirect {
                    return false;
                }
                let pointer = self.register_address(pair_register(operand & 7));
                let register = self.register_address((operand >> 3) & 7);
                let target = self.load_pair(bus, pointer, Access::Register);
                if operation != M::Mov {
                    let src = self.load(bus, target, Access::Data);
                    return self.alu_at(bus, operation, register, Access::Register, src);
                }
                if store {
                    let value = self.load(bus, register, Access::Register);
                    self.store(bus, target, value, Access::Data);
                } else {
                    let value = self.load(bus, target, Access::Data);
                    self.store(bus, register, value, Access::Register);
                }
            }
            (M::Movw, S::PairPairMemory { store }) => {
                let operand = self.fetch(bus, Access::Operand);
                if Mode::from_operand(operand) != Mode::Indirect {
                    return false;
                }
                let upper = self.register_address(pair_register((operand >> 3) & 7));
                let lower = self.register_address(pair_register(operand & 7));
                if store {
                    // 3B: the pair in bits 5..3 points and the pair in
                    // bits 2..0 is the source.
                    let target = self.load_pair(bus, upper, Access::Register);
                    let value = self.load_pair(bus, lower, Access::Register);
                    self.store_pair(bus, target, value, Access::Data);
                } else {
                    // 3A: the pair in bits 2..0 points and the pair in
                    // bits 5..3 is the destination.
                    let target = self.load_pair(bus, lower, Access::Register);
                    let value = self.load_pair(bus, target, Access::Data);
                    self.store_pair(bus, upper, value, Access::Register);
                }
            }
            (M::Movw, S::PairPair) => {
                let operand = self.fetch(bus, Access::Operand);
                // The notes call a mode field other than zero illegal here.
                if operand & 0xc0 != 0 {
                    return false;
                }
                let dst = self.register_address(pair_register((operand >> 3) & 7));
                let src = self.register_address(pair_register(operand & 7));
                let value = self.load_pair(bus, src, Access::Register);
                self.store_pair(bus, dst, value, Access::Register);
            }
            (operation, S::RegReg) => {
                let operand = self.fetch(bus, Access::Operand);
                // Bits 7..6 of the operand byte are not described for
                // this row; anything but zero is refused (U-4422).
                if operand & 0xc0 != 0 {
                    return false;
                }
                let src_address = self.register_address(operand & 7);
                let src = self.load(bus, src_address, Access::Register);
                let dst_address = self.register_address((operand >> 3) & 7);
                return self.alu_at(bus, operation, dst_address, Access::Register, src);
            }
            (operation, S::FileFile) => {
                let src_file = u16::from(self.fetch(bus, Access::Operand));
                let dst_file = u16::from(self.fetch(bus, Access::Operand));
                let src = self.load(bus, src_file, Access::File);
                return self.alu_at(bus, operation, dst_file, Access::File, src);
            }
            (operation, S::ImmFile) => {
                let src = self.fetch(bus, Access::Operand);
                let dst_file = u16::from(self.fetch(bus, Access::Operand));
                return self.alu_at(bus, operation, dst_file, Access::File, src);
            }
            _ => return false,
        }
        true
    }
}
