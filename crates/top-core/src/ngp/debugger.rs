// SPDX-License-Identifier: MPL-2.0
//! Instruction observation for the Pocket main CPU.

use core::num::NonZeroU32;
use top_bus::{Observer, ProbeEvent};
use top_state::Slot;
use top_time::Time;

use super::{Machine, Ngp};
use crate::{Exec, Rewind, RunOutcome, System, TableKind};

pub use top_tlcs900::disassemble;

/// One byte consumed from the instruction FIFO, in decode order.
pub struct InstructionByte<'a> {
    pub at: Time,
    pub pc: u32,
    pub offset: u8,
    pub byte: u8,
    /// State before consuming this byte. Offset zero is the instruction-start snapshot.
    pub registers: &'a top_tlcs900::Registers,
}

/// The trace stream participates in the same mark and rewind as the observer's bus streams.
pub trait TraceObserver: Observer + Rewind {
    fn instruction_byte(&mut self, byte: InstructionByte<'_>);
}

impl System<Ngp> {
    #[must_use]
    pub fn ngp_instruction_address(&self) -> u32 {
        self.machine.sys.cpu.instruction_address()
    }

    /// Observe instruction bytes while running through the usual retained-cut path.
    pub fn run_ngp_traced<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
    ) -> RunOutcome<O::Reason> {
        self.run_until(&mut TraceExec(observer), target, recovery)
    }
}

struct TraceExec<'a, O>(&'a mut O);

impl<O: TraceObserver> Exec for TraceExec<'_, O> {
    type Obs = O;
    const STEPPED: bool = false;
    const NGP_TRACE: bool = O::ENABLED;

    fn ngp_instruction_byte(&mut self, byte: InstructionByte<'_>) {
        self.0.instruction_byte(byte);
    }

    fn observer(&mut self) -> Option<&mut O> {
        Some(self.0)
    }

    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }

    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }

    fn stopping(&self) -> bool {
        false
    }

    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}
