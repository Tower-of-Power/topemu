// SPDX-License-Identifier: MPL-2.0
//! Per-routine cycle and call counts for the Pocket's two CPUs.
//!
//! The profiler is built on the retired instruction stream that already feeds the call
//! history, so it needs no extra hook in the core. It is off by default, and while it
//! is on every run takes the observed path. The TLCS-900/H and the sound Z80 are
//! profiled side by side with the same rules and separate tables, stacks and loss
//! counters. The two CPUs overlap in time, so their totals are not additive.
//!
//! - **Cost.** An instruction costs the Pocket scheduler ticks from the edge at which
//!   decode consumes its first byte to the edge at which decode consumes the first
//!   byte of the next instruction. Wait states, the entry of an interrupt that the
//!   instruction was interrupted by and time spent halted charge the instruction
//!   before them. A TLCS-900/H block repeat is one instruction, so one entry holds all
//!   of its iterations. The Z80 refetches every iteration of a repeat, so each element
//!   is one instruction. The Z80's start edge is the edge its instruction event is
//!   stamped with, and an instruction that never retired (the sound gate reset the CPU
//!   under it) costs nothing and resets the stack.
//! - **Routines.** `CALL`, `CALR` and `SWI` push a frame whose entry is the address
//!   control arrives at, and `RET`, `RETD` and `RETI` pop it. A change of flow that no
//!   control instruction explains opens a frame for the interrupt handler. The Z80's
//!   `CALL` and `RST` push a frame, `RET`, `RETI` and `RETN` pop one, and an accepted
//!   interrupt (maskable or not) that pushed a return address opens a frame for the
//!   handler, after the frame of a call that the interrupt followed. An
//!   instruction's cost is self cost for the innermost frame and inclusive cost for
//!   every frame on the stack, so recursion contributes once per active frame.
//! - **Roots.** When no frame is live the first instruction seen opens an inferred one
//!   at its own address. What the inferred frame accumulates is also counted as
//!   approximate, as is a stack reset by an unmatched return. The stack is not
//!   compared with `XSP`, so a routine left by a jump or a stack switch keeps its frame
//!   until a return pops it.
//! - **Staging.** A run can be rewound after the observer saw an instruction retire,
//!   so the observer stages one record per retired instruction and the session applies
//!   them when the pass is retained. A pass that overflows its staging area keeps the
//!   records it has, counts the rest as dropped, with the ticks they cost, and resets the
//!   stack. The totals hold what was applied, so the total ticks plus the dropped ticks
//!   are the whole of the observed run.

use alloc::{collections::BTreeMap, vec::Vec};
use top_host_api::{
    MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, MAX_PROFILE_STACK_DEPTH, NgpProfilerView,
    ProfileAddress, ProfileCost, ProfileCpu, ProfileFunction, ProfileLoss, ProfilePc, Time,
};

/// Retired instructions staged per pass and CPU.
pub(super) const MAX_STAGED: usize = 1 << 18;

/// How control left an instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Flow {
    Plain,
    /// A call that enters the routine at the address.
    Call(u32),
    Return,
    /// An interrupt or exception that enters its handler at the address.
    Interrupt(u32),
    /// The sound Z80's next instruction did not start where the previous one left control:
    /// the sound gate reset the CPU or a debugger poke moved it. The record carries the
    /// instruction's own time up to its retirement, and the stack context goes.
    Lost,
    /// The sound Z80's instruction never retired, because the sound gate reset the CPU
    /// under it. The record costs nothing and counts no execution, and the stack goes.
    Abandoned,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Retired {
    pub pc: u32,
    pub ticks: u64,
    pub flow: Flow,
    /// A handler entered after the instruction's own flow, as when an interrupt follows a
    /// call. The main CPU's records never carry one: its handler entry is the instruction's
    /// own flow.
    pub entered: Option<u32>,
}

impl Retired {
    pub(super) const fn new(pc: u32, ticks: u64, flow: Flow) -> Self {
        Self {
            pc,
            ticks,
            flow,
            entered: None,
        }
    }

