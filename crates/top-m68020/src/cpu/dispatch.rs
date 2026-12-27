// SPDX-License-Identifier: MPL-2.0
//! Instruction sequencing between the pipe, the EA resolver and the bus.
//!
//! 1. The operation word and any instruction-specific extension precede
//!    the EA words. The PC-relative base is the address of the EA extension.
//!    A memory-indirect pointer is fetched before the operand. (Official
//!    \[1] §§1.6, 8.2.1–8.2.4 and \[2] §2.2.)
//! 2. Memory bits use one byte. A field starts at a signed bit displacement
//!    and spans up to five bytes. Only the addressed bytes participate.
//!    The bus unit splits each request at the responding port boundary.
//!    (Official \[1] §§5.2.1–5.2.3, 8.2.13–8.2.14 and \[2] pp. 4-33–4-52.)
//! 3. Decimal memory pairs decrement and read the source before forming
//!    the destination. This matters when both refer to the same register.
//!    (Official \[1] §8.2.10 and \[2] pp. 4-2, 4-156–4-157, 4-170, 4-195–4-196.)
//!
//! The saved sequencer has two uses. During resolution it holds the EA
//! words, with the instruction prefix in the operand latch. During execution
//! it holds the instruction words, a step and the result of the last read.
//! A step that opens a transfer records its successor first. No step runs
//! again while the bus waits or splits a transfer (ADR-0057 §5).
//!
//! # Known unknowns
//!
//! - `U-4908` covers timing against Chip RAM arbitration. Internal steps
//!   still use the provisional clock count of the EA resolver.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

mod alu;
mod atomic;
mod control;
mod coprocessor;
mod data_move;
mod modules;
mod system;

use super::{
    BusUnit, Cpu, Effective, Mode, PLACE_DISPATCH, PLACE_UNSUPPORTED, Sequencer, Size, high_word,
    low_word,
};
use crate::decode::{Mnemonic, decode, operand};
use crate::exec_atomic;
use crate::exec_bcd::{execute_bcd, predec};
use crate::exec_bit::{self, MemoryField};
use crate::kernel::bcd;
use crate::second::BitField;

// Execution steps in the six-bit mode latch while the EA resolver is idle.
const FETCH: u8 = 0;
const EXECUTE: u8 = 1;
const READ_OPERAND: u8 = 2;
const READ_DESTINATION: u8 = 3;
const READ_FIFTH: u8 = 4;
const WRITE_FIFTH: u8 = 5;
const RETIRE: u8 = 6;
const JUMP_AFTER_PUSH: u8 = 7;
const WRITE_SECOND: u8 = 8;
const BREAKPOINT_ACK: u8 = 9;
const DRIVE_RESET: u8 = 10;
pub(super) const EXCEPTION_PREFETCH: u8 = 11;
const CPU_READ_BERR: u8 = 12;
const CPU_WRITE_BERR: u8 = 13;
// 14–27 are local to CALLM and RTM.
pub(super) const MASTER_FRAME: u8 = 28;
pub(super) const RESUME_RESPONSE: u8 = 29;

