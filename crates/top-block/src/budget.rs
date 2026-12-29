// SPDX-License-Identifier: MPL-2.0
//! Block execution budgets, terminal exit reasons, and step outcomes
//! (ADR-0095 §2).
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §2
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §2
//! - `docs/adr/0087-bus-access-exceptions.md` §§1–4

use core::num::NonZeroU64;

use top_time::{DomainId, Time};

use crate::key::BlockKey;

/// Failure to construct or advance a [`BlockBudget`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BudgetError {
    /// The start edge and horizon edge belong to different clock domains.
    DomainMismatch { expected: DomainId, found: DomainId },
    /// Advancing `start` by the requested cycles overflowed `u64` domain ticks.
    TimeOverflow,
}

/// Strict time and cycle horizon handed to a block step (ADR-0095 §2.1).
///
/// The caller derives `max_cycles` from the earliest stopping boundary: next
/// device/timer/audio/DMA event, armed IRQ, host run cut, debugger breakpoint,
/// or per-family upper bound.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockBudget {
    /// Starting timestamp on the machine's clock domain.
    pub start: Time,
    /// Domain ticks per single guest processor cycle.
    pub cycle_ticks: NonZeroU64,
    /// Maximum guest cycles this step may consume without crossing the horizon.
    pub max_cycles: u64,
    /// Maximum guest instructions this step may retire.
    pub max_instructions: u32,
    /// Whether proved idle-loop collapse is permitted on this step.
    pub allow_idle_collapse: bool,
}

impl BlockBudget {
    /// Constructs a budget from an explicit cycle limit and instruction cap.
    #[must_use]
    pub const fn new(
        start: Time,
        cycle_ticks: NonZeroU64,
        max_cycles: u64,
        max_instructions: u32,
    ) -> Self {
        Self {
            start,
            cycle_ticks,
            max_cycles,
            max_instructions,
            allow_idle_collapse: true,
        }
    }

    /// Derives a budget from a start edge and an exclusive/inclusive domain
    /// `horizon` edge, rounding down to whole guest cycles so the block never
    /// crosses `horizon`.
    ///
    /// # Errors
    /// Returns [`BudgetError::DomainMismatch`] if `start` and `horizon` belong
    /// to different clock domains.
    pub const fn from_horizon(
        start: Time,
        horizon: Time,
        cycle_ticks: NonZeroU64,
        max_instructions: u32,
    ) -> Result<Self, BudgetError> {
        if start.domain as u8 != horizon.domain as u8 {
            return Err(BudgetError::DomainMismatch {
                expected: start.domain,
                found: horizon.domain,
            });
        }
        let delta_ticks = horizon.edge.saturating_sub(start.edge);
        let max_cycles = delta_ticks / cycle_ticks.get();
        Ok(Self::new(start, cycle_ticks, max_cycles, max_instructions))
    }

    /// Enables or disables idle-loop collapse for this step.
    #[must_use]
    pub const fn with_idle_collapse(mut self, allow: bool) -> Self {
        self.allow_idle_collapse = allow;
        self
    }

    /// Tightens `max_cycles` to at most `cap`.
    #[must_use]
    pub const fn clamp_cycles(mut self, cap: u64) -> Self {
        if cap < self.max_cycles {
            self.max_cycles = cap;
        }
        self
    }

    /// Tightens `max_instructions` to at most `cap`.
    #[must_use]
    pub const fn clamp_instructions(mut self, cap: u32) -> Self {
        if cap < self.max_instructions {
            self.max_instructions = cap;
        }
        self
    }

    /// Returns `true` when neither cycles nor instructions remain.
    #[must_use]
    pub const fn is_exhausted(self) -> bool {
        self.max_cycles == 0 || self.max_instructions == 0
    }

    /// Returns remaining guest cycles after `consumed` cycles.
    #[must_use]
    pub const fn remaining_cycles(self, consumed: u64) -> u64 {
        self.max_cycles.saturating_sub(consumed)
    }

    /// Computes the exact [`Time`] after consuming `cycles_consumed` guest
    /// cycles on `self.start.domain`.
    ///
    /// # Errors
    /// Returns [`BudgetError::TimeOverflow`] if `cycles_consumed * cycle_ticks`
    /// or its addition to `start.edge` overflows `u64`.
    pub const fn end_time(self, cycles_consumed: u64) -> Result<Time, BudgetError> {
        let Some(ticks) = cycles_consumed.checked_mul(self.cycle_ticks.get()) else {
            return Err(BudgetError::TimeOverflow);
        };
        let Some(edge) = self.start.edge.checked_add(ticks) else {
            return Err(BudgetError::TimeOverflow);
        };
        Ok(Time {
            domain: self.start.domain,
            edge,
        })
    }
}

/// Why a block executor refused to commit a fast-path step and delegated to
/// Exact before the first unsafe side effect (ADR-0095 §2.4).
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FallbackReason {
    /// A generic fast-path guard did not hold.
    GuardFailed,
    /// Instruction fetch landed in unmapped, MMIO, or non-executable space.
    UnmappedOrMmioFetch,
    /// Active code page was modified by a guest store or DMA transfer.
    SelfModifyingCode,
    /// Instruction alters privilege, ISA, MMU, or FPU mode bits mid-block.
    ModeChange,
    /// Delayed branch and its delay slot straddle a code page or cut boundary.
    CrossPageDelaySlot,
    /// An armed debugger breakpoint, watchpoint, or single-step boundary fired.
    BreakpointOrWatchpoint,
    /// A preflight bus/MMU check or pending exception requires Exact handling.
    PendingFault,
    /// Instruction encoding is not lowered by the block executor.
    UnsupportedInstruction,
    /// Deterministic guard-failure injection from tests or lockstep harness.
    ForcedByTest,
    /// Processor-specific fallback reason code.
    Custom(u16),
}