    /// An instruction that never retired.
    pub(super) const fn abandoned(pc: u32) -> Self {
        Self::new(pc, 0, Flow::Abandoned)
    }
}

/// Retired instructions of one CPU in the pass in progress.
#[derive(Default)]
pub(super) struct Stage {
    pub events: Vec<Retired>,
    pub dropped: u64,
    /// The ticks those dropped records cost.
    pub dropped_ticks: u64,
}

impl Stage {
    pub(super) fn push(&mut self, event: Retired) {
        if self.events.len() < MAX_STAGED {
            self.events.push(event);
        } else {
            self.dropped = self.dropped.saturating_add(1);
            self.dropped_ticks = self.dropped_ticks.saturating_add(event.ticks);
        }
    }

    /// Forget the pass.
    pub(super) fn discard(&mut self) {
        self.events.clear();
        self.dropped = 0;
        self.dropped_ticks = 0;
    }

    /// The length and drop counters to return to on a rewind.
    pub(super) fn mark(&self) -> (usize, u64, u64) {
        (self.events.len(), self.dropped, self.dropped_ticks)
    }

    pub(super) fn rewind(&mut self, (len, dropped, dropped_ticks): (usize, u64, u64)) {
        self.events.truncate(len);
        self.dropped = dropped;
        self.dropped_ticks = dropped_ticks;
    }
}

/// The staged records of both CPUs.
#[derive(Default)]
pub(super) struct Stages {
    pub tlcs: Stage,
    pub z80: Stage,
}

impl Stages {
    pub(super) fn discard(&mut self) {
        self.tlcs.discard();
        self.z80.discard();
    }

    pub(super) fn mark(&self) -> [(usize, u64, u64); 2] {
        [self.tlcs.mark(), self.z80.mark()]
    }

    pub(super) fn rewind(&mut self, mark: [(usize, u64, u64); 2]) {
        self.tlcs.rewind(mark[0]);
        self.z80.rewind(mark[1]);
    }
}

#[derive(Clone, Copy, Default)]
struct Cost {
    executions: u64,
    ticks: u64,
}

impl Cost {
    fn add(&mut self, ticks: u64, executions: u64) {
        self.executions = self.executions.saturating_add(executions);
        self.ticks = self.ticks.saturating_add(ticks);
    }

    fn view(self) -> ProfileCost {
        ProfileCost {
            executions: self.executions,
            ticks: self.ticks,
        }
    }
}

fn omit(cost: &mut ProfileCost, ticks: u64) {
    cost.executions = cost.executions.saturating_add(1);
    cost.ticks = cost.ticks.saturating_add(ticks);
}

#[derive(Default)]
struct Function {
    entries: u64,
    own: Cost,
    inclusive: Cost,
    approximate_own: Cost,
    approximate_inclusive: Cost,
}

#[derive(Clone, Copy)]
struct Frame {
    entry: u32,
    approximate: bool,
}

/// The tables, stack and loss counters of one CPU.
#[derive(Default)]
struct CpuProfile {
    total: Cost,
    pcs: BTreeMap<u32, Cost>,
    functions: BTreeMap<u32, Function>,
    stack: Vec<Frame>,
    /// The call tree: every retired instruction charged to its live chain.
    calls: super::call_paths::CallPaths,
    loss: ProfileLoss,
}

pub(super) struct Profiler {
    epoch: u64,
    through: Option<Time>,
    gaps: u64,
    tlcs: CpuProfile,
    z80: CpuProfile,
}

impl Profiler {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            through: None,
            gaps: 0,
            tlcs: CpuProfile::default(),
            z80: CpuProfile::default(),
        }
    }

    pub(super) const fn through(&self) -> Option<Time> {
        self.through
    }

    pub(super) fn set_through(&mut self, cut: Time) {
        self.through = Some(cut);
    }

    /// Drop the totals and start a new epoch. The stack context goes with them.
    pub(super) fn clear(&mut self) {
        *self = Self::new(self.epoch.wrapping_add(1));
    }

    /// The run skipped or lost an interval: the instruction in flight and the stack
    /// context of both CPUs are gone.
    pub(super) fn gap(&mut self) {
        self.gaps = self.gaps.saturating_add(1);
        self.tlcs.stack.clear();
        self.z80.stack.clear();
    }

    /// Apply the instructions of a retained pass.
    pub(super) fn apply(&mut self, stages: &mut Stages) {
        self.tlcs.apply(&mut stages.tlcs);
        self.z80.apply(&mut stages.z80);
    }

    pub(super) fn view(&self) -> NgpProfilerView {
        NgpProfilerView {
            epoch: self.epoch,
            through: self.through,
            gaps: self.gaps,
            tlcs900h: self.tlcs.view(),
            z80: self.z80.view(),
        }
    }
}