/// Number of words before the EA extensions. Leave an unimplemented
/// instruction in the pipe, including its address.
fn prefix_words(op: u16, mnemonic: Mnemonic) -> Option<u8> {
    use Mnemonic::{
        Abcd, Bcc, Bchg, Bclr, Bfchg, Bfclr, Bfexts, Bfextu, Bfffo, Bfins, Bfset, Bftst, Bra, Bset,
        Bsr, Btst, Callm, Cas, Cas2, Chk, Chk2Cmp2, Clr, Dbcc, Exg, Ext, Extb, Jmp, Jsr, Lea,
        LineF, Link, LinkLong, Move, Movea, MovemToMemory, MovemToRegisters, Movep, Moveq, Nbcd,
        Pack, Pea, Rtd, Rtm, Rtr, Rts, Sbcd, Scc, Swap, Tas, Unlk, Unpk,
    };
    if let Some(size) = alu::size(op, mnemonic) {
        return Some(match mnemonic {
            Mnemonic::Addi
            | Mnemonic::Subi
            | Mnemonic::Cmpi
            | Mnemonic::Andi
            | Mnemonic::Ori
            | Mnemonic::Eori => 2 + u8::from(size == Size::Long),
            Mnemonic::MulLong | Mnemonic::DivLong => 2,
            _ => 1,
        });
    }
    match mnemonic {
        Btst | Bchg | Bclr | Bset => Some(if op & 0x0100 == 0 { 2 } else { 1 }),
        Bra | Bsr | Bcc => Some(match op & 0xff {
            0 => 2,
            0xff => 3,
            _ => 1,
        }),
        Cas2 | LinkLong => Some(3),
        Bftst | Bfextu | Bfchg | Bfexts | Bfclr | Bfffo | Bfset | Bfins | Pack | Unpk | Dbcc
        | Rtd | Link | Cas | Chk2Cmp2 | Callm | MovemToMemory | MovemToRegisters | Movep => Some(2),
        Abcd | Sbcd | Nbcd | Jmp | Jsr | Rts | Rtr | Unlk | Scc | Chk | Tas | Rtm | Move
        | Movea | Moveq | Lea | Pea | Exg | Swap | Ext | Extb | Clr => Some(1),
        LineF => Some(coprocessor::prefix_words(op)),
        _ => system::prefix_words(op, mnemonic),
    }
}

impl Cpu {
    pub(super) fn in_instruction(&self) -> bool {
        self.sequencer.place == PLACE_DISPATCH
            && !matches!(self.sequencer.mode_field, FETCH | EXCEPTION_PREFETCH)
    }

    /// The final grant ends the indivisible sequence. A split write or
    /// the first write of CAS2 must leave RMC asserted.
    pub(super) fn finish_instruction_write(&mut self) {
        if self.sequencer.place == PLACE_DISPATCH && self.sequencer.mode_field == RETIRE {
            self.unlock_rmw();
        }
    }

