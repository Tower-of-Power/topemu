// SPDX-License-Identifier: MPL-2.0
//! Exact-vs-Play lockstep acceptance harness (ADR-0095 §4).
//!
//! Drives an Exact reference implementation and a Play candidate side-by-side
//! over identical scripted inputs and [`BlockBudget`] horizons, verifying
//! bit-identical architectural state snapshots, observable bus/memory event
//! logs, and exception/IRQ sequences at every check boundary.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §4
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §§2–3, §7.4
//! - `docs/process/FAST-PATHS.md`

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::fmt;
use core::num::NonZeroU64;

use top_time::Time;

use crate::budget::{BlockBudget, FallbackReason};

/// Deterministic architectural state snapshot captured at a check boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArchStateSnapshot {
    /// Architectural program counter.
    pub pc: u64,
    /// Cumulative guest cycle counter.
    pub cycles: u64,
    /// Current machine clock-domain timestamp.
    pub time: Time,
    /// Packed execution/FPU/privilege mode bits.
    pub mode: u32,
    /// Active address-space identifier.
    pub asid: u16,
    /// Packed architectural condition/status flags.
    pub flags: u64,
    /// Named architectural registers (GPRs, banked registers, FPU, control)
    /// stored in deterministic sorted order.
    pub registers: BTreeMap<&'static str, u64>,
}

impl ArchStateSnapshot {
    /// Builds an empty snapshot at `(pc, cycles, time)`.
    #[must_use]
    pub fn new(pc: u64, cycles: u64, time: Time) -> Self {
        Self {
            pc,
            cycles,
            time,
            mode: 0,
            asid: 0,
            flags: 0,
            registers: BTreeMap::new(),
        }
    }

    /// Sets packed execution/FPU mode bits.
    #[must_use]
    pub const fn with_mode(mut self, mode: u32) -> Self {
        self.mode = mode;
        self
    }

    /// Sets active ASID.
    #[must_use]
    pub const fn with_asid(mut self, asid: u16) -> Self {
        self.asid = asid;
        self
    }

    /// Sets packed architectural flags.
    #[must_use]
    pub const fn with_flags(mut self, flags: u64) -> Self {
        self.flags = flags;
        self
    }

    /// Inserts or updates a named architectural register.
    #[must_use]
    pub fn with_reg(mut self, name: &'static str, value: u64) -> Self {
        self.registers.insert(name, value);
        self
    }

    /// Compares `self` (Exact reference) against `actual` (Play candidate) and
    /// returns the first differing field, if any.
    #[must_use]
    pub fn diff(&self, actual: &Self) -> Option<DivergenceKind> {
        if self.pc != actual.pc {
            return Some(DivergenceKind::PcMismatch {
                expected: self.pc,
                actual: actual.pc,
            });
        }
        if self.cycles != actual.cycles {
            return Some(DivergenceKind::CycleMismatch {
                expected: self.cycles,
                actual: actual.cycles,
            });
        }
        if self.time != actual.time {
            return Some(DivergenceKind::TimeMismatch {
                expected: self.time,
                actual: actual.time,
            });
        }
        if self.mode != actual.mode {
            return Some(DivergenceKind::ModeMismatch {
                expected: self.mode,
                actual: actual.mode,
            });
        }
        if self.asid != actual.asid {
            return Some(DivergenceKind::AsidMismatch {
                expected: self.asid,
                actual: actual.asid,
            });
        }
        if self.flags != actual.flags {
            return Some(DivergenceKind::FlagsMismatch {
                expected: self.flags,
                actual: actual.flags,
            });
        }
        if self.registers.len() != actual.registers.len() {
            return Some(DivergenceKind::RegisterSetMismatch {
                exact_count: self.registers.len(),
                play_count: actual.registers.len(),
            });
        }
        for (&name, &expected) in &self.registers {
            match actual.registers.get(name) {
                Some(&play_val) if play_val == expected => {}
                Some(&play_val) => {
                    return Some(DivergenceKind::RegisterMismatch(StateDiff {
                        field: name,
                        expected,
                        actual: play_val,
                    }));
                }
                None => {
                    return Some(DivergenceKind::MissingRegister { field: name });
                }
            }
        }
        None
    }
}

