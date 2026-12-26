// SPDX-License-Identifier: MPL-2.0
//! Module calls and returns on a board without access-level hardware.
//!
//! 1. CALLM locates a descriptor at a control EA after the argument
//!    count word. Its first three longs are control, entry address and
//!    data pointer. The entry word selects Dn or An in bits 15–12.
//!    Execution starts at the word after it. (Official \[1] §9.7.1,
//!    pp. 9-14–9-16, figs. 9-10–9-11 and \[2] pp. 4-64–4-65.)
//! 2. Type zero keeps the active stack. The frame holds control and
//!    CCR at +0, byte count and reserved word at +4, descriptor at +8,
//!    return PC at +$0C, caller's register at +$10 and space for the
//!    old SP at +$14. Arguments start at +$18. Only option 100 saves
//!    SP for indirect argument access. Option 000 leaves that slot
//!    alone. RTM pops the frame plus the unsigned argument byte count.
//!    A7 as data register loses to the stack update on both operations.
//!    (Official \[1] §§9.7.2, 9.8.1–9.8.2, fig. 9-12, pp. 9-16–9-19
//!    and \[2] p. 4-167.)
//! 3. Other options or unknown types cause format error. Type one
//!    requires external authorization. CALLM first reads CAL, RTM
//!    reads the saved state then writes DAL. BERR in CPU space type 1
//!    means format error before register changes. (Official \[1]
//!    §6.1.8, p. 6-10 and §9.8, pp. 9-17–9-19, fig. 9-13.)
//!
//! # Known unknowns
//!
//! Format error uses the crate's four-word frame (U-4970). Transfer
//! scheduling is provisional (U-4908).
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

use super::{BusUnit, Cpu, EXECUTE, PLACE_UNSUPPORTED, Size, high_word, low_word};
use crate::bus::FC_CPU;
use crate::exception::{Frame, Vector};
use crate::second::{GeneralRegister, module_arguments};

const FRAME_BYTES: u32 = 0x18;
const INDIRECT: u16 = 0x8000;
const CHANGE_LEVEL: u16 = 0x0100;
const CAL: u32 = 0x1_0000;
const DAL: u32 = 0x1_000c;

// Steps following each grant. The dispatcher reserves 0–13.
const HEADER: u8 = 14;
const ENTRY_POINTER: u8 = 15;
const ENTRY_WORD: u8 = 16;
const DATA_POINTER: u8 = 17;
const SAVE_COUNT: u8 = 18;
const SAVE_DESCRIPTOR: u8 = 19;
const SAVE_PC: u8 = 20;
const SAVE_REGISTER: u8 = 21;
const SAVE_SP: u8 = 22;
const ENTER: u8 = 23;
const COUNT: u8 = 24;
const RETURN_PC: u8 = 25;
const RESTORE_REGISTER: u8 = 26;
const RESTORE_SP: u8 = 27;

impl Cpu {
    /// Only bit 2 of OPT and bit 0 of TYPE may be set. Check the
    /// descriptor or stacked header before any architectural change.
    fn module_header(&mut self) -> Option<u16> {
        let header = high_word(self.sequencer.operand);
        if header & 0x7e00 != 0 {
            let pc = self.pending.instruction_address;
            self.take_exception(Vector::FORMAT_ERROR, Frame::Short, pc, pc);
            return None;
        }
        Some(header)
    }