    /// Take the whole prefix together. Even a full indexed EA then has
    /// all five slots available for displacement words.
    fn fetch_instruction(&mut self) -> bool {
        let Some((op, address)) = self.bus.pipe.peek() else {
            return false;
        };
        let mnemonic = decode(op);
        let Some(count) = prefix_words(op, mnemonic) else {
            return false;
        };
        if !self.registers.supervisor()
            && (system::privileged(mnemonic)
                || (mnemonic == Mnemonic::LineF && coprocessor::privileged(op)))
        {
            self.take_exception(
                crate::exception::Vector::PRIVILEGE,
                crate::exception::Frame::Short,
                address,
                address,
            );
            return true;
        }
        if mnemonic == Mnemonic::Bkpt {
            // Until the board answers, leave the opcode in the pipe.
            self.pending.instruction_address = address;
            self.read_operand(
                u32::from(op & 7) << 2,
                Size::Word,
                crate::bus::FC_CPU,
                BREAKPOINT_ACK,
            );
            return true;
        }
        if self.bus.pipe.filled < count {
            return false;
        }
        if mnemonic != Mnemonic::Rte {
            self.begin_trace(system::writes_sr(mnemonic));
        }
        self.pending.instruction_address = address;
        for index in 0..usize::from(count) {
            let Some((word, pc)) = self.take_word() else {
                return false;
            };
            self.sequencer.words[index] = word;
            self.sequencer.word_addresses[index] = pc;
        }
        let mode = match mnemonic {
            Mnemonic::LineF => coprocessor::restore_mode(op),
            // MOVEM walks the list itself, including an empty mask.
            Mnemonic::MovemToMemory | Mnemonic::MovemToRegisters => data_move::movem_mode(op),
            // Immediate logic on Dn has its entire operand in the prefix.
            // Keep it there: ORI.B #0,D0 has the same all-zero bits as
            // the standalone EA marker in the resolver's operand latch.
            Mnemonic::Andi | Mnemonic::Ori | Mnemonic::Eori => {
                Mode::decode(op).filter(|mode| mode.is_memory())
            }
            _ => operand(mnemonic, op).and(Mode::decode(op)),
        };
        if let Some(mode) = mode {
            let extension = if count >= 2 {
                self.sequencer.words[1]
            } else {
                0
            };
            // A long immediate and a full EA need eight words in total.
            // Save the third prefix word outside the five EA slots.
            if count == 3 {
                self.pending.cas_update = u32::from(self.sequencer.words[2]);
            }
            let size = match mnemonic {
                Mnemonic::Cas => exec_atomic::cas_size(op),
                Mnemonic::Chk2Cmp2 => Size::from_field(op >> 9),
                Mnemonic::Chk => Some(exec_atomic::chk_size(op)),
                Mnemonic::Moves | Mnemonic::Clr => Size::from_field(op >> 6),
                Mnemonic::Move | Mnemonic::Movea => Size::from_move_field(op >> 12),
                Mnemonic::MovemToMemory | Mnemonic::MovemToRegisters => {
                    Some(data_move::list_size(op))
                }
                Mnemonic::LineF
                | Mnemonic::MoveFromSr
                | Mnemonic::MoveFromCcr
                | Mnemonic::MoveToSr
                | Mnemonic::MoveToCcr => Some(Size::Word),
                Mnemonic::Jmp | Mnemonic::Jsr | Mnemonic::Callm | Mnemonic::Lea | Mnemonic::Pea => {
                    Some(Size::Long)
                }
                _ => Some(alu::size(op, mnemonic).unwrap_or(Size::Byte)),
            };
            let Some(size) = size else {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return true;
            };
            self.start_effective_address(mode, size);
            self.sequencer.operand = (u32::from(op) << 16) | u32::from(extension);
        } else {
            self.sequencer.word_count = count;
            self.sequencer.mode_field = EXECUTE;
        }
        true
    }

