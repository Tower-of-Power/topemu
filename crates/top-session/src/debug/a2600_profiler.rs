// SPDX-License-Identifier: MPL-2.0
//! Per-routine and per-bank cycle and call counts for the Atari 2600's 6507.
//!
//! The profiler is built on the instruction stream the observer already follows, so it
//! needs no extra hook beyond the storage report of each cycle. It is off by default, and
//! while it is on every run takes the observed path.
//!
//! - **Cost.** An instruction costs the master ticks from the edge at which its opcode
//!   fetch is granted to the edge at which the next instruction's fetch is granted (135
//!   ticks a 6507 cycle). A `WSYNC` hold charges the instruction that strobed it.
//! - **Banks.** A row is the address and the cartridge ROM bank the instruction was fetched
//!   from, so one `PC` in two banks is two rows. An instruction fetched from RAM, or from a
//!   cartridge whose data is no plain image offset, has no bank.
//! - **Routines.** `JSR` and `BRK` push a frame whose entry is the address control arrives
//!   at, and `RTS` and `RTI` pop it. A routine entered by `JMP` or by a pushed return
//!   address keeps the frame it was entered from. An instruction's cost is self cost for
//!   the innermost frame and inclusive cost for every frame on the stack, so recursion
//!   contributes once per active frame.
//! - **Roots.** When no frame is live the first instruction seen opens an inferred one at
//!   its own address. What the inferred frame accumulates is also counted as approximate,
//!   as is a stack reset by an unmatched return. The stack is not compared with `S`.
//! - **Staging.** A run can be rewound after the observer saw an instruction end, so the
//!   observer stages one record per instruction and the session applies them when the
//!   pass is retained. A pass that overflows its staging area keeps the records it has,
//!   counts the rest as dropped and resets the stack.

use top_core::a5200::debug_bus::Interrupt;
use top_host_api::A5200InterruptProfile;

use alloc::{collections::BTreeMap, vec::Vec};
use top_host_api::{
    A2600ProfilerView, MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PCS, MAX_PROFILE_STACK_DEPTH,
    ProfileAddress, ProfileCost, ProfileCpu, ProfileFunction, ProfileLoss, ProfilePc, Time,
};

use super::call_paths::CallPaths;

/// Instructions staged per pass.
pub(crate) const MAX_STAGED: usize = 1 << 18;

/// How control left an instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Flow {
    Plain,
    /// A call that enters the routine at the address.
    Call(ProfileAddress),
    Return,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Retired {
    pub(crate) address: ProfileAddress,
    pub(crate) ticks: u64,
    pub(crate) flow: Flow,
}

#[derive(Clone, Copy)]
enum Sample {
    Retired(Retired),
    Interrupt(Interrupt, ProfileAddress),
    Reset,
}

/// Instructions and entry boundaries of the pass in progress.
#[derive(Default)]
pub(crate) struct Stage {
    events: Vec<Sample>,
    dropped: u64,
}

impl Stage {
    pub(crate) fn push(&mut self, event: Retired) {
        self.record(Sample::Retired(event));
    }

    pub(crate) fn interrupt(&mut self, source: Interrupt, entry: ProfileAddress) {
        self.record(Sample::Interrupt(source, entry));
    }

    pub(crate) fn reset(&mut self) {
        self.record(Sample::Reset);
    }

    fn record(&mut self, event: Sample) {
        if self.events.len() < MAX_STAGED {
            self.events.push(event);
        } else {
            self.dropped = self.dropped.saturating_add(1);
        }
    }

    pub(crate) fn mark(&self) -> (usize, u64) {
        (self.events.len(), self.dropped)
    }

    pub(crate) fn rewind(&mut self, (len, dropped): (usize, u64)) {
        self.events.truncate(len);
        self.dropped = dropped;
    }