/// Terminal reason a block execution stopped (ADR-0095 §2.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockExit {
    /// Cycle horizon or per-block instruction cap was reached cleanly.
    BudgetExhausted,
    /// A control-flow instruction transferred execution to `target`.
    Branch { target: u64 },
    /// A synchronous exception or accepted interrupt was taken.
    Exception { vector: u32 },
    /// Execution stopped at an observable device/MMIO boundary at `address`.
    DeviceSync { address: u64 },
    /// A proved idle loop skipped `cycles_skipped` guest cycles up to the
    /// earliest wake horizon.
    IdleWait { cycles_skipped: u64 },
    /// A guard failed before any unsafe side effect; Exact must execute.
    FallbackToExact(FallbackReason),
}

/// Result returned by a single block execution step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockStepOutcome {
    /// Key of the block that started this step.
    pub key: BlockKey,
    /// Architectural program counter after the step completed.
    pub next_pc: u64,
    /// Guest cycles consumed by this step (must be `<= budget.max_cycles`).
    pub cycles_consumed: u64,
    /// Guest instructions retired by this step.
    pub instructions_retired: u32,
    /// Exact clock-domain timestamp after consuming `cycles_consumed` cycles.
    pub end_time: Time,
    /// Why this block step terminated.
    pub exit: BlockExit,
    /// Whether any architectural or bus side effect was committed before exit.
    ///
    /// Must be `false` whenever `exit` is [`BlockExit::FallbackToExact`].
    pub committed_side_effects: bool,
}

impl BlockStepOutcome {
    /// Builds a clean pre-side-effect fallback outcome at `budget.start`.
    #[must_use]
    pub const fn fallback(key: BlockKey, budget: BlockBudget, reason: FallbackReason) -> Self {
        Self {
            key,
            next_pc: key.pc,
            cycles_consumed: 0,
            instructions_retired: 0,
            end_time: budget.start,
            exit: BlockExit::FallbackToExact(reason),
            committed_side_effects: false,
        }
    }

    /// Returns `true` if the block requested fallback to Exact.
    #[must_use]
    pub const fn is_fallback(&self) -> bool {
        matches!(self.exit, BlockExit::FallbackToExact(_))
    }

    /// Returns the [`FallbackReason`] if this outcome requested Exact fallback.
    #[must_use]
    pub const fn fallback_reason(&self) -> Option<FallbackReason> {
        match self.exit {
            BlockExit::FallbackToExact(reason) => Some(reason),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU64;

    use top_time::{DomainId, Time};

    use super::{BlockBudget, BlockExit, BlockStepOutcome, BudgetError, FallbackReason};
    use crate::key::BlockKey;

    #[test]
    fn budget_horizon_rounds_down_and_rejects_foreign_domain() {
        let ticks = NonZeroU64::new(2_016).unwrap();
        let budget = BlockBudget::from_horizon(Time::dc(1_000), Time::dc(1_000 + 5_000), ticks, 64)
            .expect("same domain");
        assert_eq!(budget.max_cycles, 2);
        assert_eq!(budget.end_time(2), Ok(Time::dc(1_000 + 4_032)));
        assert_eq!(budget.remaining_cycles(2), 0);

        let err = BlockBudget::from_horizon(Time::dc(0), Time::n64(100), ticks, 64).unwrap_err();
        assert_eq!(
            err,
            BudgetError::DomainMismatch {
                expected: DomainId::Dc,
                found: DomainId::N64,
            }
        );
    }

    #[test]
    fn budget_overflow_and_clamping() {
        let ticks = NonZeroU64::new(10).unwrap();
        let b = BlockBudget::new(Time::dc(u64::MAX - 5), ticks, 100, 32)
            .clamp_cycles(10)
            .clamp_instructions(8)
            .with_idle_collapse(false);
        assert_eq!(b.max_cycles, 10);
        assert_eq!(b.max_instructions, 8);
        assert!(!b.allow_idle_collapse);
        assert_eq!(b.end_time(1), Err(BudgetError::TimeOverflow));
    }

    #[test]
    fn fallback_outcome_reports_zero_side_effects() {
        let ticks = NonZeroU64::new(1).unwrap();
        let budget = BlockBudget::new(Time::dc(42), ticks, 16, 16);
        let key = BlockKey::physical(0x1000, 0, 1);
        let out = BlockStepOutcome::fallback(key, budget, FallbackReason::SelfModifyingCode);
        assert!(out.is_fallback());
        assert_eq!(
            out.fallback_reason(),
            Some(FallbackReason::SelfModifyingCode)
        );
        assert_eq!(out.cycles_consumed, 0);
        assert_eq!(out.instructions_retired, 0);
        assert!(!out.committed_side_effects);
        assert_eq!(out.end_time, Time::dc(42));
        assert_eq!(
            out.exit,
            BlockExit::FallbackToExact(FallbackReason::SelfModifyingCode)
        );
    }
}
