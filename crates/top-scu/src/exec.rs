// SPDX-License-Identifier: MPL-2.0
//! Execution of SCU DSP programs, one instruction at a time.
//!
//! Page numbers are the printed ones of the SCU User's Manual, reference 1
//! of the [`dsp`](super::dsp) module.
//!
//! ## Rules
//!
//! 1. **Parallel fields.** The ALU, X-bus, Y-bus and D1-bus fields of an
//!    operation command run at the same time (p. 91), so every field sees the
//!    registers and page counters as they were before the instruction.
//! 2. **ALU.** AND, OR, XOR, ADD, SUB and the shifts work on `ACL` and `PL`
//!    and give 32 bits; AD2 adds the 48-bit `AC` and `P`. S and Z follow the
//!    result. C is cleared by the logical operations, is the carry or borrow
//!    of the additions and SUB, and the bit shifted out of the shifts; RL8
//!    puts input bit 24 in it (pp. 94 to 104). ADD, SUB and AD2 latch signed
//!    overflow into V until cleared by reading PPAF (R-07 consensus; pp. 97
//!    to 99 describe V as zero otherwise, U-4832).
//! 3. **Sign extension.** A move to `P` or `A` from data RAM extends the sign
//!    into the upper 16 bits (pp. 109, 115).
//! 4. **Prefetch.** The instruction after a taken jump, a loop bottom or a
//!    move to `PC` has been fetched and still runs (pp. 85, 86). A move to
//!    `PC` saves the address of that instruction in `TOP`, so it runs again
//!    after the subroutine (p. 122).
//! 5. **Loops.** BTM returns to `TOP` while `LOP` is not zero and decrements
//!    `LOP` modulo `1000h`, wrapping zero to `FFFh` without branching (R-07
//!    consensus vs p. 154, U-4832). LPS runs the next instruction `LOP` + 1
//!    times (p. 155).
//! 6. **End.** END and ENDI clear EX, and the program counter stays at the
//!    following address (p. 88). ENDI also sets E. When E was already set no
//!    interrupt is raised (*SCU Final Specifications*, item 26).
//! 7. **DMA.** The instruction sets T0 and the program goes on. Each long
//!    word advances the page counter and the bus address; without the hold
//!    bit `RA0` or `WA0` follows (pp. 87, 88). END does not stop a transfer.
//!    The address add is 0, 1, 2, 4, 8, 16, 32 or 64 (p. 134).
//!
//! ## This model's choices (U-4832)
//!
//! - A page counter moves by one even when several fields increment it.
//! - A D1 store into a data RAM bank read in parallel in the same instruction
//!   (including a D1 move reading and writing the same bank) is suppressed,
//!   along with its own counter increment (R-07 M5–M6/Y3–Y4 for parallel
//!   suppression; D1 self-bank and counter side effects remain U-4832).
//! - A D1-bus write to a register or counter wins over the other fields
//!   (R-07 M5; Ymir and MiSTer protect X, U-4832).
//! - Unused D1 sources supply `FFFF_FFFFh`; unassigned D1 destinations (8, 9)
//!   discard the write while still advancing the source counter (R-07
//!   consensus).
//! - The upper 16 bits of a 32-bit ALU result are those of `AC`. An ALU field
//!   of 0 or an undefined code passes `AC` through.
//! - A move to `PL` over the D1-bus or by MVI extends the sign as rule 3.
//! - A second DMA instruction waits until T0 is clear.
//! - A transfer count is 8 bits and 0 means 256. A transfer to program RAM
//!   starts at word 0.
//! - Undefined words do nothing.

#![allow(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the DSP reads the same 32 bits as signed and unsigned"
)]

use super::dsp::{
    ALoad, Alu, Condition, D1, D1Source, DATA_PAGES, Destination, DmaCount, DmaRam, DspState,
    Instruction, PLoad, Ram, Transfer, WIDE_MASK, control, decode,
};

/// What one step asks the owner of the DSP to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    None,
    /// ENDI ran: raise the DSP end interrupt.
    EndInterrupt,
    /// A DMA instruction started: move [`DspState::transfer`].
    Transfer,
}

/// Result of the ALU field: 48 bits and the flags it writes.
struct AluResult {
    value: u64,
    flags: u32,
    /// Which flags the operation writes.
    written: u32,
}

const ACH_MASK: u64 = WIDE_MASK & !0xFFFF_FFFF;
const SIGN_48: u64 = 1 << 47;

