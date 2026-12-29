// SPDX-License-Identifier: MPL-2.0
//! Processor-neutral block scheduler contract and driver (ADR-0095 §2).
//!
//! [`BlockScheduler`] defines the narrow surface a processor or machine
//! implements to execute blocks within a [`BlockBudget`]. [`BlockDriver`] wraps
//! that contract to enforce:
//!
//! 1. No execution past `budget.max_cycles`,
//! 2. Exact `end_time` accounting on `budget.start.domain`,
//! 3. Proved idle-loop collapse clamped to whole loop iterations before the
//!    horizon,
//! 4. Mandatory pre-side-effect fallback to Exact whenever a guard fails or a
//!    test injects a forced guard failure.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §2
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §2, §7.4

use core::num::NonZeroU64;

use top_time::Time;

use crate::budget::{BlockBudget, BlockExit, BlockStepOutcome, BudgetError, FallbackReason};
use crate::key::BlockKey;

/// Proved idle-loop parameters returned by [`BlockScheduler::detect_idle_loop`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdleLoopHint {
    /// Guest cycles consumed by one full side-effect-free loop iteration.
    pub loop_cycles: NonZeroU64,
    /// Guest instructions retired per iteration (for telemetry).
    pub instructions_per_iter: u32,
    /// Program counter at the end of a collapsed whole iteration.
    pub next_pc: u64,
}

impl IdleLoopHint {
    /// Maximum whole iterations that fit inside `remaining_cycles` without
    /// crossing the horizon.
    #[must_use]
    pub const fn collapsed_iterations(self, remaining_cycles: u64) -> u64 {
        remaining_cycles / self.loop_cycles.get()
    }

    /// Exact number of guest cycles that can be skipped while preserving loop
    /// phase and staying at or below `remaining_cycles`.
    #[must_use]
    pub const fn collapse_cycles(self, remaining_cycles: u64) -> u64 {
        self.collapsed_iterations(remaining_cycles) * self.loop_cycles.get()
    }
    /// Maximum whole iterations that fit inside both `max_cycles` and
    /// `max_instructions`. When `instructions_per_iter == 0`, only
    /// `max_cycles` bounds the iteration count.
    #[must_use]
    pub const fn collapsed_iterations_within(self, max_cycles: u64, max_instructions: u32) -> u64 {
        let by_cycles = self.collapsed_iterations(max_cycles);
        match max_instructions.checked_div(self.instructions_per_iter) {
            Some(by_instr) if (by_instr as u64) < by_cycles => by_instr as u64,
            _ => by_cycles,
        }
    }

    /// Exact number of guest cycles that can be skipped while staying within
    /// both `max_cycles` and `max_instructions`.
    #[must_use]
    pub const fn collapse_cycles_within(self, max_cycles: u64, max_instructions: u32) -> u64 {
        self.collapsed_iterations_within(max_cycles, max_instructions) * self.loop_cycles.get()
    }
}

/// Contract error detected by [`BlockDriver`] when a [`BlockScheduler`]
/// violates ADR-0095 §2 invariants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScheduleError<E> {
    /// The processor/machine returned an executor-specific error.
    Executor(E),
    /// A step reported more cycles than `budget.max_cycles`.
    BudgetExceeded { allowed: u64, consumed: u64 },
    /// A step retired more instructions than `budget.max_instructions`.
    InstructionBudgetExceeded { allowed: u32, retired: u32 },
    /// `outcome.end_time` disagreed with `budget.end_time(cycles_consumed)`.
    EndTimeMismatch { expected: Time, actual: Time },
    /// A block returned [`BlockExit::FallbackToExact`] after committing side
    /// effects or consuming cycles/instructions (violating ADR-0095 §2.4).
    FallbackAfterSideEffect {
        reason: FallbackReason,
        cycles_consumed: u64,
        instructions_retired: u32,
        committed_side_effects: bool,
    },
    /// The terminal Exact fallback step itself returned
    /// [`BlockExit::FallbackToExact`], leaving the step unresolved.
    UnresolvedExactFallback { reason: FallbackReason },
    /// Advancing `budget.start` overflowed `u64` domain ticks.
    TimeOverflow,
}

impl<E> From<BudgetError> for ScheduleError<E> {
    fn from(_: BudgetError) -> Self {
        Self::TimeOverflow
    }
}

/// Processor-neutral block execution interface (ADR-0095 §2).
pub trait BlockScheduler {
    /// Executor-specific error type (use `core::convert::Infallible` if none).
    type Error;

