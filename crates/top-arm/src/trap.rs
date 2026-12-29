// SPDX-License-Identifier: MPL-2.0
//! ARM920T synchronous exception port for the N-Gage (ADR-0072 §5).
//!
//! # Port map
//!
//! | Event | Mode | Vector | Saved LR relative to the instruction |
//! |-------|------|--------|--------------------------------------|
//! | Undefined | UND | 0x04 | +4 in ARM, +2 in Thumb |
//! | Software interrupt | SVC | 0x08 | +4 in ARM, +2 in Thumb |
//! | Prefetch abort | ABT | 0x0C | +4 |
//! | Data abort | ABT | 0x10 | +8 |
//!
//! # Behaviour and quirks
//!
//! 1. Only a software interrupt or undefined instruction that would vector asks
//!    the bus. A refused coprocessor call is undefined. IRQ and FIQ take priority
//!    at the instruction boundary and never ask. \[1]\[2]
//! 2. The question precedes even the wasted fetch of exception entry. On leave,
//!    retrying the step sees the same instruction, including after a restore.
//!    Skipping consumes one pipeline slot. Delivering enters the vector once,
//!    without repeating the question or the coprocessor call. \[2]
//! 3. An abort asks the same question after the registers and the pipeline are back at
//!    the aborted instruction (`abort` header). After a data abort another `step` runs
//!    the instruction again. A prefetch abort keeps its mark, so after a repair the
//!    machine fetches again with `jump_to(trap.address)`. \[2]\[3]
//!
//! # Known unknowns
//!
//! U-5340 covers the executive call convention. The port passes the instruction
//! intact and assigns no meaning to its immediate. U-5310 covers ARM9 timing.
//!
//! # References
//!
//! 1. ARM Ltd, *ARM Architecture Reference Manual*, DDI 0100I, §A2.6
//!    (official, high confidence). Shared exception model in
//!    `crates/top-arm/src/armv4t.rs:255-267`.
//! 2. ADR-0072 §§5–6, `docs/adr/0072-top-arm-levels-coprocessors-exits.md:296-359`
//!    (machine contract).
//! 3. ADR-0087 §4, `docs/adr/0087-bus-access-exceptions.md` (no implicit retry).

use crate::cpu::Exception;
use crate::{Arm920T, ArmCore, Bus, Kind, Level};

/// How the machine wants to handle a synchronous exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrapAnswer {
    /// Take the normal exception entry now.
    Vector,
    /// Return from `step` with the instruction still at the head of the pipeline.
    Leave,
}

/// The instruction at a [`Bus::trap`] boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Trap {
    pub kind: TrapKind,
    /// Instruction address, even for a data fault.
    pub address: u32,
    /// ARM word or zero-extended Thumb halfword. Zero for a prefetch abort.
    pub opcode: u32,
}

/// Synchronous exceptions, excluding interrupts driven by the machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrapKind {
    SoftwareInterrupt,
    Undefined,
    PrefetchAbort,
    /// `address` is the data transfer address.
    DataAbort {
        address: u32,
        write: bool,
    },
}

impl<L: Level> ArmCore<L> {
    pub(crate) fn leave_trap<B: Bus>(&self, bus: &mut B, kind: TrapKind) -> bool {
        let op = self.state.pipe[0];
        bus.trap(&Trap {
            kind,
            address: self.next_address(),
            opcode: if self.thumb() { op & 0xFFFF } else { op },
        }) == TrapAnswer::Leave
    }
}

impl ArmCore<Arm920T> {
    /// Continue after the instruction the machine handled. Preserve its register
    /// results and the already prefetched successor.
    pub fn skip<B: Bus>(&mut self, bus: &mut B) {
        self.advance(bus, Kind::S);
    }

    /// Take the exception for the current instruction after [`TrapAnswer::Leave`].
    /// Keep the caller's PC, mode and instruction set intact until this call.
    pub fn deliver<B: Bus>(&mut self, bus: &mut B, trap: &Trap) {
        let next = trap.address.wrapping_add(self.width());
        match trap.kind {
            TrapKind::SoftwareInterrupt => self.enter(bus, Exception::Swi, next),
            TrapKind::Undefined => self.enter(bus, Exception::Undefined, next),
            TrapKind::PrefetchAbort => self.enter_prefetch_abort(bus, trap.address),
            TrapKind::DataAbort { .. } => self.enter_data_abort(bus, trap.address),
        }
    }
}