/// The low 32 bits of a 48-bit register.
#[allow(
    clippy::cast_possible_truncation,
    reason = "taking the low half is the intent"
)]
const fn low(value: u64) -> u32 {
    value as u32
}

/// A 32-bit value extended to 48 bits.
fn extend(value: u32) -> u64 {
    let upper = if value & 0x8000_0000 == 0 {
        0
    } else {
        ACH_MASK
    };
    upper | u64::from(value)
}

const fn flag(set: bool, bit: u32) -> u32 {
    if set { bit } else { 0 }
}

/// Rules 1 and 2 of the module header. Signed overflow latches V until PPAF
/// read rather than clearing it on non-overflowing arithmetic (R-07 consensus).
fn alu(operation: Alu, ac: u64, p: u64) -> AluResult {
    let (a, b) = (low(ac), low(p));
    let written = control::S | control::Z | control::C;
    let (result, carry, overflow) = match operation {
        Alu::Nop | Alu::Undefined(_) => {
            return AluResult {
                value: ac,
                flags: 0,
                written: 0,
            };
        }
        Alu::Ad2 => {
            let sum = ac + p;
            let value = sum & WIDE_MASK;
            let overflow = !(ac ^ p) & (ac ^ value) & SIGN_48 != 0;
            return AluResult {
                value,
                flags: flag(value & SIGN_48 != 0, control::S)
                    | flag(value == 0, control::Z)
                    | flag(sum > WIDE_MASK, control::C)
                    | flag(overflow, control::V),
                written,
            };
        }
        Alu::And => (a & b, false, false),
        Alu::Or => (a | b, false, false),
        Alu::Xor => (a ^ b, false, false),
        Alu::Add => {
            let (sum, carry) = a.overflowing_add(b);
            let overflow = !(a ^ b) & (a ^ sum) & 0x8000_0000 != 0;
            (sum, carry, overflow)
        }
        Alu::Sub => {
            let (difference, borrow) = a.overflowing_sub(b);
            let overflow = (a ^ b) & (a ^ difference) & 0x8000_0000 != 0;
            (difference, borrow, overflow)
        }
        Alu::Sr => (a >> 1 | a & 0x8000_0000, a & 1 != 0, false),
        Alu::Rr => (a.rotate_right(1), a & 1 != 0, false),
        Alu::Sl => (a << 1, a & 0x8000_0000 != 0, false),
        Alu::Rl => (a.rotate_left(1), a & 0x8000_0000 != 0, false),
        Alu::Rl8 => (a.rotate_left(8), a & 0x0100_0000 != 0, false),
    };
    AluResult {
        value: ac & ACH_MASK | u64::from(result),
        flags: flag(result & 0x8000_0000 != 0, control::S)
            | flag(result == 0, control::Z)
            | flag(carry, control::C)
            | flag(overflow, control::V),
        written,
    }
}

/// `RX * RY`, signed, low 48 bits.
fn multiply(rx: u32, ry: u32) -> u64 {
    let product = i64::from(rx as i32) * i64::from(ry as i32);
    product as u64 & WIDE_MASK
}

/// Page counters to increment at the end of an instruction, by page.
type Increments = [bool; DATA_PAGES];

impl DspState {
    /// Run one instruction if the DSP is executing and not paused, or if a
    /// single step was requested.
    pub fn step(&mut self) -> Event {
        if self.executing() {
            if self.paused {
                return Event::None;
            }
        } else if !self.step {
            return Event::None;
        }
        self.step = false;
        let instruction = decode(self.program[usize::from(self.pc)]);
        if matches!(instruction, Instruction::Dma { .. }) && self.transferring() {
            return Event::None;
        }
        if self.repeat && self.lop != 0 {
            self.lop -= 1;
        } else {
            self.repeat = false;
            self.pc = self.pc.wrapping_add(1);
        }
        if self.branch {
            // The instruction being run is the prefetched one (rule 4).
            self.branch = false;
            self.pc = self.branch_target;
        }
        self.run(instruction)
    }