    /// Returns the current [`BlockKey`] for the processor's architectural
    /// `(pc, mode, asid, page_epoch)`.
    fn current_key(&self) -> BlockKey;

    /// Optional hook to detect a proved, side-effect-free idle loop at `key`.
    ///
    /// Returning `Some(hint)` authorizes [`BlockDriver`] to call
    /// [`Self::advance_idle`] with a whole multiple of `hint.loop_cycles` not
    /// exceeding `budget.max_cycles`.
    fn detect_idle_loop(&self, _key: BlockKey, _budget: BlockBudget) -> Option<IdleLoopHint> {
        None
    }

    /// Advances the processor by `cycles_skipped` idle-loop cycles (guaranteed
    /// to be a positive multiple of `hint.loop_cycles` and `<= budget.max_cycles`).
    ///
    /// # Errors
    /// Returns `Self::Error` if the processor fails to apply the idle advance.
    fn advance_idle(
        &mut self,
        _hint: IdleLoopHint,
        _cycles_skipped: u64,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error> {
        Ok(BlockStepOutcome::fallback(
            self.current_key(),
            budget,
            FallbackReason::GuardFailed,
        ))
    }

    /// Optional deterministic guard-failure hook for forced-fallback testing.
    fn forced_fallback_reason(&self, _key: BlockKey, _step_index: u64) -> Option<FallbackReason> {
        None
    }

    /// Executes one fast-path block starting at `key` within `budget`.
    ///
    /// If a guard fails, this MUST return
    /// [`BlockExit::FallbackToExact`] with `cycles_consumed == 0`,
    /// `instructions_retired == 0`, and `committed_side_effects == false`.
    ///
    /// # Errors
    /// Returns `Self::Error` on unrecoverable executor error.
    fn execute_block(
        &mut self,
        key: BlockKey,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error>;

    /// Executes the Exact reference step after a block returned
    /// [`BlockExit::FallbackToExact`] (or after a forced guard failure).
    ///
    /// # Errors
    /// Returns `Self::Error` on unrecoverable executor error.
    fn step_exact_fallback(
        &mut self,
        reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<BlockStepOutcome, Self::Error>;
}

/// Completed step returned by [`BlockDriver::step`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScheduledStep {
    /// Final committed outcome (from block execution, idle collapse, or Exact
    /// fallback).
    pub outcome: BlockStepOutcome,
    /// `true` if the step fell back to Exact before committing any block side
    /// effect.
    pub fell_back_to_exact: bool,
    /// Reason for Exact fallback when `fell_back_to_exact` is `true`.
    pub fallback_reason: Option<FallbackReason>,
    /// `true` if the step completed via proved idle-loop collapse.
    pub idle_collapsed: bool,
}

/// Enforces ADR-0095 §2 block scheduling invariants around any
/// [`BlockScheduler`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BlockDriver {
    step_index: u64,
    total_fallbacks: u64,
    total_idle_cycles: u64,
}

impl BlockDriver {
    /// Creates a new driver starting at step index `0`.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            step_index: 0,
            total_fallbacks: 0,
            total_idle_cycles: 0,
        }
    }

    /// Number of completed steps driven so far.
    #[must_use]
    pub const fn step_index(&self) -> u64 {
        self.step_index
    }

    /// Total Exact fallbacks routed by this driver.
    #[must_use]
    pub const fn total_fallbacks(&self) -> u64 {
        self.total_fallbacks
    }

    /// Total guest cycles skipped through proved idle-loop collapse.
    #[must_use]
    pub const fn total_idle_cycles(&self) -> u64 {
        self.total_idle_cycles
    }

    /// Executes one scheduled block step within `budget`, enforcing:
    /// - zero-budget short-circuit,
    /// - forced guard-failure injection,
    /// - proved idle-loop collapse,
    /// - pre-side-effect fallback invariant verification,
    /// - strict cycle-budget and `end_time` compliance.
    ///
    /// # Errors
    /// Returns [`ScheduleError`] if the executor returns an error or violates
    /// the budget, timestamp, or pre-side-effect fallback contract.
    pub fn step<S: BlockScheduler>(
        &mut self,
        scheduler: &mut S,
        budget: BlockBudget,
    ) -> Result<ScheduledStep, ScheduleError<S::Error>> {
        let key = scheduler.current_key();
        if budget.is_exhausted() {
            let outcome = BlockStepOutcome {
                key,
                next_pc: key.pc,
                cycles_consumed: 0,
                instructions_retired: 0,
                end_time: budget.start,
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            };
            return Ok(ScheduledStep {
                outcome,
                fell_back_to_exact: false,
                fallback_reason: None,
                idle_collapsed: false,
            });
        }

        let current_step = self.step_index;
        if let Some(reason) = scheduler.forced_fallback_reason(key, current_step) {
            return self.run_exact_fallback(scheduler, reason, budget);
        }

        if budget.allow_idle_collapse {
            if let Some(hint) = scheduler.detect_idle_loop(key, budget) {
                let skipped =
                    hint.collapse_cycles_within(budget.max_cycles, budget.max_instructions);
                if skipped > 0 {
                    let idle_outcome = scheduler
                        .advance_idle(hint, skipped, budget)
                        .map_err(ScheduleError::Executor)?;
                    if let BlockExit::FallbackToExact(reason) = idle_outcome.exit {
                        check_clean_fallback(idle_outcome, reason)?;
                        return self.run_exact_fallback(scheduler, reason, budget);
                    }
                    validate_outcome(idle_outcome, budget)?;
                    self.step_index = self.step_index.saturating_add(1);
                    if let BlockExit::IdleWait { cycles_skipped } = idle_outcome.exit {
                        self.total_idle_cycles =
                            self.total_idle_cycles.saturating_add(cycles_skipped);
                    }
                    return Ok(ScheduledStep {
                        outcome: idle_outcome,
                        fell_back_to_exact: false,
                        fallback_reason: None,
                        idle_collapsed: true,
                    });
                }
            }
        }

        let outcome = scheduler
            .execute_block(key, budget)
            .map_err(ScheduleError::Executor)?;

        if let BlockExit::FallbackToExact(reason) = outcome.exit {
            check_clean_fallback(outcome, reason)?;
            return self.run_exact_fallback(scheduler, reason, budget);
        }

        validate_outcome(outcome, budget)?;
        self.step_index = self.step_index.saturating_add(1);
        Ok(ScheduledStep {
            outcome,
            fell_back_to_exact: false,
            fallback_reason: None,
            idle_collapsed: false,
        })
    }

    fn run_exact_fallback<S: BlockScheduler>(
        &mut self,
        scheduler: &mut S,
        reason: FallbackReason,
        budget: BlockBudget,
    ) -> Result<ScheduledStep, ScheduleError<S::Error>> {
        let exact = scheduler
            .step_exact_fallback(reason, budget)
            .map_err(ScheduleError::Executor)?;
        if let BlockExit::FallbackToExact(unresolved) = exact.exit {
            return Err(ScheduleError::UnresolvedExactFallback { reason: unresolved });
        }
        validate_outcome(exact, budget)?;
        self.step_index = self.step_index.saturating_add(1);
        self.total_fallbacks = self.total_fallbacks.saturating_add(1);
        Ok(ScheduledStep {
            outcome: exact,
            fell_back_to_exact: true,
            fallback_reason: Some(reason),
            idle_collapsed: false,
        })
    }
}