/// Classification of an observable bus, memory, or maintenance event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BusEventKind {
    Read,
    Write,
    DmaWrite,
    DeviceIo,
    CacheInvalidate,
    TlbFlush,
}

/// One observable bus/memory transaction recorded during a lockstep horizon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusEvent {
    /// Guest cycle at which the event occurred.
    pub cycle: u64,
    /// Kind of observable event.
    pub kind: BusEventKind,
    /// Guest address associated with the event.
    pub address: u64,
    /// Width in bytes (`1`, `2`, `4`, `8`, or `0` for non-sized flushes).
    pub width: u8,
    /// Value read, written, or event payload.
    pub value: u64,
}

/// One observable exception or interrupt delivery recorded during a horizon.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExceptionEvent {
    /// Guest cycle at which the exception or IRQ was taken.
    pub cycle: u64,
    /// Architecture-specific exception code or interrupt vector.
    pub vector: u32,
    /// Optional faulting logical address (for MMU/bus exceptions).
    pub fault_address: Option<u64>,
}

/// Complete observable result of stepping one [`LockstepSubject`] to a horizon.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepTrace {
    /// Architectural state snapshot at the end of the horizon.
    pub snapshot: ArchStateSnapshot,
    /// Ordered observable bus/memory events emitted during this horizon.
    pub bus_events: Vec<BusEvent>,
    /// Ordered exceptions/IRQs taken during this horizon.
    pub exceptions: Vec<ExceptionEvent>,
    /// `true` if the subject fell back to Exact at least once during this step.
    pub fell_back_to_exact: bool,
    /// Last fallback reason recorded during this step, if any.
    pub fallback_reason: Option<FallbackReason>,
    /// Every fallback reason observed during this horizon, in order.
    pub fallback_reasons: Vec<FallbackReason>,
    /// Total guest cycles skipped via idle-loop collapse during this step.
    pub idle_cycles_skipped: u64,
}

impl StepTrace {
    /// Builds a minimal trace with no bus events or exceptions.
    #[must_use]
    pub fn from_snapshot(snapshot: ArchStateSnapshot) -> Self {
        Self {
            snapshot,
            bus_events: Vec::new(),
            exceptions: Vec::new(),
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        }
    }

    /// Records a fallback to Exact with `reason` during this horizon.
    pub fn record_fallback(&mut self, reason: FallbackReason) {
        self.fell_back_to_exact = true;
        self.fallback_reason = Some(reason);
        self.fallback_reasons.push(reason);
    }

    /// Returns `true` if `requested` was specifically observed as a fallback
    /// reason during this horizon.
    #[must_use]
    pub fn observed_fallback(&self, requested: FallbackReason) -> bool {
        self.fell_back_to_exact
            && (self.fallback_reason == Some(requested)
                || self.fallback_reasons.contains(&requested))
    }
}

/// Single named scalar field difference between Exact and Play.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StateDiff {
    pub field: &'static str,
    pub expected: u64,
    pub actual: u64,
}

/// Exact category of first divergence found at a lockstep check boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DivergenceKind {
    PcMismatch {
        expected: u64,
        actual: u64,
    },
    CycleMismatch {
        expected: u64,
        actual: u64,
    },
    TimeMismatch {
        expected: Time,
        actual: Time,
    },
    ModeMismatch {
        expected: u32,
        actual: u32,
    },
    AsidMismatch {
        expected: u16,
        actual: u16,
    },
    FlagsMismatch {
        expected: u64,
        actual: u64,
    },
    RegisterSetMismatch {
        exact_count: usize,
        play_count: usize,
    },
    MissingRegister {
        field: &'static str,
    },
    RegisterMismatch(StateDiff),
    BusEventCountMismatch {
        expected: usize,
        actual: usize,
    },
    BusEventMismatch {
        event_index: usize,
        expected: BusEvent,
        actual: BusEvent,
    },
    ExceptionCountMismatch {
        expected: usize,
        actual: usize,
    },
    ExceptionMismatch {
        event_index: usize,
        expected: ExceptionEvent,
        actual: ExceptionEvent,
    },
    /// A forced guard failure was requested on Play, yet Play did not fall back
    /// to Exact.
    ForcedFallbackNotTaken {
        requested: FallbackReason,
    },
}

