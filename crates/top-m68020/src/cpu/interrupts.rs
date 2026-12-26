// SPDX-License-Identifier: MPL-2.0
//! Interrupt recognition and trace on the MC68EC020.
//!
//! 1. IPL2..0 encode a request level. Two equal falling-edge samples
//!    synchronize it, including during bus waits. A level above SR.I or
//!    a transition to seven makes a request pending. Lowering the mask
//!    below a held request also qualifies, even at seven. Check once per
//!    instruction and at the second exception prefetch. The EC part has
//!    no external IPEND pin. (Official \[1] §6.1.9, pp. 6-11–6-16,
//!    figs. 6-2–6-5.)
//! 2. Acknowledge reads one byte with FC=7 and A3..1 carrying the
//!    accepted level. All other address pins are high. DSACK supplies
//!    the vector on the low byte of the responding port, AVEC selects
//!    24 + level and BERR selects 24. (Official \[1] §5.4.1, pp. 5-45–5-49,
//!    figs. 5-31–5-34.)
//! 3. Sample T1:T0 at instruction start. Mode 10 traces each completed
//!    instruction. Mode 01 traces taken transfers, instruction traps and
//!    writes to the whole SR that restart fetch. BKPT executes its
//!    replacement. Mode 11 is reserved. A traced STOP loads SR and
//!    continues straight to trace entry. (Official \[1] §6.1.7,
//!    pp. 6-9–6-10, table 6-2 and \[2] p. 6-85.)
//! 4. Finish a forced trap first, then trace, then interrupt, before
//!    executing a handler. Trace stacks the next PC and the traced
//!    opcode address in format $2. A rejected or unfinished instruction
//!    does not retire. (Official \[1] §§6.1.7, 6.1.11, pp. 6-9, 6-17–6-19,
//!    tables 6-4 and 6-5.)
//!
//! # Known limits
//!
//! Timing within an instruction is provisional (U-4908). The boundary
//! check uses retirement and completion of the second handler fetch.
//! Reserved trace mode 11 generates no request in this model.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

use super::{BusUnit, Cpu, Size};
use crate::bus::{FC_CPU, Port, Transfer};
use crate::exception::{Frame, Vector};
use crate::pending::{EXCEPTION_ACK, EXCEPTION_STACK};
use crate::state::{SR_T0, SR_T1};

impl Cpu {
    /// One falling edge, including clocks spent waiting for a grant.
    pub(super) fn sample_ipl(&mut self, level: u8) {
        if self.pending.ipl_previous != level {
            self.pending.ipl_previous = level;
        } else if self.pending.ipl != level {
            self.pending.ipl = level;
            self.qualify_interrupt(level == 7);
        }
    }

    fn qualify_interrupt(&mut self, rising_seven: bool) {
        let level = self.pending.ipl;
        if rising_seven || u16::from(level) > self.registers.interrupt_mask() {
            self.pending.interrupt_pending = true;
            self.pending.vector_data = self.pending.vector_data.max(u32::from(level));
        }
    }

    /// The instructions capable of changing the trace bits must make
    /// their decision before the SR write, even if it writes the same SR.
    pub(super) fn begin_trace(&mut self, writes_sr: bool) {
        self.pending.trace_pending = match self.registers.sr & (SR_T1 | SR_T0) {
            SR_T1 => true,
            SR_T0 => writes_sr,
            _ => false,
        };
    }

    /// A taken transfer or a forced trap keeps the trace bits intact up
    /// to this point. A branch to its fall-through PC is still taken.
    pub(super) fn trace_flow(&mut self) {
        self.pending.trace_pending |= self.registers.sr & (SR_T1 | SR_T0) == SR_T0;
    }

    /// Instruction traps complete before their trace. Retain the opcode
    /// address through stacking, vector fetch and both handler fetches.
    pub(super) fn instruction_trap(&mut self, vector: Vector, frame: Frame) {
        self.trace_flow();
        let trace = self.pending.trace_pending;
        let start = self.pending.instruction_address;
        self.take_exception(vector, frame, self.registers.pc, start);
        self.pending.trace_pending = trace;
    }

    /// Called at retirement, after the handler pipe fills and during STOP.
    pub(super) fn boundary(&mut self) {
        // A mask change can admit a held level. Latch it before trace so
        // that a subsequent pin change cannot erase the request.
        self.qualify_interrupt(false);
        if self.pending.trace_pending {
            self.take_exception(
                Vector::TRACE,
                Frame::InstructionAddress,
                self.registers.pc,
                self.pending.instruction_address,
            );
            return;
        }

        if !self.pending.interrupt_pending {
            return;
        }
        let [.., level] = self.pending.vector_data.to_be_bytes();
        self.pending.interrupt_pending = false;
        self.pending.vector_data = 0;
        if level == 7 || u16::from(level) > self.registers.interrupt_mask() {
            // Snapshot SR and PC and raise the mask now. AVEC is the
            // default response. DSACK or BERR replaces the vector before
            // the first stack access. A higher IPL may arrive meanwhile.
            self.take_interrupt(level, Vector::autovector(level));
            self.pending.exception_step = EXCEPTION_ACK;
        }
    }

    pub(super) fn interrupt_acknowledge(&self) -> Transfer {
        let level = u32::from(self.registers.interrupt_mask());
        BusUnit::read_request(0xffff_fff1 | (level << 1), Size::Byte, FC_CPU)
    }

    /// Terminate a waiting interrupt acknowledge with AVEC, as on CD32.
    /// Returns false for every other cycle, including an early response.
    pub fn autovector_interrupt(&mut self) -> bool {
        self.finish_acknowledge(Vector(self.pending.vector))
    }

    /// Terminate a waiting interrupt acknowledge with BERR (spurious
    /// interrupt). Returns false without disturbing another cycle.
    pub fn reject_interrupt(&mut self) -> bool {
        self.finish_acknowledge(Vector::SPURIOUS_INTERRUPT)
    }

    /// A3..1 carry the request level, so A1 cannot select a byte lane.
    pub(super) fn vectored_interrupt(&mut self, data: u32, port: Port) {
        let lane = usize::from(port.bytes() - 1);
        self.finish_acknowledge(Vector(data.to_be_bytes()[lane]));
    }

    fn finish_acknowledge(&mut self, vector: Vector) -> bool {
        if self.pending.exception_step != EXCEPTION_ACK || self.waiting_transfer().is_none() {
            return false;
        }
        self.bus.transfer = None;
        self.pending.vector = vector.0;
        self.pending.exception_step = EXCEPTION_STACK;
        true
    }
}