    pub(crate) fn clear(&mut self) {
        self.events.clear();
        self.dropped = 0;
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
    entry: ProfileAddress,
    approximate: bool,
    interrupt: Option<Interrupt>,
}

pub(crate) struct Profiler {
    epoch: u64,
    through: Option<Time>,
    gaps: u64,
    total: Cost,
    pcs: BTreeMap<ProfileAddress, Cost>,
    functions: BTreeMap<ProfileAddress, Function>,
    stack: Vec<Frame>,
    /// The call tree: every retired instruction charged to its live chain.
    calls: CallPaths,
    loss: ProfileLoss,
    resets: u64,
    interrupts: BTreeMap<(Interrupt, ProfileAddress), (u64, Cost)>,
}

impl Profiler {
    pub(crate) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            through: None,
            gaps: 0,
            total: Cost::default(),
            pcs: BTreeMap::new(),
            functions: BTreeMap::new(),
            stack: Vec::new(),
            calls: CallPaths::default(),
            loss: ProfileLoss::default(),
            resets: 0,
            interrupts: BTreeMap::new(),
        }
    }

    pub(crate) fn set_through(&mut self, cut: Time) {
        self.through = Some(cut);
    }

    /// Drop the totals and start a new epoch. The stack context goes with them.
    pub(crate) fn clear(&mut self) {
        *self = Self::new(self.epoch.wrapping_add(1));
    }

    /// The run skipped or lost an interval: the instruction in flight and the stack
    /// context are gone.
    pub(crate) fn gap(&mut self) {
        if self.through.is_some() {
            self.gaps = self.gaps.saturating_add(1);
        }
        self.stack.clear();
    }

    /// Apply the instructions of a retained pass.
    pub(crate) fn apply(&mut self, stage: &mut Stage) {
        for event in stage.events.drain(..) {
            match event {
                Sample::Retired(event) => self.retire(event),
                Sample::Interrupt(source, entry) => self.enter(entry, Some(source)),
                Sample::Reset => {
                    self.resets = self.resets.saturating_add(1);
                    self.stack.clear();
                }
            }
        }
        if stage.dropped != 0 {
            self.loss.dropped_events = self.loss.dropped_events.saturating_add(stage.dropped);
            stage.dropped = 0;
            self.discontinuity();
        }
    }

    fn discontinuity(&mut self) {
        self.loss.stack_discontinuities = self.loss.stack_discontinuities.saturating_add(1);
        self.stack.clear();
    }

    fn function(&mut self, entry: ProfileAddress) -> Option<&mut Function> {
        if !self.functions.contains_key(&entry) && self.functions.len() >= MAX_PROFILE_FUNCTIONS {
            return None;
        }
        Some(self.functions.entry(entry).or_default())
    }

    fn retire(&mut self, event: Retired) {
        let Retired {
            address,
            ticks,
            flow,
        } = event;
        self.total.add(ticks, 1);
        if self.pcs.contains_key(&address) || self.pcs.len() < MAX_PROFILE_PCS {
            self.pcs.entry(address).or_default().add(ticks, 1);
        } else {
            omit(&mut self.loss.omitted_pcs, ticks);
        }
        if self.stack.is_empty() {
            self.stack.push(Frame {
                entry: address,
                approximate: true,
                interrupt: None,
            });
        }
        let frames = core::mem::take(&mut self.stack);
        let innermost = frames.len() - 1;
        for (depth, frame) in frames.iter().enumerate() {
            let own = depth == innermost;
            if let Some(source) = frame.interrupt
                && let Some((_, cost)) = self.interrupts.get_mut(&(source, frame.entry))
            {
                cost.add(ticks, 1);
            }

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
        self.calls
            .charge(frames.iter().map(|frame| frame.entry), ticks);
        self.stack = frames;
        match flow {
            Flow::Plain => {}
            Flow::Call(entry) => self.enter(entry, None),
            Flow::Return => {
                if self.stack.pop().is_none_or(|frame| frame.approximate) {
                    self.loss.stack_discontinuities =
                        self.loss.stack_discontinuities.saturating_add(1);
                }
            }
        }
    }

    fn enter(&mut self, entry: ProfileAddress, interrupt: Option<Interrupt>) {
        if self.stack.len() >= MAX_PROFILE_STACK_DEPTH {
            self.loss.stack_overflows = self.loss.stack_overflows.saturating_add(1);
            self.stack.clear();
        }
        self.stack.push(Frame {
            entry,
            approximate: false,
            interrupt,
        });
        if let Some(source) = interrupt {
            let key = (source, entry);
            if self.interrupts.contains_key(&key) || self.interrupts.len() < MAX_PROFILE_FUNCTIONS {
                let (entries, _) = self.interrupts.entry(key).or_default();
                *entries = entries.saturating_add(1);
            }
        }
        match self.function(entry) {
            Some(function) => function.entries = function.entries.saturating_add(1),
            None => {
                self.loss.omitted_function_entries =
                    self.loss.omitted_function_entries.saturating_add(1);
            }
        }
    }

    pub(crate) fn interrupts(&self) -> Vec<A5200InterruptProfile> {
        self.interrupts
            .iter()
            .map(
                |(&(source, entry), &(entries, cost))| A5200InterruptProfile {
                    source,
                    entry,
                    entries,
                    inclusive: cost.view(),
                },
            )
            .collect()
    }

    pub(crate) fn view(&self) -> A2600ProfilerView {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&address, cost)| ProfilePc {
                address,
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
                entry,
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
        A2600ProfilerView {
            epoch: self.epoch,
            through: self.through,
            gaps: self.gaps,
            m6507: ProfileCpu {
                contexts: top_host_api::evidence::ContextDictionary::default(),
                total: self.total.view(),
                pcs,
                functions,
                calls: self.calls.view(),
                resets: self.resets,
                loss: self.loss.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pc: u32, bank: Option<u16>) -> ProfileAddress {
        ProfileAddress {
            context: None,
            pc,
            bank,
        }
    }

    fn run(events: &[(ProfileAddress, u64, Flow)]) -> Profiler {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        for &(address, ticks, flow) in events {
            stage.push(Retired {
                address,
                ticks,
                flow,
            });
        }
        profiler.apply(&mut stage);
        profiler
    }

    fn function(view: &A2600ProfilerView, entry: ProfileAddress) -> &ProfileFunction {
        view.m6507
            .functions
            .iter()
            .find(|f| f.entry == entry)
            .expect("function")
    }

    #[test]
    fn calls_split_self_and_inclusive_cost_per_bank() {
        let main = at(0xf000, Some(0));
        let routine = at(0xf100, Some(1));
        let view = run(&[
            (main, 135 * 2, Flow::Plain),
            (at(0xf002, Some(0)), 135 * 6, Flow::Call(routine)),
            (routine, 135 * 2, Flow::Plain),
            (at(0xf102, Some(1)), 135 * 6, Flow::Return),
            (at(0xf005, Some(0)), 135 * 2, Flow::Plain),
        ])
        .view();
        let cpu = &view.m6507;
        assert_eq!(cpu.total.executions, 5);
        assert_eq!(cpu.total.ticks, 135 * 18);
        let root = function(&view, main);
        assert_eq!(root.self_cost.ticks, 135 * 10);
        assert_eq!(root.inclusive_cost.ticks, 135 * 18);
        assert_eq!(root.approximate_self.ticks, 135 * 10);
        let called = function(&view, routine);
        assert_eq!(called.entries, 1);
        assert_eq!(called.self_cost.ticks, 135 * 8);
        assert_eq!(called.inclusive_cost, called.self_cost);
        // The same address in another bank is another function.
        assert!(
            view.m6507
                .functions
                .iter()
                .all(|f| f.entry != at(0xf100, Some(0)))
        );
        // Sorted by self ticks, then by address.
        assert_eq!(cpu.functions[0].entry, main);
        assert_eq!(cpu.pcs[0].cost.ticks, 135 * 6);
        assert_eq!(cpu.loss.stack_discontinuities, 0);
    }

    #[test]
    fn recursion_contributes_once_per_frame_and_a_lone_return_is_a_discontinuity() {
        let routine = at(0xf200, None);
        let view = run(&[
            (at(0xf000, None), 1, Flow::Call(routine)),
            (routine, 1, Flow::Call(routine)),
            (routine, 5, Flow::Return),
            (at(0xf203, None), 3, Flow::Return),
            (at(0xf010, None), 1, Flow::Return),
        ])
        .view();
        let called = function(&view, routine);
        assert_eq!(called.entries, 2);
        assert_eq!(called.self_cost.ticks, 1 + 5 + 3);
        // The inner frame counts its own instructions twice: once per live frame.
        assert_eq!(called.inclusive_cost.ticks, 1 + 5 + 5 + 3);
        // The last return pops the inferred root: one discontinuity.
        assert_eq!(view.m6507.loss.stack_discontinuities, 1);
    }

    #[test]
    fn a_staging_overflow_drops_the_rest_and_resets_the_stack() {
        let mut profiler = Profiler::new(0);
        let mut stage = Stage::default();
        for _ in 0..MAX_STAGED + 3 {
            stage.push(Retired {
                address: at(0xf000, None),
                ticks: 1,
                flow: Flow::Plain,
            });
        }
        profiler.apply(&mut stage);
        let view = profiler.view();
        assert_eq!(
            view.m6507.total.executions,
            u64::try_from(MAX_STAGED).unwrap()
        );
        assert_eq!(view.m6507.loss.dropped_events, 3);
        assert_eq!(view.m6507.loss.stack_discontinuities, 1);
        profiler.gap();
        profiler.clear();
        assert_eq!(profiler.view().epoch, 1);
        assert_eq!(profiler.view().gaps, 0);
    }
}
