// SPDX-License-Identifier: MPL-2.0
//! Exception stack and vector transfers. See [`crate::exception`] for the
//! frame layouts and Motorola references.
//!
//! The bus order within a frame is a model choice. Motorola specifies
//! offsets and allows cycle reordering (M68020UM/AD Rev. 2 §6.1, p. 6-1). The stack
//! grows one word per request. A split grant advances the frame only
//! when it finishes that word. RTE commits one validated frame at a time.
//!
//! The CD32 has no coprocessor. A supplied format $9 can still restore
//! its response read. Only the resulting word-read fault is described
//! here (official UM §§6.2.1, 7.5.2.8, pp. 6-22–6-23, 7-57 and table
//! 6-5, p. 6-27). General fault restart and opaque bus-fault state
//! belong to C-17. Format errors follow U-4970.

use super::{BusUnit, Cpu, Sequencer, Size, dispatch, high_word, low_word};
use crate::bus::{FC_SUPERVISOR_DATA, Pipe, TRANSFER_CLOCKS, Transfer};
use crate::exception::{CoprocessorFrame, Frame, Vector};
use crate::pending::{
    EXCEPTION_ACK, EXCEPTION_IDLE, EXCEPTION_RTE, EXCEPTION_STACK, EXCEPTION_VECTOR,
};
use crate::state::{SR_I, SR_M, SR_S, SR_T0, SR_T1};

// Keep the first four read steps compatible with saved $0 and $2 returns.
const READ_SR: u8 = 4;
const READ_PC: u8 = 3;
const READ_FORMAT: u8 = 2;
const READ_INSTRUCTION: u8 = 1;
const READ_INTERNAL: u8 = 5;
const READ_EA: u8 = 6;

impl Cpu {
    /// Begin an exception at an instruction boundary or trap. For
    /// format $2 the additional address is the opcode PC. For $9 use
    /// [`Self::take_coprocessor_exception`] to provide the internal word.
    /// No data cycle may be open. A pending prefetch is abandoned.
    pub fn take_exception(
        &mut self,
        vector: Vector,
        frame: Frame,
        saved_pc: u32,
        instruction_address: u32,
    ) {
        match frame {
            Frame::CoprocessorMid => {
                self.take_coprocessor_exception(
                    vector,
                    CoprocessorFrame {
                        scan_pc: saved_pc,
                        instruction_address,
                        internal: 0,
                        opcode: self.sequencer.words[0],
                        effective_address: self.sequencer.address,
                    },
                    None,
                );
            }
            Frame::LongBusFault => {}
            Frame::ShortBusFault if vector != Vector::ADDRESS_ERROR => {}
            _ => self.start_frame(vector, frame, saved_pc, instruction_address),
        }
    }

    /// Begin an acknowledged interrupt at the next PC. The device's
    /// vector number is independent of the interrupt level (UM §6.1.9).
    pub fn take_interrupt(&mut self, level: u8, vector: Vector) {
        self.start_frame(vector, Frame::Short, self.registers.pc, self.registers.pc);
        self.set_interrupt_level(level);
    }

    /// Save a suspended coprocessor instruction. Supply the interrupt
    /// level only for an interrupt during the instruction (UM §7.5.2.6).
    pub fn take_coprocessor_exception(
        &mut self,
        vector: Vector,
        state: CoprocessorFrame,
        interrupt_level: Option<u8>,
    ) {
        self.start_frame(
            vector,
            Frame::CoprocessorMid,
            state.scan_pc,
            state.instruction_address,
        );
        self.sequencer.words[0] = state.opcode;
        self.sequencer.words[1] = state.internal;
        self.sequencer.address = state.effective_address;
        if let Some(level) = interrupt_level {
            self.set_interrupt_level(level);
        }
    }

    fn start_frame(&mut self, vector: Vector, frame: Frame, pc: u32, instruction: u32) {
        self.pending.trace_pending = false;
        self.pending.saved_sr = self.registers.sr;
        self.pending.saved_pc = pc;
        self.pending.instruction_address = instruction;
        self.pending.vector = vector.0;
        self.pending.frame = frame.code_byte();
        self.pending.frame_left = frame.word_count();
        self.pending.exception_step = EXCEPTION_STACK;
        let mut sr = (self.registers.sr | SR_S) & !(SR_T0 | SR_T1);
        if frame == Frame::Throwaway {
            self.pending.saved_sr |= SR_S;
            sr &= !SR_M;
        }
        self.registers.set_sr(sr);
        self.registers.stopped = false;
        self.sequencer = Sequencer::idle();
        self.bus.transfer = None;
        self.bus.pipe = Pipe::empty(0);
    }