fn check_clean_fallback<E>(
    outcome: BlockStepOutcome,
    reason: FallbackReason,
) -> Result<(), ScheduleError<E>> {
    if outcome.committed_side_effects
        || outcome.cycles_consumed != 0
        || outcome.instructions_retired != 0
    {
        return Err(ScheduleError::FallbackAfterSideEffect {
            reason,
            cycles_consumed: outcome.cycles_consumed,
            instructions_retired: outcome.instructions_retired,
            committed_side_effects: outcome.committed_side_effects,
        });
    }
    Ok(())
}

fn validate_outcome<E>(
    outcome: BlockStepOutcome,
    budget: BlockBudget,
) -> Result<(), ScheduleError<E>> {
    if outcome.cycles_consumed > budget.max_cycles {
        return Err(ScheduleError::BudgetExceeded {
            allowed: budget.max_cycles,
            consumed: outcome.cycles_consumed,
        });
    }
    if outcome.instructions_retired > budget.max_instructions {
        return Err(ScheduleError::InstructionBudgetExceeded {
            allowed: budget.max_instructions,
            retired: outcome.instructions_retired,
        });
    }
    let expected_time = budget.end_time(outcome.cycles_consumed)?;
    if outcome.end_time != expected_time {
        return Err(ScheduleError::EndTimeMismatch {
            expected: expected_time,
            actual: outcome.end_time,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use core::convert::Infallible;
    use core::num::NonZeroU64;

    use top_time::Time;

    use super::{BlockDriver, BlockScheduler, ScheduleError};
    use crate::budget::{BlockBudget, BlockExit, BlockStepOutcome, FallbackReason};
    use crate::key::BlockKey;

    struct DirtyFallbackExecutor;

    impl BlockScheduler for DirtyFallbackExecutor {
        type Error = Infallible;

        fn current_key(&self) -> BlockKey {
            BlockKey::physical(0x1000, 0, 1)
        }

        fn execute_block(
            &mut self,
            key: BlockKey,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            // Bug: committed a side effect before returning FallbackToExact.
            Ok(BlockStepOutcome {
                key,
                next_pc: key.pc,
                cycles_consumed: 0,
                instructions_retired: 0,
                end_time: budget.start,
                exit: BlockExit::FallbackToExact(FallbackReason::GuardFailed),
                committed_side_effects: true,
            })
        }

        fn step_exact_fallback(
            &mut self,
            _reason: FallbackReason,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome {
                key: self.current_key(),
                next_pc: 0x1002,
                cycles_consumed: 1,
                instructions_retired: 1,
                end_time: budget.end_time(1).unwrap(),
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: true,
            })
        }
    }

    struct OvershootingExecutor;

    impl BlockScheduler for OvershootingExecutor {
        type Error = Infallible;

        fn current_key(&self) -> BlockKey {
            BlockKey::physical(0x2000, 0, 1)
        }

        fn execute_block(
            &mut self,
            key: BlockKey,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            let consumed = budget.max_cycles + 1;
            Ok(BlockStepOutcome {
                key,
                next_pc: 0x2010,
                cycles_consumed: consumed,
                instructions_retired: 2,
                end_time: budget.end_time(consumed).unwrap(),
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: true,
            })
        }

        fn step_exact_fallback(
            &mut self,
            _reason: FallbackReason,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome::fallback(
                self.current_key(),
                budget,
                FallbackReason::GuardFailed,
            ))
        }
    }

    struct RetiringTooManyExecutor;

    impl BlockScheduler for RetiringTooManyExecutor {
        type Error = Infallible;

        fn current_key(&self) -> BlockKey {
            BlockKey::physical(0x3000, 0, 1)
        }

        fn execute_block(
            &mut self,
            key: BlockKey,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome {
                key,
                next_pc: 0x3010,
                cycles_consumed: budget.max_cycles,
                instructions_retired: budget.max_instructions + 1,
                end_time: budget.end_time(budget.max_cycles).unwrap(),
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: true,
            })
        }

        fn step_exact_fallback(
            &mut self,
            _reason: FallbackReason,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome::fallback(
                self.current_key(),
                budget,
                FallbackReason::GuardFailed,
            ))
        }
    }

    #[test]
    fn driver_rejects_fallback_after_side_effect() {
        let mut driver = BlockDriver::new();
        let mut exec = DirtyFallbackExecutor;
        let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 8, 8);
        let err = driver.step(&mut exec, budget).unwrap_err();
        assert_eq!(
            err,
            ScheduleError::FallbackAfterSideEffect {
                reason: FallbackReason::GuardFailed,
                cycles_consumed: 0,
                instructions_retired: 0,
                committed_side_effects: true,
            }
        );
    }

    #[test]
    fn driver_rejects_budget_overshoot() {
        let mut driver = BlockDriver::new();
        let mut exec = OvershootingExecutor;
        let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 4, 8);
        let err = driver.step(&mut exec, budget).unwrap_err();
        assert_eq!(
            err,
            ScheduleError::BudgetExceeded {
                allowed: 4,
                consumed: 5,
            }
        );
    }

    #[test]
    fn driver_rejects_instruction_budget_overshoot() {
        let mut driver = BlockDriver::new();
        let mut exec = RetiringTooManyExecutor;
        let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 4, 3);
        let err = driver.step(&mut exec, budget).unwrap_err();
        assert_eq!(
            err,
            ScheduleError::InstructionBudgetExceeded {
                allowed: 3,
                retired: 4,
            }
        );
    }

    struct UnresolvedFallbackExecutor;

    impl BlockScheduler for UnresolvedFallbackExecutor {
        type Error = Infallible;

        fn current_key(&self) -> BlockKey {
            BlockKey::physical(0x4000, 0, 1)
        }

        fn execute_block(
            &mut self,
            key: BlockKey,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome::fallback(
                key,
                budget,
                FallbackReason::GuardFailed,
            ))
        }

        fn step_exact_fallback(
            &mut self,
            reason: FallbackReason,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            // Bug: terminal Exact fallback refuses to resolve and returns FallbackToExact again.
            Ok(BlockStepOutcome::fallback(
                self.current_key(),
                budget,
                reason,
            ))
        }
    }

    #[test]
    fn driver_rejects_unresolved_exact_fallback() {
        let mut driver = BlockDriver::new();
        let mut exec = UnresolvedFallbackExecutor;
        let budget = BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 4, 4);
        let err = driver.step(&mut exec, budget).unwrap_err();
        assert_eq!(
            err,
            ScheduleError::UnresolvedExactFallback {
                reason: FallbackReason::GuardFailed,
            }
        );
    }

    struct IdleTestExecutor {
        instructions_per_iter: u32,
        last_idle_skipped: Option<u64>,
    }

    impl BlockScheduler for IdleTestExecutor {
        type Error = Infallible;

        fn current_key(&self) -> BlockKey {
            BlockKey::physical(0x5000, 0, 1)
        }

        fn detect_idle_loop(
            &self,
            _key: BlockKey,
            _budget: BlockBudget,
        ) -> Option<super::IdleLoopHint> {
            Some(super::IdleLoopHint {
                loop_cycles: NonZeroU64::new(2).unwrap(),
                instructions_per_iter: self.instructions_per_iter,
                next_pc: 0x5000,
            })
        }

        fn advance_idle(
            &mut self,
            hint: super::IdleLoopHint,
            cycles_skipped: u64,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            self.last_idle_skipped = Some(cycles_skipped);
            let iters = cycles_skipped / hint.loop_cycles.get();
            let retired =
                u32::try_from(iters * u64::from(hint.instructions_per_iter)).unwrap_or(u32::MAX);
            Ok(BlockStepOutcome {
                key: self.current_key(),
                next_pc: hint.next_pc,
                cycles_consumed: cycles_skipped,
                instructions_retired: retired,
                end_time: budget.end_time(cycles_skipped).unwrap(),
                exit: BlockExit::IdleWait { cycles_skipped },
                committed_side_effects: false,
            })
        }

        fn execute_block(
            &mut self,
            key: BlockKey,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome {
                key,
                next_pc: key.pc,
                cycles_consumed: 2,
                instructions_retired: 1,
                end_time: budget.end_time(2).unwrap(),
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            })
        }

        fn step_exact_fallback(
            &mut self,
            _reason: FallbackReason,
            budget: BlockBudget,
        ) -> Result<BlockStepOutcome, Self::Error> {
            Ok(BlockStepOutcome {
                key: self.current_key(),
                next_pc: 0x5000,
                cycles_consumed: 1,
                instructions_retired: 1,
                end_time: budget.end_time(1).unwrap(),
                exit: BlockExit::BudgetExhausted,
                committed_side_effects: false,
            })
        }
    }

    #[test]
    fn idle_collapse_respects_instruction_budget_and_handles_zero_instr_per_iter() {
        let mut driver = BlockDriver::new();

        // 20 cycles available (10 iters) but only 7 instructions (3/iter => at most 2 iters = 4 cycles).
        let mut exec = IdleTestExecutor {
            instructions_per_iter: 3,
            last_idle_skipped: None,
        };
        let step = driver
            .step(
                &mut exec,
                BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 20, 7),
            )
            .expect("clamped idle collapse succeeds");
        assert!(step.idle_collapsed);
        assert_eq!(exec.last_idle_skipped, Some(4));
        assert_eq!(step.outcome.instructions_retired, 6);

        // max_instructions=2 < instructions_per_iter=3 => 0 complete iters => skip idle collapse.
        let mut exec_skip = IdleTestExecutor {
            instructions_per_iter: 3,
            last_idle_skipped: None,
        };
        let step_skip = driver
            .step(
                &mut exec_skip,
                BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 20, 2),
            )
            .expect("falls through to execute_block cleanly");
        assert!(!step_skip.idle_collapsed);
        assert_eq!(exec_skip.last_idle_skipped, None);

        // instructions_per_iter=0 must not divide by zero and clamps only by cycles.
        let mut exec_zero = IdleTestExecutor {
            instructions_per_iter: 0,
            last_idle_skipped: None,
        };
        let step_zero = driver
            .step(
                &mut exec_zero,
                BlockBudget::new(Time::dc(0), NonZeroU64::new(10).unwrap(), 9, 1),
            )
            .expect("zero instructions_per_iter works without division by zero");
        assert!(step_zero.idle_collapsed);
        assert_eq!(exec_zero.last_idle_skipped, Some(8));
    }
}
