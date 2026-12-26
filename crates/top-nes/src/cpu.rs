// SPDX-License-Identifier: MPL-2.0
//! Closed CPU silicon selection for the NES and Famicom board.

use top_6502::{
    BusError, Cpu, DebugPokeError, DebugRegister, Lines, Proposal, Registers, Rp2a03, Rp2a07,
    Snapshot as CpuSnapshot, Timing, Transfer,
};
use top_state::StateError;

use super::profile::NesConsoleProfile;

/// Closed enum over the two Ricoh 6502 CPU silicon profiles (`ADR-0029` §1.1).
pub enum RicohCpu {
    /// NTSC `RP2A03` and Dendy `UA6527P` profile.
    Rp2a03(Cpu<Rp2a03>),
    /// PAL `RP2A07` profile.
    Rp2a07(Cpu<Rp2a07>),
}

impl RicohCpu {
    /// Construct a cold-boot Ricoh CPU with `S = $00`, `A = X = Y = 0`, and
    /// `RES` pulsed so the first seven CPU cycles execute the hardware reset
    /// sequence (`S = $FD`, `I = 1`, vector `$FFFC/$FFFD`; `S-NES-SYS` §6).
    #[must_use]
    pub fn cold(profile: NesConsoleProfile) -> Self {
        let mut cpu = if profile.is_pal_cpu() {
            Self::Rp2a07(Cpu::<Rp2a07>::new(Registers::ZERO))
        } else {
            Self::Rp2a03(Cpu::<Rp2a03>::new(Registers::ZERO))
        };
        cpu.reset(true);
        cpu.reset(false);
        cpu
    }

    #[must_use]
    pub fn registers(&self) -> Registers {
        match self {
            Self::Rp2a03(cpu) => cpu.registers(),
            Self::Rp2a07(cpu) => cpu.registers(),
        }
    }

    #[must_use]
    pub fn proposal(&self) -> Option<Proposal> {
        match self {
            Self::Rp2a03(cpu) => cpu.proposal(),
            Self::Rp2a07(cpu) => cpu.proposal(),
        }
    }

    #[must_use]
    pub fn in_flight(&self) -> Option<(Proposal, u64, Timing)> {
        match self {
            Self::Rp2a03(cpu) => cpu.in_flight(),
            Self::Rp2a07(cpu) => cpu.in_flight(),
        }
    }

    /// Record a denied pre-grant hold on an eligible read proposal.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the request is not pending or not hold-eligible.
    pub fn hold(&mut self, id: u64, lines: Lines) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.hold(id, lines),
            Self::Rp2a07(cpu) => cpu.hold(id, lines),
        }
    }

    /// Grant the pending proposal with board-resolved `sample`, `effect`, and `end` edges.
    ///
    /// # Errors
    /// Propagates [`BusError`] on mismatched request ID or invalid timing.
    pub fn grant(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.grant(id, at, timing),
            Self::Rp2a07(cpu) => cpu.grant(id, at, timing),
        }
    }

    /// Reissue an occupied receipt with newly resolved timing edges.
    ///
    /// # Errors
    /// Propagates [`BusError`] on mismatched request ID or invalid timing extension.
    pub fn reissue(&mut self, id: u64, at: u64, timing: Timing) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.reissue(id, at, timing),
            Self::Rp2a07(cpu) => cpu.reissue(id, at, timing),
        }
    }

    /// Whether the current CPU proposal experienced a denied arbitration attempt.
    #[must_use]
    pub fn was_held(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.was_held(),
            Self::Rp2a07(cpu) => cpu.was_held(),
        }
    }

    /// Sample interrupt lines at the cycle's `sample` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the sample is not due or already taken.
    pub fn sample(&mut self, id: u64, at: u64, lines: Lines) -> Result<(), BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.sample(id, at, lines),
            Self::Rp2a07(cpu) => cpu.sample(id, at, lines),
        }
    }

    /// Execute the single bus transfer strobe at the cycle's `effect` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the effect is not due or already applied.
    pub fn effect(
        &mut self,
        id: u64,
        at: u64,
        apply: impl FnOnce(Proposal) -> u8,
    ) -> Result<Transfer, BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.effect(id, at, apply),
            Self::Rp2a07(cpu) => cpu.effect(id, at, apply),
        }
    }

    /// Strobe the proposal retained from an uninterrupted grant. No hold,
    /// reset or completion may intervene between the grant and this call.
    ///
    /// # Errors
    /// Propagates [`BusError`] if the receipt or its effect edge is not due.
    #[inline]
    pub fn effect_on(
        &mut self,
        proposal: Proposal,
        at: u64,
        apply: impl FnOnce(Proposal) -> u8,
    ) -> Result<Transfer, BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.effect_on(proposal, at, apply),
            Self::Rp2a07(cpu) => cpu.effect_on(proposal, at, apply),
        }
    }

    /// Complete the granted cycle at its exclusive `end` edge.
    ///
    /// # Errors
    /// Propagates [`BusError`] if sample/effect are incomplete or `end` is not due.
    pub fn complete(&mut self, id: u64, at: u64) -> Result<u64, BusError> {
        match self {
            Self::Rp2a03(cpu) => cpu.complete(id, at),
            Self::Rp2a07(cpu) => cpu.complete(id, at),
        }
    }

    pub fn reset(&mut self, asserted: bool) {
        match self {
            Self::Rp2a03(cpu) => cpu.reset(asserted),
            Self::Rp2a07(cpu) => cpu.reset(asserted),
        }
    }

    #[must_use]
    pub fn jammed(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.jammed(),
            Self::Rp2a07(cpu) => cpu.jammed(),
        }
    }

    #[must_use]
    pub fn at_instruction_boundary(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.at_instruction_boundary(),
            Self::Rp2a07(cpu) => cpu.at_instruction_boundary(),
        }
    }

    #[must_use]
    pub fn debug_between_instructions(&self) -> bool {
        match self {
            Self::Rp2a03(cpu) => cpu.debug_between_instructions(),
            Self::Rp2a07(cpu) => cpu.debug_between_instructions(),
        }
    }

    /// Poke a CPU register between instructions (debugger / `nestest` `$C000` entry).
    ///
    /// # Errors
    /// Propagates [`DebugPokeError`] when not between instructions or out of range.
    pub fn debug_poke(
        &mut self,
        register: DebugRegister,
        value: u32,
    ) -> Result<(), DebugPokeError> {
        match self {
            Self::Rp2a03(cpu) => cpu.debug_poke(register, value),
            Self::Rp2a07(cpu) => cpu.debug_poke(register, value),
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> CpuSnapshot {
        match self {
            Self::Rp2a03(cpu) => cpu.snapshot(),
            Self::Rp2a07(cpu) => cpu.snapshot(),
        }
    }

    /// Restore a validated CPU snapshot matching this Ricoh profile.
    ///
    /// # Errors
    /// Propagates [`StateError`] on profile mismatch or invalid continuation.
    pub fn restore(&mut self, snapshot: &CpuSnapshot) -> Result<(), StateError> {
        match self {
            Self::Rp2a03(cpu) => cpu.restore(snapshot),
            Self::Rp2a07(cpu) => cpu.restore(snapshot),
        }
    }
}