impl CpuProfile {
    fn apply(&mut self, stage: &mut Stage) {
        for event in stage.events.drain(..) {
            self.retire(event);
        }
        if stage.dropped != 0 {
            self.loss.dropped_events = self.loss.dropped_events.saturating_add(stage.dropped);
            self.loss.dropped_ticks = self.loss.dropped_ticks.saturating_add(stage.dropped_ticks);
            stage.dropped = 0;
            stage.dropped_ticks = 0;
            self.discontinuity();
        }
    }

    fn discontinuity(&mut self) {
        self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
        self.stack.clear();
    }

    fn function(&mut self, entry: u32) -> Option<&mut Function> {
        if !self.functions.contains_key(&entry) && self.functions.len() >= MAX_PROFILE_FUNCTIONS {
            return None;
        }
        Some(self.functions.entry(entry).or_default())
    }

    fn retire(&mut self, event: Retired) {
        let Retired {
            pc,
            ticks,
            flow,
            entered,
        } = event;
        if flow == Flow::Abandoned {
            self.loss.abandoned_starts = self.loss.abandoned_starts.saturating_add(1);
            self.discontinuity();
            return;
        }
        self.total.add(ticks, 1);
        if self.pcs.contains_key(&pc) || self.pcs.len() < MAX_PROFILE_PCS {
            self.pcs.entry(pc).or_default().add(ticks, 1);
        } else {
            omit(&mut self.loss.omitted_pcs, ticks);
        }
        if self.stack.is_empty() {
            self.stack.push(Frame {
                entry: pc,
                approximate: true,
            });
        }
        let frames = core::mem::take(&mut self.stack);
        let innermost = frames.len() - 1;
        for (depth, frame) in frames.iter().enumerate() {
            let own = depth == innermost;
            let Some(function) = self.function(frame.entry) else {
                if own {
                    omit(&mut self.loss.omitted_function_self, ticks);
                }
                omit(&mut self.loss.omitted_function_inclusive, ticks);
                continue;
            };
            function.inclusive.add(ticks, 1);
            if frame.approximate {
                function.approximate_inclusive.add(ticks, 1);
            }
            if own {
                function.own.add(ticks, 1);
                if frame.approximate {
                    function.approximate_own.add(ticks, 1);
                }
            }
        }
        self.calls.charge(
            frames.iter().map(|frame| ProfileAddress {
                context: None,
                pc: frame.entry,
                bank: None,
            }),
            ticks,
        );
        self.stack = frames;
        match flow {
            Flow::Plain => {}
            Flow::Lost => self.discontinuity(),
            Flow::Abandoned => unreachable!("an abandoned instruction returned above"),
            Flow::Call(entry) | Flow::Interrupt(entry) => self.enter(entry),
            Flow::Return => {
                if self.stack.pop().is_none_or(|frame| frame.approximate) {
                    self.loss.stack_discontinuities =
                        self.loss.stack_discontinuities.saturating_add(1);
                }
            }
        }
        if let Some(entry) = entered {
            self.enter(entry);
        }
    }

    fn enter(&mut self, entry: u32) {
        if self.stack.len() >= MAX_PROFILE_STACK_DEPTH {
            self.loss.stack_overflows = self.loss.stack_overflows.saturating_add(1);
            self.stack.clear();
        }
        self.stack.push(Frame {
            entry,
            approximate: false,
        });
        match self.function(entry) {
            Some(function) => function.entries = function.entries.saturating_add(1),
            None => {
                self.loss.omitted_function_entries =
                    self.loss.omitted_function_entries.saturating_add(1);
            }
        }
    }