    fn set_interrupt_level(&mut self, level: u8) {
        let sr = (self.registers.sr & !SR_I) | (u16::from(level & 7) << 8);
        self.registers.set_sr(sr);
        if sr & SR_M != 0 {
            self.sequencer.mode_field = dispatch::MASTER_FRAME;
        }
    }

    /// Begin an RTE at its opcode address. Only the first frame checks
    /// privilege. Each throwaway frame can select a different stack.
    pub fn begin_rte(&mut self, instruction_address: u32) {
        if !self.registers.supervisor() {
            self.take_exception(
                Vector::PRIVILEGE,
                Frame::Short,
                instruction_address,
                instruction_address,
            );
            return;
        }
        self.begin_trace(true);
        self.pending.instruction_address = instruction_address;
        self.pending.exception_step = EXCEPTION_RTE;
        self.pending.frame_left = READ_SR;
        self.pending.frame = 0;
        self.sequencer = Sequencer::idle();
        self.bus.transfer = None;
        self.bus.pipe = Pipe::empty(0);
    }

    pub(super) fn try_exception(&mut self) -> bool {
        if self.bus.transfer.is_some() {
            return false;
        }
        let request = match self.pending.exception_step {
            EXCEPTION_ACK => self.interrupt_acknowledge(),
            EXCEPTION_STACK => {
                let word = self.next_frame_word();
                self.registers.a[7] = self.registers.a[7].wrapping_sub(2);
                BusUnit::write_request(
                    self.registers.a[7],
                    Size::Word,
                    FC_SUPERVISOR_DATA,
                    u32::from(word),
                )
            }
            EXCEPTION_VECTOR => {
                let offset = u32::from(self.pending.vector) * 4;
                let address = self.registers.vbr.wrapping_add(offset);
                BusUnit::read_request(address, Size::Long, FC_SUPERVISOR_DATA)
            }
            EXCEPTION_RTE => self.rte_read(),
            _ => return false,
        };
        self.bus.open(request);
        true
    }

    pub(super) fn finish_exception_transfer(&mut self, transfer: Transfer) -> bool {
        match (self.pending.exception_step, transfer.write) {
            (EXCEPTION_STACK, true) => {
                self.pending.frame_left = self.pending.frame_left.saturating_sub(1);
                if self.pending.frame_left == 0 {
                    if self.sequencer.mode_field == dispatch::MASTER_FRAME {
                        self.registers.set_sr(self.registers.sr & !SR_M);
                        self.pending.saved_sr |= SR_S;
                        self.pending.frame = 1;
                        self.pending.frame_left = Frame::Throwaway.word_count();
                        self.sequencer = Sequencer::idle();
                    } else {
                        self.pending.exception_step = EXCEPTION_VECTOR;
                    }
                }
            }
            (EXCEPTION_VECTOR, false) => self.enter_handler(transfer.data),
            (EXCEPTION_RTE, false) => self.finish_rte_read(transfer.data),
            _ => return false,
        }
        true
    }

    fn enter_handler(&mut self, pc: u32) {
        self.pending.exception_step = EXCEPTION_IDLE;
        self.sequencer = Sequencer::idle();
        if pc & 1 != 0 {
            if matches!(self.pending.frame, 0xA | 0xB) {
                // A second fault during fault entry requires external RESET
                // (UM §§6.1.2–6.1.3, p. 6-6).
                self.registers.stopped = true;
                self.sequencer.place = super::PLACE_UNSUPPORTED;
            } else {
                self.take_exception(Vector::ADDRESS_ERROR, Frame::ShortBusFault, pc, pc);
            }
            return;
        }
        self.registers.pc = pc;
        self.bus.pipe = Pipe::empty(pc);
        self.sequencer.mode_field = dispatch::EXCEPTION_PREFETCH;
    }