    pub(super) fn call_module(&mut self, op: u16) {
        let descriptor = self.sequencer.address;
        let space = self.operand_space(op);
        let value = self.sequencer.operand;
        let sp = self.registers.a[7].wrapping_sub(FRAME_BYTES);
        let [_, count, entry, option, _] = self.sequencer.words;
        let register = GeneralRegister::from_word(entry);
        match self.sequencer.mode_field {
            EXECUTE => self.read_operand(descriptor, Size::Long, space, HEADER),
            HEADER => {
                let Some(header) = self.module_header() else {
                    return;
                };
                if header & CHANGE_LEVEL != 0 {
                    self.start_unanswered_cycle(BusUnit::read_request(CAL, Size::Byte, FC_CPU));
                    return;
                }
                self.sequencer.words[3] = header & INDIRECT;
                self.read_operand(descriptor.wrapping_add(4), Size::Long, space, ENTRY_POINTER);
            }
            ENTRY_POINTER => {
                if value & 1 != 0 {
                    self.jump(value);
                    return;
                }
                self.sequencer.word_addresses[2] = value;
                let program = BusUnit::program_space(&self.registers);
                self.read_operand(value, Size::Word, program, ENTRY_WORD);
            }
            ENTRY_WORD => {
                self.sequencer.words[2] = low_word(value);
                self.read_operand(descriptor.wrapping_add(8), Size::Long, space, DATA_POINTER);
            }
            // Grants for writes leave the data pointer in the operand
            // latch. Keep the original A7 live until the frame is complete.
            DATA_POINTER => {
                let control = (u32::from(option) << 16) | u32::from(self.registers.sr & 31);
                self.write_then(sp, Size::Long, control, SAVE_COUNT);
            }
            SAVE_COUNT => {
                let arguments = u32::from(module_arguments(count)) << 16;
                self.write_then(sp.wrapping_add(4), Size::Long, arguments, SAVE_DESCRIPTOR);
            }
            SAVE_DESCRIPTOR => self.write_then(sp.wrapping_add(8), Size::Long, descriptor, SAVE_PC),
            SAVE_PC => self.write_then(
                sp.wrapping_add(12),
                Size::Long,
                self.registers.pc,
                SAVE_REGISTER,
            ),
            SAVE_REGISTER => {
                let old = self.registers.read_general(register);
                let next = if option == INDIRECT { SAVE_SP } else { ENTER };
                self.write_then(sp.wrapping_add(16), Size::Long, old, next);
            }
            SAVE_SP => self.write_then(sp.wrapping_add(20), Size::Long, self.registers.a[7], ENTER),
            ENTER => {
                self.registers.write_general(register, value);
                self.registers.a[7] = sp;
                self.jump(self.sequencer.word_addresses[2].wrapping_add(2));
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    pub(super) fn return_from_module(&mut self, op: u16) {
        let sp = self.registers.a[7];
        let space = BusUnit::data_space(&self.registers);
        let value = self.sequencer.operand;
        let [_, header, ccr, count, _] = self.sequencer.words;
        match self.sequencer.mode_field {
            EXECUTE => self.read_operand(sp, Size::Long, space, HEADER),
            HEADER => {
                let Some(control) = self.module_header() else {
                    return;
                };
                self.sequencer.words[1] = control;
                self.sequencer.words[2] = low_word(value);
                self.read_operand(sp.wrapping_add(4), Size::Long, space, COUNT);
            }
            COUNT => {
                self.sequencer.words[3] = high_word(value);
                self.read_operand(sp.wrapping_add(12), Size::Long, space, RETURN_PC);
            }
            RETURN_PC => {
                self.sequencer.address = value;
                self.read_operand(sp.wrapping_add(16), Size::Long, space, RESTORE_REGISTER);
            }
            RESTORE_REGISTER if header & CHANGE_LEVEL != 0 => {
                self.read_operand(sp.wrapping_add(20), Size::Long, space, RESTORE_SP);
            }
            RESTORE_SP => {
                let level = u32::from(header & 0xff);
                self.start_unanswered_cycle(BusUnit::write_request(DAL, Size::Byte, FC_CPU, level));
            }
            RESTORE_REGISTER => {
                let register = GeneralRegister::from_word(op << 12);
                self.registers.write_general(register, value);
                self.registers.set_ccr(ccr);
                let bytes = FRAME_BYTES + u32::from(module_arguments(count));
                self.registers.a[7] = sp.wrapping_add(bytes);
                self.jump(self.sequencer.address);
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }
}
