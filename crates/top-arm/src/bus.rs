// SPDX-License-Identifier: MPL-2.0
//! The bus-cycle interface the ARM core drives (`armv4t` header, "Bus-cycle contract").
//!
//! The core is a client of a bus it does not own. For every cycle of an instruction it
//! calls [`Bus::cycle`] with the cycle kind, the address, the transfer size, the
//! direction, whether the transfer is an instruction fetch, and the bus lock. The bus
//! returns the data of a read. On `ARMv4T` it charges each cycle (including wait states).
//! On `ARMv6` the transfers carry data only. The machine charges one [`Bus::cost`] per
//! step from its own versioned table (ADR-0072 §2.5).
//!
//! Instruction-granular stop points: [`crate::Cpu::step`] runs one whole instruction (or
//! one exception entry). Resuming in the middle of an instruction is a later cut (the
//! cycle sequences are fixed per instruction, so a micro-op form can replace the step
//! without changing this trait).

use crate::coprocessor::CoprocessorCall;
use crate::trap::{Trap, TrapAnswer};

/// Instruction classes for machines that charge instructions instead of bus cycles.
/// A transfer keeps its class even when it loads PC. A vector entry costs a taken branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CostClass {
    NotExecuted,
    Alu,
    AluRegisterShift,
    Multiply,
    LongMultiply,
    Load,
    Store,
    BlockTransfer,
    TakenBranch,
    Coprocessor,
}

/// Cycle type (`armv4t` header, "Cycle timing").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Non-sequential: the address is unrelated to the previous cycle.
    N,
    /// Sequential: the address follows the previous cycle in the same block.
    S,
    /// Internal: no transfer. `address` is the one the CPU broadcasts for the next cycle.
    I,
}

/// Transfer width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Size {
    Byte = 1,
    Half = 2,
    Word = 4,
}

/// Transfer direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    Read,
    Write,
}

/// One bus cycle as the CPU presents it, before any wait states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cycle {
    pub kind: Kind,
    /// The transfer address exactly as the core drives it. A halfword or word access may carry
    /// low address bits; the memory system ignores them, and the core applies rotation and sign
    /// handling to the data itself.
    pub address: u32,
    pub size: Size,
    pub dir: Dir,
    /// `true` for an instruction fetch (the `nOPC` pin), `false` for a data access.
    pub fetch: bool,
    /// `true` while the bus is locked (both halves of SWP).
    pub lock: bool,
}

/// The memory system seen by the CPU.
pub trait Bus {
    /// Perform one cycle. For a read, return the value zero-extended into 32 bits (a byte in
    /// bits 7:0, a halfword in bits 15:0, a word in full) from the location `address` rounded
    /// down to `size`, without rotation. For a
    /// write, `value` carries the data in the low bits of `cycle.size`. Internal cycles pass
    /// `value = 0` and ignore the result.
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32;

    /// An instruction or exception entry has finished. `beats` counts transferred registers
    /// for a block transfer and is one otherwise. Never called by `ARMv4T`.
    fn cost(&mut self, _class: CostClass, _beats: u32) {}

    /// A coprocessor instruction whose condition passed (ADR-0072 §3). `None`: nobody
    /// answers, and the core takes the undefined trap. Only a level with a coprocessor port
    /// asks; an ARM7TDMI never does.
    fn coprocessor(&mut self, _call: CoprocessorCall) -> Option<[u32; 2]> {
        None
    }

    /// The ARM920T is about to take a synchronous exception. A machine returning
    /// [`TrapAnswer::Leave`] records the trap here for its run loop to handle after
    /// [`step`](crate::ArmCore::step). IRQ and FIQ bypass this port.
    fn trap(&mut self, _trap: &Trap) -> TrapAnswer {
        TrapAnswer::Vector
    }

    /// Perform one cycle and report whether the bus aborted the access
    /// (e.g. `CycleStatus::BusError` for Prefetch Abort or Data Abort).
    /// Default implementations forward to [`Self::cycle`] with no fault.
    fn cycle_checked(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        (self.cycle(cycle, value), false)
    }
}

impl<B: Bus + ?Sized> Bus for &mut B {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        (**self).cycle(cycle, value)
    }

    fn cost(&mut self, class: CostClass, beats: u32) {
        (**self).cost(class, beats);
    }

    fn coprocessor(&mut self, call: CoprocessorCall) -> Option<[u32; 2]> {
        (**self).coprocessor(call)
    }

    fn trap(&mut self, trap: &Trap) -> TrapAnswer {
        (**self).trap(trap)
    }

    fn cycle_checked(&mut self, cycle: Cycle, value: u32) -> (u32, bool) {
        (**self).cycle_checked(cycle, value)
    }
}