    fn next_frame_word(&self) -> u16 {
        let pc = self.pending.saved_pc;
        let instruction = self.pending.instruction_address;
        let frame = self.pending.frame;
        let address = self.sequencer.address;
        match (frame, self.pending.frame_left) {
            // Odd target at a boundary. Prefetch both empty pipe stages.
            (0xA, 6) => 0x3000,
            // Failed response CIR read. DF, read, word, CPU space.
            (0xB, 6) => 0x0167,
            (0xB | 9, 9) => high_word(address),
            (0xB | 9, 10) => low_word(address),
            (0xA, 5..=16) | (0xB, 5..=46) => 0,
            (9, 8) => self.sequencer.words[0],
            (9, 7) => self.sequencer.words[1],
            (2 | 9, 6) => low_word(instruction),
            (2 | 9, 5) => high_word(instruction),
            (_, 4) => (u16::from(frame) << 12) | Vector(self.pending.vector).offset(),
            (_, 3) => low_word(pc),
            (_, 2) => high_word(pc),
            _ => self.pending.saved_sr,
        }
    }

    /// The response read belongs to the suspended opcode. Its address
    /// is the fault PC even though the scan PC has already advanced.
    pub(super) fn response_bus_error(&mut self, address: u32) {
        let pc = self.pending.instruction_address;
        self.start_frame(Vector::BUS_ERROR, Frame::LongBusFault, pc, pc);
        self.sequencer.address = address;
    }

    fn rte_read(&self) -> Transfer {
        let (offset, size) = match self.pending.frame_left {
            READ_SR => (0, Size::Word),
            READ_PC => (2, Size::Long),
            READ_FORMAT => (6, Size::Word),
            READ_INTERNAL => (12, Size::Long),
            READ_EA => (16, Size::Long),
            _ => (8, Size::Long),
        };
        let address = self.registers.a[7].wrapping_add(offset);
        BusUnit::read_request(address, size, BusUnit::data_space(&self.registers))
    }

    fn finish_rte_read(&mut self, data: u32) {
        match self.pending.frame_left {
            READ_SR => {
                self.pending.saved_sr = low_word(data);
                self.pending.frame_left = READ_PC;
            }
            READ_PC => {
                self.pending.saved_pc = data;
                self.pending.frame_left = READ_FORMAT;
            }
            READ_FORMAT => self.validate_rte(low_word(data)),
            READ_INSTRUCTION if self.pending.frame == 9 => {
                self.sequencer.word_addresses[0] = data;
                self.pending.frame_left = READ_INTERNAL;
            }
            READ_INSTRUCTION => self.complete_rte(Frame::InstructionAddress),
            READ_INTERNAL => {
                self.sequencer.words[1] = high_word(data);
                self.sequencer.words[0] = low_word(data);
                self.pending.frame_left = READ_EA;
            }
            READ_EA => {
                self.sequencer.address = data;
                self.complete_rte(Frame::CoprocessorMid);
            }
            _ => self.rte_format_error(),
        }
    }

    fn validate_rte(&mut self, format: u16) {
        let frame = Frame::from_code(format >> 12);
        match frame {
            Some(frame @ (Frame::Short | Frame::Throwaway)) => self.complete_rte(frame),
            Some(frame @ (Frame::InstructionAddress | Frame::CoprocessorMid)) => {
                self.pending.frame = frame.code_byte();
                self.pending.frame_left = READ_INSTRUCTION;
            }
            // No general fault restart until C-17.
            _ => self.rte_format_error(),
        }
    }

    fn rte_format_error(&mut self) {
        let pc = self.pending.instruction_address;
        self.take_exception(Vector::FORMAT_ERROR, Frame::Short, pc, pc);
    }

    fn complete_rte(&mut self, frame: Frame) {
        self.pending.frame = frame.code_byte();
        self.registers.a[7] = self.registers.a[7].wrapping_add(frame.words() * 2);
        self.registers.set_sr(self.pending.saved_sr);
        if frame == Frame::Throwaway {
            self.pending.frame_left = READ_SR;
            return;
        }
        self.pending.frame_left = 0;
        self.pending.exception_step = EXCEPTION_IDLE;
        let pc = self.pending.saved_pc;
        if frame == Frame::CoprocessorMid {
            self.pending.instruction_address = self.sequencer.word_addresses[0];
            self.registers.pc = pc;
            self.bus.pipe = Pipe::empty(pc);
            self.sequencer.word_count = 1;
            self.sequencer.mode_field = dispatch::RESUME_RESPONSE;
            self.sequencer.clocks_left = TRANSFER_CLOCKS;
        } else if pc & 1 != 0 {
            let start = self.pending.instruction_address;
            self.take_exception(Vector::ADDRESS_ERROR, Frame::ShortBusFault, pc, start);
        } else {
            self.registers.pc = pc;
            self.bus.pipe = Pipe::empty(pc);
            self.boundary();
        }
    }
}