/// First-divergence diagnostic report produced by [`LockstepHarness`]
/// (ADR-0095 §4.3).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DivergenceReport {
    /// Zero-based lockstep step index where the divergence occurred (`0` if
    /// initial states disagreed before the first step).
    pub step_index: u64,
    /// Exact reference PC at the check boundary.
    pub exact_pc: u64,
    /// Play candidate PC at the check boundary.
    pub play_pc: u64,
    /// Exact reference cycle counter at the check boundary.
    pub exact_cycle: u64,
    /// Play candidate cycle counter at the check boundary.
    pub play_cycle: u64,
    /// Exact reference domain timestamp at the check boundary.
    pub exact_time: Time,
    /// Play candidate domain timestamp at the check boundary.
    pub play_time: Time,
    /// First differing field or event.
    pub kind: DivergenceKind,
}

impl fmt::Display for DivergenceReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "lockstep divergence at step {} (exact pc={:#x} cycle={}, play pc={:#x} cycle={}): {:?}",
            self.step_index,
            self.exact_pc,
            self.exact_cycle,
            self.play_pc,
            self.play_cycle,
            self.kind
        )
    }
}

/// Either an Exact reference or a Play candidate driven by [`LockstepHarness`].
pub trait LockstepSubject {
    /// Scripted input event delivered identically to both subjects.
    type Input: Copy;
    /// Subject-specific execution error.
    type Error: fmt::Debug;

    /// Applies one scripted external input (button state, IRQ line, DMA
    /// stimulus) before the next horizon.
    fn apply_input(&mut self, input: Self::Input);

    /// Runs the subject up to `budget` and returns the state snapshot and
    /// observable event logs at the boundary.
    ///
    /// # Errors
    /// Returns `Self::Error` if execution failed.
    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error>;

    /// Returns the subject's current architectural state snapshot without
    /// advancing time.
    fn snapshot(&self) -> ArchStateSnapshot;

    /// Arms or clears deterministic forced-guard-failure fallback on this
    /// subject (required for Play candidates per ADR-0095 §4.4).
    fn set_forced_fallback(&mut self, _reason: Option<FallbackReason>) {}
}

/// One scripted horizon step fed to [`LockstepHarness`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LockstepStep<I> {
    /// Optional external input applied to both Exact and Play before stepping.
    pub input: Option<I>,
    /// Guest cycle horizon for this check boundary.
    pub horizon_cycles: u64,
    /// Maximum instructions per block call within this horizon.
    pub max_instructions: u32,
    /// Whether idle-loop collapse is permitted on Play during this step.
    pub allow_idle_collapse: bool,
    /// If `Some(reason)`, injects a forced guard failure on Play and asserts
    /// that Play fell back to Exact with zero divergence.
    pub force_play_fallback: Option<FallbackReason>,
}

impl<I> LockstepStep<I> {
    /// Builds a standard lockstep step with no input and no forced fallback.
    #[must_use]
    pub const fn new(horizon_cycles: u64, max_instructions: u32) -> Self {
        Self {
            input: None,
            horizon_cycles,
            max_instructions,
            allow_idle_collapse: true,
            force_play_fallback: None,
        }
    }

    /// Attaches an external input event to this step.
    #[must_use]
    pub fn with_input(mut self, input: I) -> Self {
        self.input = Some(input);
        self
    }

    /// Arms a forced guard failure on Play for this step.
    #[must_use]
    pub const fn with_forced_fallback(mut self, reason: FallbackReason) -> Self {
        self.force_play_fallback = Some(reason);
        self
    }

    /// Enables or disables idle-loop collapse on this step.
    #[must_use]
    pub const fn with_idle_collapse(mut self, allow: bool) -> Self {
        self.allow_idle_collapse = allow;
        self
    }
}

/// Error returned by [`LockstepHarness`] when either subject errors or they
/// diverge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LockstepError<EE, PE> {
    /// The Exact reference returned an error.
    ExactFailed(EE),
    /// The Play candidate returned an error.
    PlayFailed(PE),
    /// Exact and Play diverged at a check boundary.
    Divergence(Box<DivergenceReport>),
}

