// SPDX-License-Identifier: MPL-2.0
//! Prefetch and data aborts of [`ArmCore`](crate::ArmCore) (ADR-0072 §6, ADR-0087).
//!
//! # Overview
//!
//! A level names its [`AbortModel`]. With [`AbortModel::None`] the core calls
//! [`Bus::cycle`](crate::Bus::cycle) and has none of this in its code. That is the ARM7TDMI.
//! Every other level calls [`Bus::cycle_checked`](crate::Bus::cycle_checked) for each transfer
//! and takes the abort here.
//!
//! | Abort    | Mode | Vector | Saved LR          | Taken                                    |
//! |----------|------|--------|-------------------|------------------------------------------|
//! | Prefetch | ABT  | 0x0C   | instruction + 4   | when the refused word would execute      |
//! | Data     | ABT  | 0x10   | instruction + 8   | at the end of the instruction that asked |
//!
//! Both offsets hold in ARM and in Thumb state. Entry sets I, clears T and leaves F alone.
//! `ARMv6` also sets A. \[1]
//!
//! # Behaviour and quirks
//!
//! 1. A refused fetch only marks its place in the pipeline. A branch, an interrupt or another
//!    exception that empties the pipeline drops the mark. The mark is part of the saved state.
//!    FIQ and IRQ come first, and a marked word aborts whatever its condition field was. \[1]
//! 2. The refused word reads as zero in the pipeline: error data is not an opcode. \[3]
//! 3. A data abort commits no loaded register from the fault on, no R15 and no status word.
//!    [`AbortModel::BaseRestored`] puts all registers back, the ones a block transfer had
//!    already loaded too. [`AbortModel::BaseUpdated`] keeps those and the written-back base.
//!    The architecture leaves the loaded registers open. \[1]\[2]
//! 4. After a refusal a base-restored level issues no other transfer of that instruction. A
//!    base-updated one runs its remaining beats, and `SWP` never writes after a refused
//!    read. \[2] What the ARM920T and the ARM1136 do with the remaining beats is not known
//!    (U-5341).
//! 5. The first refused transfer of an instruction is the one reported. Accepted stores before
//!    it stay in memory. \[3]
//! 6. A misaligned exclusive is refused by the core. It never reaches the bus.
//! 7. A data abort is taken before an interrupt that arrives with it, and F is not masked, so
//!    a pending FIQ is entered from the vector. \[1]
//!
//! # Known unknowns
//!
//! - U-5341: quirk 4, and which registers an aborted `LDM` has changed.
//! - U-5310: ARM9 timing. Entry has the shape of the other exceptions here.
//! - U-1462: what a cartridge's ARM7TDMI does. Its level stays without aborts.
//! - Only exclusives check alignment here. The other alignment faults of `ARMv6` (block,
//!   double and swap transfers with U set) are not modelled.
//!
//! # References
//!
//! 1. ARM Ltd, *ARM Architecture Reference Manual*, DDI 0100I, §A2.6 (exceptions, abort
//!    models) and §A4 (`LDREX`, `STREX`) (official, recalled). Shared exception model in
//!    `crates/top-arm/src/armv4t.rs:255-267`.
//! 2. ARM60 data sheet as cited in `crates/top-arm/src/armv3/mod.rs:375-381,434-442`
//!    (official there, applied to the base-updated model).
//! 3. ADR-0087 §§2-4, `docs/adr/0087-bus-access-exceptions.md`.

use crate::bus::{Bus, Cycle};
use crate::cpu::{ArmCore, State};
use crate::level::{Arch, Level};
use crate::trap::TrapKind;
use crate::v6::psr;
use crate::{Dir, Mode};

/// What a data abort leaves in the base register of a transfer with write-back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AbortModel {
    /// The core does not see faults.
    None,
    /// The base has its new value, and the handler has to undo it (ARM7TDMI).
    BaseUpdated,
    /// The base is as it was before the instruction (ARM920T, ARM1136).
    BaseRestored,
}

/// Refusals the core has seen and not yet taken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Faults {
    /// Refused fetches, beside [`State::pipe`].
    pub(crate) fetch: [bool; 2],
    /// Address and direction of the first refused transfer. Only live inside `step`.
    pub(crate) data: Option<(u32, bool)>,
}

impl Faults {
    pub(crate) const NONE: Self = Self {
        fetch: [false; 2],
        data: None,
    };
}

impl<L: Level> ArmCore<L> {
    const REPORTS: bool = !matches!(L::ABORTS, AbortModel::None);