    /// Standalone address calculations have no prefix and remain available
    /// through [`Cpu::effective`]. Dispatched instructions consume the EA here.
    pub(super) fn resume_instruction(&mut self, prefix: u32) {
        if prefix == 0 {
            return;
        }
        let op = high_word(prefix);
        let Some(count) = prefix_words(op, decode(op)) else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        };
        let pc = self.pending.instruction_address;
        let mut next = Sequencer::idle();
        next.words[0] = op;
        next.words[1] = low_word(prefix);
        next.word_addresses[0] = pc;
        if count >= 2 {
            next.word_addresses[1] = pc.wrapping_add(2);
        }
        if count == 3 {
            next.words[2] = low_word(core::mem::take(&mut self.pending.cas_update));
            next.word_addresses[2] = pc.wrapping_add(4);
        }
        next.word_count = count;
        next.mode_field = EXECUTE;
        next.address = self.sequencer.address;
        if Mode::decode(u16::from(self.sequencer.mode_field)) == Some(Mode::Immediate) {
            next.operand = self.sequencer.operand;
        }
        self.sequencer = next;
    }

    pub(super) fn dispatch(&mut self, level: u8) -> bool {
        if self.registers.stopped {
            return false;
        }
        // A vector fetch needs a full pipe. An empty fetch attempt
        // consumes no clock and must not synchronize a second IPL sample.
        if self.sequencer.mode_field == EXCEPTION_PREFETCH {
            return false;
        }
        if self.sequencer.mode_field == FETCH {
            if self.bus.rmw_lock || !self.fetch_instruction() {
                return false;
            }
            self.sample_ipl(level);
            return true;
        }
        self.sample_ipl(level);
        match self.sequencer.mode_field {
            BREAKPOINT_ACK => {
                // The replacement is part of this instruction. No
                // interrupt or trace boundary between the two opcodes.
                self.bus.pipe.words[0] = low_word(self.sequencer.operand);
                self.sequencer = Sequencer::idle();
            }
            DRIVE_RESET => {
                self.sequencer.operand = self.sequencer.operand.saturating_sub(1);
                if self.sequencer.operand == 0 {
                    self.retire();
                }
            }
            CPU_READ_BERR | CPU_WRITE_BERR | RESUME_RESPONSE => self.tick_unanswered_cycle(),
            RETIRE => self.retire(),
            _ => {
                let op = self.sequencer.words[0];
                let mnemonic = decode(op);
                if let Some(size) = alu::size(op, mnemonic) {
                    self.alu(op, mnemonic, size);
                    return true;
                }
                match mnemonic {
                    Mnemonic::Move | Mnemonic::Movea => self.move_operand(op),
                    Mnemonic::MovemToMemory | Mnemonic::MovemToRegisters => {
                        self.movem(op, mnemonic);
                    }
                    Mnemonic::Movep => self.movep(op),
                    Mnemonic::Moveq
                    | Mnemonic::Lea
                    | Mnemonic::Pea
                    | Mnemonic::Exg
                    | Mnemonic::Swap
                    | Mnemonic::Ext
                    | Mnemonic::Extb
                    | Mnemonic::Clr => self.data_move(op, mnemonic),
                    Mnemonic::Abcd | Mnemonic::Sbcd | Mnemonic::Pack | Mnemonic::Unpk => {
                        self.decimal_pair(op, mnemonic);
                    }
                    Mnemonic::Btst
                    | Mnemonic::Bchg
                    | Mnemonic::Bclr
                    | Mnemonic::Bset
                    | Mnemonic::Nbcd
                    | Mnemonic::Tas => {
                        self.byte_operand(op, mnemonic);
                    }
                    Mnemonic::Bftst
                    | Mnemonic::Bfextu
                    | Mnemonic::Bfchg
                    | Mnemonic::Bfexts
                    | Mnemonic::Bfclr
                    | Mnemonic::Bfffo
                    | Mnemonic::Bfset
                    | Mnemonic::Bfins => self.bit_field(op, mnemonic),
                    Mnemonic::Cas | Mnemonic::Cas2 => self.compare_swap(op, mnemonic),
                    Mnemonic::Chk | Mnemonic::Chk2Cmp2 => self.check_bounds(op, mnemonic),
                    Mnemonic::Callm => self.call_module(op),
                    Mnemonic::Rtm => self.return_from_module(op),
                    Mnemonic::LineF => self.line_f(op),
                    Mnemonic::Bra
                    | Mnemonic::Bsr
                    | Mnemonic::Bcc
                    | Mnemonic::Dbcc
                    | Mnemonic::Scc
                    | Mnemonic::Jmp
                    | Mnemonic::Jsr
                    | Mnemonic::Rts
                    | Mnemonic::Rtd
                    | Mnemonic::Rtr
                    | Mnemonic::Link
                    | Mnemonic::LinkLong
                    | Mnemonic::Unlk => self.control(op, mnemonic),
                    _ => self.system(op, mnemonic),
                }
            }
        }
        true
    }

    fn retire(&mut self) {
        self.sequencer = Sequencer::idle();
        self.boundary();
    }

    fn target(&self, op: u16) -> Effective {
        match Mode::decode(op) {
            Some(Mode::DataRegister(reg)) => Effective::DataRegister(reg),
            Some(Mode::AddressRegister(reg)) => Effective::AddressRegister(reg),
            Some(Mode::Immediate) => Effective::Immediate(self.sequencer.operand),
            _ => Effective::Memory(self.sequencer.address),
        }
    }

    /// Return the resolved value, or open its one operand read. The
    /// caller resumes with the value once the last piece has arrived.
    fn read_effective(&mut self, op: u16, size: Size) -> Option<u32> {
        Some(match self.target(op) {
            Effective::DataRegister(reg) => self.registers.d[usize::from(reg)],
            Effective::AddressRegister(reg) => self.registers.a[usize::from(reg)],
            Effective::Memory(address) if self.sequencer.mode_field == EXECUTE => {
                self.read_operand(address, size, self.operand_space(op), READ_OPERAND);
                return None;
            }
            Effective::Memory(_) | Effective::Immediate(_) => self.sequencer.operand,
        })
    }

    fn operand_space(&self, op: u16) -> u8 {
        if matches!(
            Mode::decode(op),
            Some(Mode::PcDisplacement | Mode::PcIndexed)
        ) {
            BusUnit::program_space(&self.registers)
        } else {
            BusUnit::data_space(&self.registers)
        }
    }

    fn read_operand(&mut self, address: u32, size: Size, space: u8, next: u8) {
        self.sequencer.mode_field = next;
        self.bus.open(BusUnit::read_request(address, size, space));
    }

    fn write_operand(&mut self, address: u32, size: Size, data: u32) {
        self.write_then(address, size, data, RETIRE);
    }

    fn write_then(&mut self, address: u32, size: Size, data: u32, next: u8) {
        self.sequencer.mode_field = next;
        self.bus.open(BusUnit::write_request(
            address,
            size,
            BusUnit::data_space(&self.registers),
            data,
        ));
    }

    /// The byte callback only exchanges data with the operand latch. The
    /// device read has completed and the write, if any, is still to come.
    fn byte_operand(&mut self, op: u16, mnemonic: Mnemonic) {
        let target = self.target(op);
        if let (EXECUTE, Effective::Memory(address)) = (self.sequencer.mode_field, target) {
            if mnemonic == Mnemonic::Tas {
                self.lock_rmw();
            }
            self.read_operand(address, Size::Byte, self.operand_space(op), READ_OPERAND);
            return;
        }
        let [.., byte] = self.sequencer.operand.to_be_bytes();
        let mut write = None;
        let access = |address, value: Option<u8>| {
            write = value.map(|data| (address, data));
            byte
        };
        let ok = match mnemonic {
            Mnemonic::Tas => exec_atomic::execute_tas(target, &mut self.registers, access).is_ok(),
            Mnemonic::Nbcd => {
                execute_bcd(mnemonic, op, None, target, &mut self.registers, access).is_ok()
            }
            _ => exec_bit::execute_bit(
                mnemonic,
                op,
                Some(self.sequencer.words[1]),
                target,
                &mut self.registers,
                access,
            )
            .is_ok(),
        };
        if !ok {
            self.sequencer.place = PLACE_UNSUPPORTED;
        } else if let Some((address, data)) = write {
            self.write_operand(address, Size::Byte, u32::from(data));
        } else {
            self.retire();
        }
    }

    fn decimal_pair(&mut self, op: u16, mnemonic: Mnemonic) {
        let adjustment = self.sequencer.words[1];
        if op & 8 == 0 {
            if execute_bcd(
                mnemonic,
                op,
                Some(adjustment),
                Effective::DataRegister(0),
                &mut self.registers,
                |_, _| unreachable!(),
            )
            .is_ok()
            {
                self.retire();
            } else {
                self.sequencer.place = PLACE_UNSUPPORTED;
            }
            return;
        }
        let space = BusUnit::data_space(&self.registers);
        let src = usize::from(op & 7);
        let dst = usize::from((op >> 9) & 7);
        match self.sequencer.mode_field {
            EXECUTE => {
                let size = if mnemonic == Mnemonic::Pack {
                    Size::Word
                } else {
                    Size::Byte
                };
                let address = predec(&mut self.registers, src, size);
                self.read_operand(address, size, space, READ_OPERAND);
            }
            READ_OPERAND => {
                let size = if mnemonic == Mnemonic::Unpk {
                    Size::Word
                } else {
                    Size::Byte
                };
                let address = predec(&mut self.registers, dst, size);
                let value = self.sequencer.operand;
                let [.., byte] = value.to_be_bytes();
                match mnemonic {
                    Mnemonic::Pack => self.write_operand(
                        address,
                        size,
                        u32::from(bcd::pack(low_word(value), adjustment)),
                    ),
                    Mnemonic::Unpk => {
                        self.write_operand(address, size, u32::from(bcd::unpack(byte, adjustment)));
                    }
                    _ => {
                        self.sequencer.words[2] = u16::from(byte);
                        self.sequencer.address = address;
                        self.read_operand(address, size, space, READ_DESTINATION);
                    }
                }
            }
            READ_DESTINATION => {
                let [_, source] = self.sequencer.words[2].to_be_bytes();
                let [.., destination] = self.sequencer.operand.to_be_bytes();
                let arithmetic = if mnemonic == Mnemonic::Abcd {
                    bcd::abcd
                } else {
                    bcd::sbcd
                };
                let (result, ccr) = arithmetic(source, destination, self.registers.sr);
                self.registers.set_ccr(ccr);
                self.write_operand(self.sequencer.address, Size::Byte, u32::from(result));
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    fn bit_field(&mut self, op: u16, mnemonic: Mnemonic) {
        let field = BitField::from_word(self.sequencer.words[1]);
        let target = self.target(op);
        let Effective::Memory(base) = target else {
            if exec_bit::execute_bitfield(
                mnemonic,
                field,
                target,
                &mut self.registers,
                |_, _| unreachable!(),
            )
            .is_ok()
            {
                self.retire();
            } else {
                self.sequencer.place = PLACE_UNSUPPORTED;
            }
            return;
        };
        let window = MemoryField::new(base, field, &self.registers);
        let space = self.operand_space(op);
        let last = window.address.wrapping_add(4);
        let mut bytes = [0; 5];
        let count = window.span.min(4);
        match self.sequencer.mode_field {
            EXECUTE => {
                self.sequencer.mode_field = READ_OPERAND;
                self.bus.open(window.request(space, None));
                return;
            }
            READ_OPERAND if window.span == 5 => {
                self.sequencer.words[2] = high_word(self.sequencer.operand);
                self.sequencer.words[3] = low_word(self.sequencer.operand);
                self.read_operand(last, Size::Byte, space, READ_FIFTH);
                return;
            }
            READ_OPERAND => {
                bytes[..count].copy_from_slice(&self.sequencer.operand.to_be_bytes()[4 - count..]);
            }
            READ_FIFTH => {
                bytes[..2].copy_from_slice(&self.sequencer.words[2].to_be_bytes());
                bytes[2..4].copy_from_slice(&self.sequencer.words[3].to_be_bytes());
                bytes[4] = self.sequencer.operand.to_be_bytes()[3];
            }
            WRITE_FIFTH => {
                self.write_operand(last, Size::Byte, u32::from(self.sequencer.words[2]));
                return;
            }
            _ => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                return;
            }
        }
        match window.apply(mnemonic, bytes, &mut self.registers) {
            Ok(Some(replacement)) => {
                self.sequencer.mode_field = if window.span == 5 {
                    self.sequencer.words[2] = u16::from(replacement[4]);
                    WRITE_FIFTH
                } else {
                    RETIRE
                };
                self.bus.open(window.request(space, Some(replacement)));
            }
            Ok(None) => self.retire(),
            Err(_) => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }
}

impl MemoryField {
    /// SIZ can request three bytes as well as a byte, word or long.
    /// A fifth byte goes through a separate request.
    fn request(self, space: u8, write: Option<[u8; 5]>) -> crate::bus::Transfer {
        let count = self.span.min(4);
        let mut request = BusUnit::read_request(self.address, Size::Long, space);
        request.size = u8::try_from(count).unwrap_or(4);
        request.bytes_left = request.size;
        if let Some(bytes) = write {
            let mut data = [0; 4];
            data[4 - count..].copy_from_slice(&bytes[..count]);
            request.write = true;
            request.data = u32::from_be_bytes(data);
        }
        request
    }
}