/// Summary returned after [`LockstepHarness::run_script`] completes with zero
/// divergences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LockstepSummary {
    pub steps_verified: u64,
    pub final_pc: u64,
    pub final_cycle: u64,
    pub final_time: Time,
    pub total_bus_events: u64,
    pub total_exceptions: u64,
    pub play_fallbacks: u64,
    pub idle_cycles_skipped: u64,
}

/// Drives an Exact reference (`E`) and a Play candidate (`P`) side-by-side and
/// halts at the first architectural, bus, or exception divergence.
#[derive(Clone, Debug)]
pub struct LockstepHarness<E, P> {
    exact: E,
    play: P,
    cycle_ticks: NonZeroU64,
    step_index: u64,
    total_bus_events: u64,
    total_exceptions: u64,
    play_fallbacks: u64,
    idle_cycles_skipped: u64,
}

impl<E, P, I> LockstepHarness<E, P>
where
    I: Copy,
    E: LockstepSubject<Input = I>,
    P: LockstepSubject<Input = I>,
{
    /// Creates a new harness pairing `exact` (reference) and `play`
    /// (candidate) on a shared guest clock period `cycle_ticks`.
    #[must_use]
    pub const fn new(exact: E, play: P, cycle_ticks: NonZeroU64) -> Self {
        Self {
            exact,
            play,
            cycle_ticks,
            step_index: 0,
            total_bus_events: 0,
            total_exceptions: 0,
            play_fallbacks: 0,
            idle_cycles_skipped: 0,
        }
    }

    /// Borrows the Exact reference subject.
    #[must_use]
    pub const fn exact(&self) -> &E {
        &self.exact
    }

    /// Borrows the Play candidate subject.
    #[must_use]
    pub const fn play(&self) -> &P {
        &self.play
    }

    /// Mutably borrows the Exact reference subject.
    pub fn exact_mut(&mut self) -> &mut E {
        &mut self.exact
    }

    /// Mutably borrows the Play candidate subject.
    pub fn play_mut(&mut self) -> &mut P {
        &mut self.play
    }

    /// Verifies that both subjects start from bit-identical architectural
    /// state before stepping.
    ///
    /// # Errors
    /// Returns [`DivergenceReport`] if the initial snapshots disagree.
    pub fn verify_initial_state(&self) -> Result<(), Box<DivergenceReport>> {
        let exact_snap = self.exact.snapshot();
        let play_snap = self.play.snapshot();
        if let Some(kind) = exact_snap.diff(&play_snap) {
            return Err(Box::new(DivergenceReport {
                step_index: self.step_index,
                exact_pc: exact_snap.pc,
                play_pc: play_snap.pc,
                exact_cycle: exact_snap.cycles,
                play_cycle: play_snap.cycles,
                exact_time: exact_snap.time,
                play_time: play_snap.time,
                kind,
            }));
        }
        Ok(())
    }

    /// Runs one scripted step on both Exact and Play and compares all
    /// architectural and observable event outputs at the boundary.
    ///
    /// # Errors
    /// Returns [`LockstepError`] if either subject fails or the outputs
    /// diverge.
    pub fn step(&mut self, spec: LockstepStep<I>) -> Result<(), LockstepError<E::Error, P::Error>> {
        if let Some(input) = spec.input {
            self.exact.apply_input(input);
            self.play.apply_input(input);
        }

        let start_time = self.exact.snapshot().time;
        let exact_budget = BlockBudget::new(
            start_time,
            self.cycle_ticks,
            spec.horizon_cycles,
            spec.max_instructions,
        )
        .with_idle_collapse(false);
        let play_budget = exact_budget.with_idle_collapse(spec.allow_idle_collapse);

        self.play.set_forced_fallback(spec.force_play_fallback);
        let exact_trace = self
            .exact
            .run_to_horizon(exact_budget)
            .map_err(LockstepError::ExactFailed)?;
        let play_result = self.play.run_to_horizon(play_budget);
        self.play.set_forced_fallback(None);
        let play_trace = play_result.map_err(LockstepError::PlayFailed)?;

        if let Some(report) = compare_traces(
            self.step_index,
            &exact_trace,
            &play_trace,
            spec.force_play_fallback,
        ) {
            return Err(LockstepError::Divergence(Box::new(report)));
        }

        self.step_index = self.step_index.saturating_add(1);
        self.total_bus_events = self
            .total_bus_events
            .saturating_add(exact_trace.bus_events.len() as u64);
        self.total_exceptions = self
            .total_exceptions
            .saturating_add(exact_trace.exceptions.len() as u64);
        if play_trace.fell_back_to_exact {
            self.play_fallbacks = self.play_fallbacks.saturating_add(1);
        }
        self.idle_cycles_skipped = self
            .idle_cycles_skipped
            .saturating_add(play_trace.idle_cycles_skipped);
        Ok(())
    }

    /// Verifies initial state equality and runs every step in `script`.
    ///
    /// # Errors
    /// Returns [`LockstepError`] on the first mismatch or subject error.
    pub fn run_script(
        &mut self,
        script: &[LockstepStep<I>],
    ) -> Result<LockstepSummary, LockstepError<E::Error, P::Error>> {
        self.verify_initial_state()
            .map_err(LockstepError::Divergence)?;
        for &step in script {
            self.step(step)?;
        }
        let final_snap = self.exact.snapshot();
        Ok(LockstepSummary {
            steps_verified: self.step_index,
            final_pc: final_snap.pc,
            final_cycle: final_snap.cycles,
            final_time: final_snap.time,
            total_bus_events: self.total_bus_events,
            total_exceptions: self.total_exceptions,
            play_fallbacks: self.play_fallbacks,
            idle_cycles_skipped: self.idle_cycles_skipped,
        })
    }
}