    /// One transfer, checked if the level takes aborts. Error data reads as zero.
    #[inline]
    pub(crate) fn transfer<B: Bus>(bus: &mut B, cycle: Cycle, value: u32) -> (u32, bool) {
        if !Self::REPORTS {
            return (bus.cycle(cycle, value), false);
        }
        match bus.cycle_checked(cycle, value) {
            (_, true) => (0, true),
            done => done,
        }
    }

    /// One data transfer. A refusal is kept until the end of the instruction.
    #[inline]
    pub(crate) fn data_transfer<B: Bus>(&mut self, bus: &mut B, cycle: Cycle, value: u32) -> u32 {
        if self.data_aborted() && (matches!(L::ABORTS, AbortModel::BaseRestored) || cycle.lock) {
            return 0;
        }
        let (data, fault) = Self::transfer(bus, cycle, value);
        if fault {
            self.refuse_data(cycle.address, cycle.dir == Dir::Write);
        }
        data
    }

    /// Refuse a data access. The first refusal of an instruction counts.
    pub(crate) fn refuse_data(&mut self, address: u32, write: bool) {
        if let Some(faults) = L::faults_mut(&mut self.extra) {
            faults.data.get_or_insert((address, write));
        }
    }

    /// Whether this instruction has a refused transfer.
    #[inline]
    pub(crate) fn data_aborted(&self) -> bool {
        Self::REPORTS && L::faults(&self.extra).is_some_and(|f| f.data.is_some())
    }

    /// The base register of an aborted single or double transfer.
    pub(crate) fn abort_base(&mut self, rn: usize, value: u32, writeback: bool) {
        if matches!(L::ABORTS, AbortModel::BaseUpdated) && writeback && rn != 15 {
            self.state.r[rn] = value;
        }
    }

    /// The registers a block transfer goes back to if it aborts.
    #[inline]
    pub(crate) fn abort_snapshot(&self) -> Option<State> {
        matches!(L::ABORTS, AbortModel::BaseRestored).then_some(self.state)
    }

    /// Whether the instruction that runs next was refused.
    #[inline]
    pub(crate) fn fetch_aborted(&self) -> bool {
        Self::REPORTS && L::faults(&self.extra).is_some_and(|f| f.fetch[0])
    }

    /// Instead of the instruction whose fetch was refused.
    #[cold]
    pub(crate) fn prefetch_abort<B: Bus>(&mut self, bus: &mut B) {
        if L::TRAPS && self.leave_trap(bus, TrapKind::PrefetchAbort) {
            return;
        }
        self.enter_prefetch_abort(bus, self.next_address());
    }

    /// Take the data abort of the instruction that has just run, if it has one.
    #[inline]
    pub(crate) fn finish_data_abort<B: Bus>(&mut self, bus: &mut B, op: u32) {
        if self.data_aborted() {
            self.data_abort(bus, op);
        }
    }

    /// An aborted instruction has fetched once and changed nothing else in the pipeline. Go
    /// back to it, so that `step` can run it again, and then ask or enter the vector.
    #[cold]
    fn data_abort<B: Bus>(&mut self, bus: &mut B, op: u32) {
        let Some(faults) = L::faults_mut(&mut self.extra) else {
            return;
        };
        let Some((address, write)) = faults.data.take() else {
            return;
        };
        faults.fetch = [false, faults.fetch[0]];
        self.state.pipe = [op, self.state.pipe[0]];
        self.state.r[15] = self.state.r[15].wrapping_sub(self.width());
        if L::TRAPS && self.leave_trap(bus, TrapKind::DataAbort { address, write }) {
            return;
        }
        self.enter_data_abort(bus, self.next_address());
    }

    pub(crate) fn enter_prefetch_abort<B: Bus>(&mut self, bus: &mut B, instruction: u32) {
        self.enter_abort(bus, 0x0C, instruction.wrapping_add(4));
    }

    pub(crate) fn enter_data_abort<B: Bus>(&mut self, bus: &mut B, instruction: u32) {
        self.enter_abort(bus, 0x10, instruction.wrapping_add(8));
    }

    fn enter_abort<B: Bus>(&mut self, bus: &mut B, vector: u32, lr: u32) {
        self.enter_at(bus, Mode::Abort, vector, false, lr);
        if L::ARCH >= Arch::V6 {
            self.state.cpsr |= psr::A;
        }
    }
}

#[cfg(test)]
mod tests;