    fn view(&self) -> ProfileCpu {
        let address = |pc| ProfileAddress {
            context: None,
            pc,
            bank: None,
        };
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&pc, cost)| ProfilePc {
                address: address(pc),
                cost: cost.view(),
            })
            .collect();
        pcs.sort_by(|a, b| {
            (b.cost.ticks, b.cost.executions, a.address).cmp(&(
                a.cost.ticks,
                a.cost.executions,
                b.address,
            ))
        });
        let mut functions: Vec<_> = self
            .functions
            .iter()
            .map(|(&entry, f)| ProfileFunction {
                entry: address(entry),
                symbol: None,
                entries: f.entries,
                self_cost: f.own.view(),
                inclusive_cost: f.inclusive.view(),
                approximate_self: f.approximate_own.view(),
                approximate_inclusive: f.approximate_inclusive.view(),
            })
            .collect();
        functions.sort_by(|a, b| {
            (b.self_cost.ticks, b.self_cost.executions, a.entry).cmp(&(
                a.self_cost.ticks,
                a.self_cost.executions,
                b.entry,
            ))
        });
        ProfileCpu {
            contexts: top_host_api::evidence::ContextDictionary::default(),
            total: self.total.view(),
            pcs,
            functions,
            calls: self.calls.view(),
            resets: 0,
            loss: self.loss.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply `stage` to the main CPU of `profiler`.
    fn apply_tlcs(profiler: &mut Profiler, stage: Stage) -> Stages {
        let mut stages = Stages {
            tlcs: stage,
            z80: Stage::default(),
        };
        profiler.apply(&mut stages);
        stages
    }

    fn run(events: &[(u32, u64, Flow)]) -> Profiler {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        for &(pc, ticks, flow) in events {
            stage.push(Retired::new(pc, ticks, flow));
        }
        apply_tlcs(&mut profiler, stage);
        profiler
    }

    fn function(view: &NgpProfilerView, entry: u32) -> &ProfileFunction {
        view.tlcs900h
            .functions
            .iter()
            .find(|f| f.entry.pc == entry)
            .expect("function")
    }

    #[test]
    fn calls_split_self_and_inclusive_cost() {
        let view = run(&[
            (0x100, 4, Flow::Plain),
            (0x104, 6, Flow::Call(0x200)),
            (0x200, 10, Flow::Plain),
            (0x204, 8, Flow::Return),
            (0x108, 2, Flow::Plain),
        ])
        .view();
        let cpu = &view.tlcs900h;
        assert_eq!(cpu.total.ticks, 30);
        assert_eq!(cpu.total.executions, 5);
        let root = function(&view, 0x100);
        assert_eq!(root.self_cost.ticks, 12);
        assert_eq!(root.inclusive_cost.ticks, 30);
        assert_eq!(root.approximate_self.ticks, 12);
        let routine = function(&view, 0x200);
        assert_eq!(routine.entries, 1);
        assert_eq!(
            routine.self_cost,
            ProfileCost {
                executions: 2,
                ticks: 18
            }
        );
        assert_eq!(routine.inclusive_cost, routine.self_cost);
        assert_eq!(routine.approximate_self, ProfileCost::default());
        // Sorted by self ticks, then by address.
        assert_eq!(cpu.functions[0].entry.pc, 0x200);
        assert_eq!(cpu.pcs[0].address.pc, 0x200);
        assert_eq!(cpu.pcs[0].cost.ticks, 10);
        assert_eq!(cpu.loss.stack_discontinuities, 0);
        // The Z80 saw nothing, and the selector names each CPU's rows.
        assert_eq!(view.z80, ProfileCpu::default());
        assert_eq!(view.cpu(top_host_api::NgpProfileCpu::Z80), &view.z80);
        assert_eq!(
            view.cpu(top_host_api::NgpProfileCpu::Tlcs900h).total,
            cpu.total
        );
    }

    #[test]
    fn recursion_contributes_once_per_frame_and_interrupts_open_frames() {
        let view = run(&[
            (0x100, 1, Flow::Call(0x200)),
            (0x200, 1, Flow::Call(0x200)),
            (0x200, 5, Flow::Return),
            (0x204, 1, Flow::Interrupt(0x300)),
            (0x300, 7, Flow::Return),
            (0x208, 1, Flow::Return),
        ])
        .view();
        let routine = function(&view, 0x200);
        assert_eq!(routine.entries, 2);
        // The return at 0x200 runs inside both frames and counts for each.
        assert_eq!(routine.self_cost.ticks, 1 + 5 + 1 + 1);
        assert_eq!(routine.inclusive_cost.ticks, 1 + 2 * 5 + 1 + 7 + 1);
        assert_eq!(function(&view, 0x300).entries, 1);
        assert_eq!(function(&view, 0x300).self_cost.ticks, 7);
    }

    #[test]
    fn an_unmatched_return_and_a_gap_are_counted_and_reset_the_stack() {
        let mut profiler = run(&[(0x100, 3, Flow::Return)]);
        assert_eq!(profiler.view().tlcs900h.loss.stack_discontinuities, 1);
        profiler.gap();
        assert_eq!(profiler.view().gaps, 1);
        let mut stage = Stage::default();
        stage.push(Retired::new(0x400, 2, Flow::Plain));
        apply_tlcs(&mut profiler, stage);
        let view = profiler.view();
        assert_eq!(function(&view, 0x400).approximate_self.ticks, 2);
        profiler.clear();
        let view = profiler.view();
        assert_eq!(view.epoch, 1);
        assert_eq!(view.gaps, 0);
        assert!(view.tlcs900h.functions.is_empty());
    }

    #[test]
    fn tables_admit_the_first_entries_and_account_for_the_rest() {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        let extra = 10;
        for i in 0..(MAX_PROFILE_PCS + extra) {
            stage.push(Retired::new(u32::try_from(i).unwrap() * 4, 2, Flow::Plain));
        }
        apply_tlcs(&mut profiler, stage);
        let view = profiler.view();
        let cpu = &view.tlcs900h;
        assert_eq!(cpu.pcs.len(), MAX_PROFILE_PCS);
        assert_eq!(cpu.loss.omitted_pcs.executions, extra as u64);
        assert_eq!(cpu.loss.omitted_pcs.ticks, 2 * extra as u64);
        assert_eq!(cpu.total.executions, (MAX_PROFILE_PCS + extra) as u64);
        // Only the first instruction opened an inferred frame.
        assert_eq!(cpu.functions.len(), 1);
    }

    #[test]
    fn the_ticks_of_dropped_records_reconcile_with_the_total() {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        let mut observed = 0;
        for i in 0..MAX_STAGED + 5 {
            let ticks = 1 + u64::try_from(i % 7).unwrap();
            observed += ticks;
            stage.push(Retired::new(0x100, ticks, Flow::Plain));
        }
        let stages = apply_tlcs(&mut profiler, stage);
        let cpu = profiler.view().tlcs900h;
        assert_eq!(cpu.loss.dropped_events, 5);
        assert!(cpu.loss.dropped_ticks > 0);
        assert_eq!(cpu.total.ticks + cpu.loss.dropped_ticks, observed);
        // The next pass starts from nothing.
        assert_eq!((stages.tlcs.dropped, stages.tlcs.dropped_ticks), (0, 0));
    }

    #[test]
    fn a_full_stage_counts_what_it_drops_and_resets_the_stack() {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        stage.push(Retired::new(0x100, 1, Flow::Call(0x200)));
        stage
            .events
            .resize(MAX_STAGED, Retired::new(0x200, 1, Flow::Plain));
        stage.push(Retired::new(0x200, 1, Flow::Plain));
        stage.push(Retired::new(0x200, 1, Flow::Plain));
        assert_eq!(stage.dropped, 2);
        let stages = apply_tlcs(&mut profiler, stage);
        let view = profiler.view();
        assert_eq!(view.tlcs900h.loss.dropped_events, 2);
        assert_eq!(view.tlcs900h.loss.dropped_ticks, 2);
        assert_eq!(view.tlcs900h.loss.stack_discontinuities, 1);
        assert_eq!(view.tlcs900h.total.executions, MAX_STAGED as u64);
        assert!(stages.tlcs.events.is_empty());
        assert_eq!(stages.tlcs.dropped, 0);
    }

    #[test]
    fn the_two_cpus_keep_separate_tables_stacks_and_losses() {
        let mut profiler = Profiler::new(0);
        let mut stages = Stages::default();
        stages.tlcs.push(Retired::new(0x100, 3, Flow::Call(0x200)));
        stages.tlcs.push(Retired::new(0x200, 4, Flow::Plain));
        // The Z80's addresses overlap the main CPU's, and its return has no frame.
        stages.z80.push(Retired::new(0x100, 5, Flow::Plain));
        stages.z80.push(Retired::new(0x200, 6, Flow::Return));
        profiler.apply(&mut stages);
        let view = profiler.view();
        assert_eq!(view.tlcs900h.total.ticks, 7);
        assert_eq!(view.z80.total.ticks, 11);
        assert_eq!(view.tlcs900h.loss.stack_discontinuities, 0);
        // The Z80's root frame is inferred, so popping it is a discontinuity.
        assert_eq!(view.z80.loss.stack_discontinuities, 1);
        assert!(view.tlcs900h.functions.iter().any(|f| f.entry.pc == 0x200));
        assert!(!view.z80.functions.iter().any(|f| f.entries != 0));
        // An abandoned Z80 instruction costs nothing and clears only the Z80's stack.
        stages.tlcs.push(Retired::new(0x204, 1, Flow::Plain));
        stages.z80.push(Retired::abandoned(0x204));
        stages.z80.push(Retired::new(0x300, 2, Flow::Plain));
        profiler.apply(&mut stages);
        let view = profiler.view();
        assert_eq!(view.z80.total.executions, 3);
        assert_eq!(view.z80.loss.abandoned_starts, 1);
        assert_eq!(view.z80.loss.stack_discontinuities, 2);
        assert_eq!(view.tlcs900h.loss.stack_discontinuities, 0);
        assert_eq!(view.tlcs900h.loss.abandoned_starts, 0);
    }

    #[test]
    fn a_lost_flow_keeps_the_cost_and_drops_the_stack() {
        let view = run(&[
            (0x100, 2, Flow::Call(0x200)),
            (0x200, 3, Flow::Lost),
            (0x300, 4, Flow::Plain),
        ])
        .view();
        let cpu = &view.tlcs900h;
        assert_eq!(cpu.total.ticks, 9);
        assert_eq!(cpu.loss.stack_discontinuities, 1);
        // The record after the loss starts a new inferred root.
        let root = function(&view, 0x300);
        assert_eq!(root.approximate_self.ticks, 4);
        assert_eq!(function(&view, 0x200).self_cost.ticks, 3);
    }

    #[test]
    fn a_handler_entered_after_a_call_nests_inside_the_callee() {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        stage.push(Retired {
            pc: 0x10,
            ticks: 2,
            flow: Flow::Call(0x40),
            entered: Some(0x38),
        });
        stage.push(Retired::new(0x38, 7, Flow::Return));
        stage.push(Retired::new(0x40, 5, Flow::Return));
        let mut stages = Stages {
            tlcs: Stage::default(),
            z80: stage,
        };
        profiler.apply(&mut stages);
        let view = profiler.view();
        let find = |entry| {
            view.z80
                .functions
                .iter()
                .find(|f| f.entry.pc == entry)
                .unwrap()
        };
        assert_eq!((find(0x40).entries, find(0x38).entries), (1, 1));
        assert_eq!(find(0x38).self_cost.ticks, 7);
        // The callee's own time is 5 and the handler's 7 nest inside it, and nothing here
        // was unmatched.
        assert_eq!(find(0x40).self_cost.ticks, 5);
        assert_eq!(find(0x40).inclusive_cost.ticks, 12);
        assert_eq!(view.z80.loss.stack_discontinuities, 0);
    }
}