fn compare_traces(
    step_index: u64,
    exact: &StepTrace,
    play: &StepTrace,
    forced_fallback: Option<FallbackReason>,
) -> Option<DivergenceReport> {
    let make_report = |kind: DivergenceKind| DivergenceReport {
        step_index,
        exact_pc: exact.snapshot.pc,
        play_pc: play.snapshot.pc,
        exact_cycle: exact.snapshot.cycles,
        play_cycle: play.snapshot.cycles,
        exact_time: exact.snapshot.time,
        play_time: play.snapshot.time,
        kind,
    };

    if let Some(kind) = exact.snapshot.diff(&play.snapshot) {
        return Some(make_report(kind));
    }

    for (event_index, (&expected, &actual)) in exact
        .bus_events
        .iter()
        .zip(play.bus_events.iter())
        .enumerate()
    {
        if expected != actual {
            return Some(make_report(DivergenceKind::BusEventMismatch {
                event_index,
                expected,
                actual,
            }));
        }
    }
    if exact.bus_events.len() != play.bus_events.len() {
        return Some(make_report(DivergenceKind::BusEventCountMismatch {
            expected: exact.bus_events.len(),
            actual: play.bus_events.len(),
        }));
    }

    for (event_index, (&expected, &actual)) in exact
        .exceptions
        .iter()
        .zip(play.exceptions.iter())
        .enumerate()
    {
        if expected != actual {
            return Some(make_report(DivergenceKind::ExceptionMismatch {
                event_index,
                expected,
                actual,
            }));
        }
    }
    if exact.exceptions.len() != play.exceptions.len() {
        return Some(make_report(DivergenceKind::ExceptionCountMismatch {
            expected: exact.exceptions.len(),
            actual: play.exceptions.len(),
        }));
    }

    if let Some(requested) = forced_fallback {
        if !play.observed_fallback(requested) {
            return Some(make_report(DivergenceKind::ForcedFallbackNotTaken {
                requested,
            }));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use core::convert::Infallible;
    use core::num::NonZeroU64;

    use top_time::Time;

    use super::{
        ArchStateSnapshot, BusEvent, BusEventKind, DivergenceKind, ExceptionEvent, LockstepError,
        LockstepHarness, LockstepStep, LockstepSubject, StepTrace, compare_traces,
    };
    use crate::budget::{BlockBudget, FallbackReason};

    struct RecordingSubject {
        last_allow_idle: Option<bool>,
        snap: ArchStateSnapshot,
        forced: Option<FallbackReason>,
        report_unrelated_fallback: bool,
    }

    impl RecordingSubject {
        fn new() -> Self {
            Self {
                last_allow_idle: None,
                snap: ArchStateSnapshot::new(0x1000, 0, Time::dc(0)),
                forced: None,
                report_unrelated_fallback: false,
            }
        }
    }

    impl LockstepSubject for RecordingSubject {
        type Input = ();
        type Error = Infallible;

        fn apply_input(&mut self, (): Self::Input) {}

        fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
            self.last_allow_idle = Some(budget.allow_idle_collapse);
            let mut trace = StepTrace::from_snapshot(self.snap.clone());
            if self.report_unrelated_fallback {
                trace.record_fallback(FallbackReason::GuardFailed);
            } else if let Some(reason) = self.forced {
                trace.record_fallback(reason);
            }
            Ok(trace)
        }

        fn snapshot(&self) -> ArchStateSnapshot {
            self.snap.clone()
        }

        fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
            self.forced = reason;
        }
    }

    #[test]
    fn exact_always_disables_idle_collapse_while_play_keeps_step_setting() {
        let mut harness = LockstepHarness::new(
            RecordingSubject::new(),
            RecordingSubject::new(),
            NonZeroU64::new(10).unwrap(),
        );
        harness
            .step(LockstepStep::new(10, 8).with_idle_collapse(true))
            .expect("lockstep pass");
        assert_eq!(harness.exact().last_allow_idle, Some(false));
        assert_eq!(harness.play().last_allow_idle, Some(true));
    }

    #[test]
    fn unrelated_fallback_does_not_satisfy_forced_fallback_requirement() {
        let mut play = RecordingSubject::new();
        play.report_unrelated_fallback = true;
        let mut harness =
            LockstepHarness::new(RecordingSubject::new(), play, NonZeroU64::new(10).unwrap());
        let LockstepError::Divergence(report) = harness
            .step(LockstepStep::new(10, 8).with_forced_fallback(FallbackReason::ForcedByTest))
            .unwrap_err();
        assert_eq!(
            report.kind,
            DivergenceKind::ForcedFallbackNotTaken {
                requested: FallbackReason::ForcedByTest,
            }
        );
    }

    #[test]
    fn common_event_prefix_is_compared_before_event_count_mismatch() {
        let snap = ArchStateSnapshot::new(0x1000, 10, Time::dc(100));
        let ev_a = BusEvent {
            cycle: 1,
            kind: BusEventKind::Write,
            address: 0x10,
            width: 4,
            value: 1,
        };
        let ev_b = BusEvent {
            cycle: 2,
            kind: BusEventKind::Write,
            address: 0x14,
            width: 4,
            value: 2,
        };
        let ev_x = BusEvent {
            cycle: 1,
            kind: BusEventKind::Write,
            address: 0x10,
            width: 4,
            value: 99,
        };

        let mut exact = StepTrace::from_snapshot(snap.clone());
        exact.bus_events = vec![ev_a, ev_b];
        let mut play = StepTrace::from_snapshot(snap.clone());
        play.bus_events = vec![ev_x];

        let report = compare_traces(0, &exact, &play, None).expect("must report divergence");
        assert_eq!(
            report.kind,
            DivergenceKind::BusEventMismatch {
                event_index: 0,
                expected: ev_a,
                actual: ev_x,
            }
        );

        let exc_a = ExceptionEvent {
            cycle: 3,
            vector: 0x100,
            fault_address: Some(0x20),
        };
        let exc_b = ExceptionEvent {
            cycle: 4,
            vector: 0x120,
            fault_address: None,
        };
        let exc_x = ExceptionEvent {
            cycle: 3,
            vector: 0x140,
            fault_address: Some(0x20),
        };
        let mut exact_exc = StepTrace::from_snapshot(snap.clone());
        exact_exc.exceptions = vec![exc_a, exc_b];
        let mut play_exc = StepTrace::from_snapshot(snap);
        play_exc.exceptions = vec![exc_x];

        let exc_report =
            compare_traces(0, &exact_exc, &play_exc, None).expect("must report divergence");
        assert_eq!(
            exc_report.kind,
            DivergenceKind::ExceptionMismatch {
                event_index: 0,
                expected: exc_a,
                actual: exc_x,
            }
        );
    }
}