    /// Every field holds a value its register can hold.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.lop <= 0x0FFF
            && self.ct.iter().all(|counter| *counter <= 0x3F)
            && self.p <= WIDE_MASK
            && self.ac <= WIDE_MASK
            && self.flags & !control::FLAGS == 0
            && self.transfer.ram <= 4
            && self.transfer.remaining <= 256
            && self.transferring() == (self.transfer.remaining != 0)
    }

    /// A DMA instruction is in progress (T0).
    #[must_use]
    pub const fn transferring(&self) -> bool {
        self.flags & control::T0 != 0
    }

    fn run(&mut self, instruction: Instruction) -> Event {
        match instruction {
            Instruction::Operation { .. } => {
                self.operate(instruction);
                Event::None
            }
            Instruction::LoadImmediate {
                destination,
                condition,
                value,
            } => {
                if self.holds(condition) {
                    let value = value as u32;
                    if let Destination::Mc(page) = destination {
                        let mut increments = [false; DATA_PAGES];
                        self.store(page, value, &mut increments);
                        self.advance(increments);
                    } else {
                        self.write_register(destination, value);
                    }
                }
                Event::None
            }
            Instruction::Dma {
                add,
                hold,
                to_bus,
                ram,
                count,
            } => self.start_transfer(add, hold, to_bus, ram, count),
            Instruction::Jump { condition, address } => {
                if self.holds(condition) {
                    self.jump(address);
                }
                Event::None
            }
            Instruction::LoopBottom => {
                let branch = self.lop != 0;
                self.lop = self.lop.wrapping_sub(1) & 0x0FFF;
                if branch {
                    self.jump(self.top);
                }
                Event::None
            }
            Instruction::LoopSingle => {
                self.repeat = true;
                Event::None
            }
            Instruction::End { interrupt } => {
                self.flags &= !control::EXECUTE;
                self.repeat = false;
                let raised = interrupt && self.flags & control::E == 0;
                if interrupt {
                    self.flags |= control::E;
                }
                if raised {
                    Event::EndInterrupt
                } else {
                    Event::None
                }
            }
            Instruction::Undefined(_) => Event::None,
        }
    }

    /// An operation command. Any other instruction does nothing here.
    fn operate(&mut self, instruction: Instruction) {
        let Instruction::Operation {
            alu: operation,
            load_x,
            p,
            x_source,
            load_y,
            a,
            y_source,
            d1,
        } = instruction
        else {
            return;
        };
        // Every read comes first, so that no field sees another one's write.
        let mut increments = [false; DATA_PAGES];
        let mut read_banks = [false; DATA_PAGES];
        let result = alu(operation, self.ac, self.p);
        let product = multiply(self.rx, self.ry);
        let x_word = if load_x || p == PLoad::Source {
            self.fetch(x_source, &mut increments, &mut read_banks)
        } else {
            0
        };
        let y_word = if load_y || a == ALoad::Source {
            self.fetch(y_source, &mut increments, &mut read_banks)
        } else {
            0
        };
        let moved = match d1 {
            D1::None | D1::Undefined => None,
            D1::Immediate { destination, value } => Some((destination, i32::from(value) as u32)),
            D1::Move {
                destination,
                source,
            } => Some((
                destination,
                self.d1_source(source, result.value, &mut increments, &mut read_banks),
            )),
        };
        if load_x {
            self.rx = x_word;
        }
        match p {
            PLoad::None => {}
            PLoad::Multiplier => self.p = product,
            PLoad::Source => self.p = extend(x_word),
        }
        if load_y {
            self.ry = y_word;
        }
        match a {
            ALoad::None => {}
            ALoad::Clear => self.ac = 0,
            ALoad::Alu => self.ac = result.value,
            ALoad::Source => self.ac = extend(y_word),
        }
        self.flags = self.flags & !result.written | result.flags;
        if let Some((Destination::Mc(page), value)) = moved
            && !read_banks[usize::from(page & 3)]
        {
            self.store(page, value, &mut increments);
        }
        self.advance(increments);
        // A write to a counter comes after the increments and wins.
        if let Some((destination, value)) = moved {
            self.write_register(destination, value);
        }
    }

    fn jump(&mut self, address: u8) {
        self.branch = true;
        self.branch_target = address;
    }

    /// The word a RAM operand selects; notes the bank read and any increment.
    fn fetch(
        &self,
        operand: Ram,
        increments: &mut Increments,
        read_banks: &mut [bool; DATA_PAGES],
    ) -> u32 {
        let page = usize::from(operand.page & 3);
        read_banks[page] = true;
        increments[page] |= operand.increment;
        self.data[page][usize::from(self.ct[page] & 0x3F)]
    }

    fn store(&mut self, page: u8, value: u32, increments: &mut Increments) {
        let page = usize::from(page & 3);
        increments[page] = true;
        self.data[page][usize::from(self.ct[page] & 0x3F)] = value;
    }

    fn advance(&mut self, increments: Increments) {
        for (counter, increment) in self.ct.iter_mut().zip(increments) {
            *counter = (*counter + u8::from(increment)) & 0x3F;
        }
    }

    fn d1_source(
        &self,
        source: D1Source,
        alu: u64,
        increments: &mut Increments,
        read_banks: &mut [bool; DATA_PAGES],
    ) -> u32 {
        match source {
            D1Source::Ram(operand) => self.fetch(operand, increments, read_banks),
            D1Source::AluLow => low(alu),
            D1Source::AluHigh => low(alu >> 16),
            D1Source::Undefined(_) => u32::MAX,
        }
    }

    /// Write a destination other than data RAM, which the caller has done.
    fn write_register(&mut self, destination: Destination, value: u32) {
        let byte = value.to_be_bytes()[3];
        match destination {
            Destination::Mc(_) | Destination::Undefined(_) => {}
            Destination::Rx => self.rx = value,
            Destination::Pl => self.p = extend(value),
            Destination::Ra0 => self.ra0 = value,
            Destination::Wa0 => self.wa0 = value,
            Destination::Lop => {
                let bytes = value.to_be_bytes();
                self.lop = u16::from_be_bytes([bytes[2], bytes[3]]) & 0x0FFF;
            }
            Destination::Top => self.top = byte,
            Destination::Ct(page) => self.ct[usize::from(page & 3)] = byte & 0x3F,
            Destination::Pc => {
                self.top = self.pc;
                self.jump(byte);
            }
        }
    }

    fn holds(&self, condition: Option<Condition>) -> bool {
        condition.is_none_or(|condition| {
            let selected = flag(condition.flags & 8 != 0, control::T0)
                | flag(condition.flags & 4 != 0, control::C)
                | flag(condition.flags & 2 != 0, control::S)
                | flag(condition.flags & 1 != 0, control::Z);
            (self.flags & selected != 0) == condition.when_set
        })
    }

    fn start_transfer(
        &mut self,
        add: u8,
        hold: bool,
        to_bus: bool,
        ram: DmaRam,
        count: DmaCount,
    ) -> Event {
        let mut increments = [false; DATA_PAGES];
        let count = match count {
            DmaCount::Immediate(count) => count,
            DmaCount::Ram(operand) => self
                .fetch(operand, &mut increments, &mut [false; DATA_PAGES])
                .to_be_bytes()[3],
        };
        self.advance(increments);
        let ram = match ram {
            DmaRam::Page(page) => page & 3,
            DmaRam::Program if !to_bus => 4,
            DmaRam::Program | DmaRam::Undefined(_) => return Event::None,
        };
        self.flags |= control::T0;
        self.transfer = Transfer {
            address: if to_bus { self.wa0 } else { self.ra0 },
            add: if add == 0 { 0 } else { 1 << (add - 1) },
            hold,
            to_bus,
            ram,
            program_word: 0,
            remaining: if count == 0 { 256 } else { u16::from(count) },
        };
        Event::Transfer
    }

    /// The next long word of a transfer to the bus, which advances it, or
    /// `None` when no transfer in that direction is in progress.
    pub fn transfer_read(&mut self) -> Option<u32> {
        if !self.transferring() || !self.transfer.to_bus {
            return None;
        }
        let page = usize::from(self.transfer.ram & 3);
        let value = self.data[page][usize::from(self.ct[page] & 0x3F)];
        self.transfer_advance();
        Some(value)
    }

    /// Store the next long word of a transfer from the bus and advance it.
    /// Returns `false` when no transfer in that direction is in progress.
    pub fn transfer_write(&mut self, value: u32) -> bool {
        if !self.transferring() || self.transfer.to_bus {
            return false;
        }
        if self.transfer.ram == 4 {
            self.program[usize::from(self.transfer.program_word)] = value;
        } else {
            let page = usize::from(self.transfer.ram & 3);
            self.data[page][usize::from(self.ct[page] & 0x3F)] = value;
        }
        self.transfer_advance();
        true
    }

    fn transfer_advance(&mut self) {
        let t = &mut self.transfer;
        if t.ram == 4 {
            t.program_word = t.program_word.wrapping_add(1);
        } else {
            let counter = &mut self.ct[usize::from(t.ram & 3)];
            *counter = (*counter + 1) & 0x3F;
        }
        t.address = t.address.wrapping_add(u32::from(t.add));
        if !t.hold {
            if t.to_bus {
                self.wa0 = t.address;
            } else {
                self.ra0 = t.address;
            }
        }
        t.remaining = t.remaining.saturating_sub(1);
        if t.remaining == 0 {
            self.flags &= !control::T0;
        }
    }
}
