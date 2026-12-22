// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 debugger: rules, steps and the stop projection (ADR-0020, ADR-0013).
//!
//! # What it offers
//!
//! - **Rules** on the 6507: execute breakpoints (`Instruction`, or an `Access`
//!   rule of kind `Execute`), read and write watchpoints on the 13-bit bus
//!   (`Access`, `Post` phase, optional value), conditional execute breakpoints
//!   (`Conditional` with a `Pc` trigger and an expression, see
//!   [`super::a2600_condition`]) and `Field` rules on the TIA. Addresses compare
//!   modulo the 13-bit bus, so `$F123` and `$1123` are the same location.
//!   A read or write rule sees every bus cycle that is not an opcode fetch:
//!   operand fetches, the dummy reads of indexed and stack instructions and both
//!   writes of a read-modify-write instruction are real bus traffic. A
//!   source-line rule (`SourceLine`) breaks at every address its line produced
//!   in the program's sidecars (`top_probe::a2600`), and only where that
//!   address's bank is the one mapped when the instruction is about to run.
//! - **Steps**: instruction, over (a `JSR` runs to its return address with the
//!   original stack pointer), out (the next instruction after a return that
//!   leaves the stack above where the step began), run to an address, line,
//!   field, run to the next `WSYNC` strobe and run to a beam position.
//!
//! # Where a stop cuts
//!
//! The core runs through `System<A2600>::run_frame_stoppable_video`, which keeps
//! the exclusive-cut rule of ADR-0013. An instruction rule cuts on the edge after
//! the fetch is granted, so that the cut holds the retirement of the previous
//! instruction: its registers and its last bus effect are in, the fetch has not
//! taken effect, and the stop shows the instruction about to run. After a WSYNC
//! release, or at power on, no cycle retires at that edge and the cut is the
//! fetch edge itself. An access rule cuts at the edge after its bus cycle. A step
//! line cuts at colour clock 0 of the next line (the edge of the wrap, with the
//! events of that edge still pending). A step field stops at the detected field
//! end, whatever armed it and wherever the field started.
//!
//! # Observation cost
//!
//! The session passes every armed run through one non-generic observer,
//! [`A2600SharedObserver`], so that the scheduler has one more instantiation and no
//! more. With nothing armed the session runs `Play` as before. The observer holds
//! rules and the step, and, while they are on, the last-writer journal, the
//! collectors of [`super::a2600_collect`] (trace, code/data logger, profiler) and the
//! event viewer's collector, one per pass ([`super::a2600_events`]). Capture counts as
//! armed. It never
//! alters emulation.
//!
//! # Unknowns
//!
//! The debugger relies on the core's behaviour and adds none. Read and write rules
//! report the address as the CPU issued it on its 16-bit program-counter bus
//! (before the 13-bit decode), and `Instruction` stops report the program counter
//! as fetched.

use alloc::{boxed::Box, collections::BTreeMap, collections::VecDeque, string::String, vec::Vec};
use core::num::NonZeroU32;
use top_core::{
    CycleBacking, CycleFact, CycleKind, CycleRole, Flow, Inspect, Observer, ProbeEvent, Rewind,
    RuleMatch, StopRequest, StopSite, System, TableKind,
    a2600::{self as board, A2600, A2600Ext, BACKING_ROM, COLOUR_TICKS, LINE_CLOCKS},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamTarget, CpuAccess, CpuActivity,
    DebugError, DebugStop, Location, Rule, RuleAction, RuleHit, RuleHitCategory, RuleId,
    RuleSelector, RuleStatus, RuleTrigger, SourceId, StepUnit, StopDetail, Time,
};
use top_probe::{
    a2600::{A2600Symbols, Place, image_offset},
    mos6502::{self, Flow as Transfer},
};

use super::a2600_collect::{self as collect, Collected, Collector};
use super::a2600_condition::{self as condition, Condition};
use super::a2600_edit::{Edit, WriteJournal};
use super::a2600_events::{self as events, Capture, Log, Pins, Seed};
use super::a2600_faults::{self as faults, Faults, Watch};
use super::{DEBUG_PAUSE, FIELD_PAUSE, PauseHandle, STEP_FIELDS, field_stop};

/// The TIA, as the source of field events.
pub const TIA: SourceId = SourceId(0);
/// The 6507.
pub const M6507: SourceId = SourceId(1);
/// The 6507's bus as the program sees it. Addresses mirror modulo 8 KiB.
pub const BUS: AddressSpace = AddressSpace(0);
/// The 128 bytes of RIOT RAM.
pub const RAM: AddressSpace = AddressSpace(1);
/// Every ROM bank of the cartridge, in image order.
pub const ROM: AddressSpace = AddressSpace(2);
/// The cartridge's RAM, in bank order.
pub const CART_RAM: AddressSpace = AddressSpace(3);
/// The TIA write shadow: the last value written to each of the 64 write registers
/// since last-writer tracking began. Unavailable while tracking is off.
pub const TIA_WRITES: AddressSpace = AddressSpace(4);
/// The RIOT registers, `$0280..=$0287`, read without side effects.
pub const RIOT: AddressSpace = AddressSpace(5);

const BUS_MASK: u32 = 0x1fff;
/// The kind byte of a power input in a `HostInput` event.
const POWER_INPUT: u8 = 6;
const HIT_LOG: usize = 128;
/// The last line a field can show: 675 wraps end a field, counted from zero.
const LAST_LINE: u16 = 674;

const fn mirror(address: u32) -> u32 {
    address & BUS_MASK
}

/// Whether the 13-bit bus location of `address` lies in `range`, which a user
/// gives in any of the mirrors.
fn covers(range: &core::ops::RangeInclusive<u64>, address: u32) -> bool {
    let (start, end) = (*range.start(), *range.end());
    if end - start >= u64::from(BUS_MASK) {
        return true;
    }
    let at = u64::from(mirror(address));
    let (low, high) = (start & u64::from(BUS_MASK), end & u64::from(BUS_MASK));
    if low <= high {
        (low..=high).contains(&at)
    } else {
        at >= low || at <= high
    }
}

/// Where a step ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Goal {
    /// The next instruction start.
    Instruction,
    /// The first instruction start whose source line is not the step's own.
    Source,
    /// An instruction start at this address (13-bit).
    RunTo { pc: u32 },
    /// The instruction after the next return.
    Out,
    /// The write of the next `WSYNC` strobe.
    Wsync,
    /// Colour clock 0 of the next line. The session computes the horizon.
    Line,
    /// The end of the field.
    Field,
    /// A colour clock of a line. The session computes the horizon.
    Beam { line: u16, clock: u16 },
}

/// An armed step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Step {
    pub(crate) id: RuleId,
    pub(crate) unit: StepUnit,
    pub(crate) goal: Goal,
    /// The edge of the cut that armed it. An instruction that starts there has
    /// not run, so it is the one the step runs.
    pub(crate) start: u64,
    /// The stack pointer to compare at a candidate stop, for over and out.
    pub(crate) sp: Option<u8>,
    /// The source line the step began on, for a source step.
    pub(crate) line: Option<(usize, u32)>,
}

/// The one observer of every armed Atari 2600 run.
#[derive(Default)]
pub(crate) struct A2600SharedObserver {
    pub(crate) rules: BTreeMap<RuleId, Rule>,
    /// The places of each source-line rule, which `rules` holds with the line the
    /// rule is bound to. Matched by bus address here, and by bank at the stop,
    /// where the mapping is known.
    pub(crate) sources: BTreeMap<RuleId, Vec<Place>>,
    pub(crate) step: Option<Step>,
    /// Conditional rules that disabled themselves (once, or an unavailable
    /// operand). They no longer stop the run.
    pub(crate) muted: alloc::collections::BTreeSet<RuleId>,
    /// A return was fetched since the last instruction start (step out).
    returned: bool,
    /// The event collector of the pass in flight, while capture is on.
    capture: Option<Capture>,
    /// The instruction the machine is executing, as the last `Insn` event named it.
    /// `None` after an unobserved stretch, which the debugger detects at a run's start.
    pub(crate) pc: Option<u32>,
    /// Write cycles of the run, while last-writer tracking is on.
    pub(crate) writes: Option<WriteJournal>,
    /// The trace, the Code/Data Logger and the profiler, while any is on.
    pub(crate) collect: Option<Box<Collector>>,
    /// The guest-fault detectors, while they are on.
    pub(crate) faults: Option<Box<Watch>>,
}

/// A write to the TIA register `register`, as the bus decodes it: the board's own
/// decode, so the two cannot disagree.
fn tia_write(address: u32, register: u32) -> bool {
    u16::try_from(mirror(address))
        .ok()
        .and_then(board::tia_register)
        .is_some_and(|reached| u32::from(reached) == register)
}

fn instruction_hit(selector: &RuleSelector, pc: u32) -> Option<StopDetail> {
    match selector {
        RuleSelector::Instruction { pc: want }
        | RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(want),
            ..
        } if mirror(*want) == mirror(pc) => Some(StopDetail::Instruction { pc }),
        RuleSelector::Access {
            space,
            addresses,
            kind: AccessKind::Execute,
            ..
        } if covers(addresses, pc) => Some(StopDetail::Access {
            space: *space,
            address: u64::from(pc),
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
        }),
        _ => None,
    }
}

impl Observer for A2600SharedObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const CPU_REGISTERS: bool = true;
    const CYCLE_BACKING: bool = true;
    const CYCLE_FACTS: bool = true;

    fn wants_backing(&self) -> bool {
        self.collect.is_some() || self.faults.is_some()
    }

    fn wants_cycle_facts(&self) -> bool {
        self.faults.is_some() || self.capture.is_some()
    }

    fn cpu_registers(&mut self, _: u8, _: u32, registers: [u16; 6]) {
        if let Some(collector) = &mut self.collect {
            collector.registers(registers);
        }
        if let Some(watch) = &mut self.faults {
            watch.registers(registers);
        }
    }

    fn cycle_backing(&mut self, _: u8, role: CycleRole, backing: Option<CycleBacking>) {
        if let Some(collector) = &mut self.collect {
            collector.note(role, backing);
        }
        if let Some(watch) = &mut self.faults {
            watch.note(role, backing);
        }
    }

    fn cycle_fact(&mut self, _: u8, fact: CycleFact) {
        if fact == CycleFact::BankSwitch
            && let Some(capture) = &mut self.capture
        {
            capture.bank_switch();
        }
        if let Some(watch) = &mut self.faults {
            watch.fact(fact);
        }
    }

    fn event(&mut self, _: u8, event: &top_core::Event) {
        // A power input restarts the TIA's beam. The kind byte is the board's
        // `InputKind::Power` (top-core, a2600 io), in the sixth payload byte.
        if let top_core::Event::HostInput { payload, .. } = event
            && payload[5] == POWER_INPUT
        {
            if let Some(capture) = &mut self.capture {
                capture.power_cycled();
            }
            if let Some(watch) = &mut self.faults {
                watch.power_cycled();
            }
        }
    }
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    #[allow(clippy::too_many_lines)] // One match over the probe events keeps the rule order visible.
    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        if let Some(capture) = &mut self.capture {
            capture.observe(event);
        }
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::Insn { pc, at, .. } => {
                self.pc = Some(pc);
                if let Some(collector) = &mut self.collect {
                    collector.insn(pc, at);
                }
                if let Some(watch) = &mut self.faults {
                    watch.insn(pc, at);
                }
                for (&rule_id, rule) in &self.rules {
                    if self.muted.contains(&rule_id) {
                        continue;
                    }
                    if let Some(reason) = instruction_hit(&rule.selector, pc) {
                        matches.push(RuleMatch { rule_id, reason });
                    } else if let Some(places) = self.sources.get(&rule_id)
                        && places
                            .iter()
                            .any(|place| u32::from(place.address) == mirror(pc))
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
                if let Some(step) = self.step {
                    let fresh = at != step.start;
                    let reached = match step.goal {
                        Goal::Instruction | Goal::Source => fresh,
                        Goal::RunTo { pc: want } => fresh && mirror(pc) == want,
                        Goal::Out => core::mem::take(&mut self.returned),
                        _ => false,
                    };
                    if reached {
                        matches.push(RuleMatch {
                            rule_id: step.id,
                            reason: StopDetail::Step(step.unit),
                        });
                    }
                }
            }
            ProbeEvent::After {
                addr,
                data,
                kind,
                at: edge,
                ..
            } => {
                let byte = u8::try_from(data & 0xff).expect("masked");
                let bus = mirror(addr);
                if let Some(collector) = &mut self.collect {
                    collector.cycle(kind, byte);
                }
                if let Some(watch) = &mut self.faults {
                    watch.after(addr, data, kind, edge);
                }
                match kind {
                    CycleKind::Fetch => {
                        if matches!(
                            self.step,
                            Some(Step {
                                goal: Goal::Out,
                                ..
                            })
                        ) && mos6502::flow(byte) == Transfer::Return
                        {
                            self.returned = true;
                        }
                    }
                    CycleKind::Read | CycleKind::Write => {
                        let write = kind == CycleKind::Write;
                        if write && let Some(journal) = &mut self.writes {
                            journal.record(self.pc, bus, byte, edge);
                        }
                        for (&rule_id, rule) in &self.rules {
                            let RuleSelector::Access {
                                space,
                                addresses,
                                kind: wanted,
                                value,
                                ..
                            } = &rule.selector
                            else {
                                continue;
                            };
                            let wanted_write = match wanted {
                                AccessKind::Read => false,
                                AccessKind::Write => true,
                                AccessKind::Execute => continue,
                            };
                            if wanted_write == write
                                && covers(addresses, bus)
                                && value.is_none_or(|v| v == u64::from(byte))
                            {
                                matches.push(RuleMatch {
                                    rule_id,
                                    reason: StopDetail::Access {
                                        space: *space,
                                        address: u64::from(addr),
                                        kind: *wanted,
                                        lanes: 1,
                                        phase: AccessPhase::Post,
                                        value: Some(u64::from(byte)),
                                        status: None,
                                    },
                                });
                            }
                        }
                        if let Some(step) = self.step
                            && write
                        {
                            // WSYNC ends the step. An RSYNC strobe moves the line
                            // end that a line or beam step computed, so it hands
                            // control back to recompute it.
                            let hit = match step.goal {
                                Goal::Wsync => tia_write(addr, 2),
                                Goal::Line | Goal::Beam { .. } => tia_write(addr, 3),
                                _ => false,
                            };
                            if hit {
                                matches.push(RuleMatch {
                                    rule_id: step.id,
                                    reason: StopDetail::Step(step.unit),
                                });
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

/// What a withdrawn pass must restore: the step-out latch, the running instruction and
/// the length of the write journal.
#[derive(Clone, Copy)]
pub(crate) struct Snapshot {
    returned: bool,
    pc: Option<u32>,
    writes: usize,
    collect: Option<collect::Snapshot>,
    events: Option<events::Mark>,
    faults: Option<faults::Mark>,
}

impl Rewind for A2600SharedObserver {
    type Mark = Snapshot;

    fn mark(&mut self) -> Snapshot {
        Snapshot {
            returned: self.returned,
            pc: self.pc,
            writes: self.writes.as_ref().map_or(0, WriteJournal::mark),
            collect: self.collect.as_ref().map(|collector| collector.mark()),
            events: self.capture.as_ref().map(Capture::mark),
            faults: self.faults.as_ref().map(|watch| watch.mark()),
        }
    }

    fn rewind(&mut self, mark: &Snapshot) {
        self.returned = mark.returned;
        self.pc = mark.pc;
        if let Some(journal) = &mut self.writes {
            journal.rewind(mark.writes);
        }
        if let (Some(collector), Some(snapshot)) = (&mut self.collect, &mark.collect) {
            collector.rewind(snapshot);
        }
        if let (Some(capture), Some(mark)) = (&mut self.capture, &mark.events) {
            capture.rewind(mark);
        }
        if let (Some(watch), Some(mark)) = (&mut self.faults, &mark.faults) {
            watch.rewind(mark);
        }
    }
}

struct Spec {
    condition: Option<Condition>,
    action: RuleAction,
    every: Option<NonZeroU32>,
    once: bool,
}

struct Conditional {
    spec: Spec,
    status: RuleStatus,
    active: bool,
}

/// The debugger state of an Atari 2600 session.
pub(crate) struct A2600Debugger {
    pub(crate) exec: Inspect<A2600SharedObserver>,
    pause: PauseHandle,
    next_id: RuleId,
    conditional: BTreeMap<RuleId, Conditional>,
    hits: VecDeque<RuleHit>,
    /// Fields a navigation step may still run through.
    remaining: u8,
    /// The event viewer's history. Capture is on while `events_on` is set.
    events: Log,
    events_on: bool,
    /// The history epoch the next [`Log`] gets.
    epoch: u64,
    /// Edits, freezes, search and the last-writer table.
    pub(crate) edit: Edit,
    /// The trace ring, the profiler totals and the logger's epoch.
    pub(crate) collected: Collected,
    /// What the guest-fault detectors found and the host has not taken.
    pub(crate) faults: Faults,
    /// The cut at which the last observed run ended. A run that starts elsewhere
    /// followed unobserved execution, so the observer's instruction is stale.
    observed_until: Option<Time>,
    /// The names and source lines of the program, from its sidecars. Host side only:
    /// the machine never reads them.
    pub(crate) symbols: A2600Symbols,
}

impl A2600Debugger {
    pub(crate) fn new() -> Self {
        Self {
            exec: Inspect::trace(A2600SharedObserver::default(), TableKind::Fast),
            pause: PauseHandle::default(),
            next_id: 1,
            conditional: BTreeMap::new(),
            hits: VecDeque::new(),
            remaining: 0,
            events: Log::new(1),
            events_on: false,
            epoch: 1,
            edit: Edit::default(),
            collected: Collected::default(),
            faults: Faults::default(),
            observed_until: None,
            symbols: A2600Symbols::default(),
        }
    }

    pub(crate) fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    pub(crate) fn take_pause(&self) -> bool {
        self.pause.update(DEBUG_PAUSE, false)
    }

    pub(crate) fn take_field_pause(&self) -> bool {
        self.pause.update(FIELD_PAUSE, false)
    }

    /// A rule, a step or a collector is armed, so the next run takes the observed path.
    pub(crate) fn armed(&self) -> bool {
        self.exec.obs.step.is_some()
            || !self.exec.obs.rules.is_empty()
            || self.exec.obs.writes.is_some()
            || self.exec.obs.collect.is_some()
            || self.exec.obs.faults.is_some()
            || self.events_on
    }

    /// Whether the guest-fault detectors are on.
    pub(crate) fn faults_on(&self) -> bool {
        Faults::enabled(&self.exec.obs)
    }

    /// Turn the guest-fault detectors on or off. `at_power_on` says that the machine
    /// has not run since power-on, which the RAM rule needs.
    pub(crate) fn set_faults(&mut self, on: bool, at_power_on: bool, cart_ram_len: usize) {
        if on {
            self.faults
                .enable(&mut self.exec.obs, at_power_on, cart_ram_len);
        } else {
            self.faults.disable(&mut self.exec.obs);
        }
        self.observed_until = None;
    }

    pub(crate) fn faults_view(&self) -> Result<top_host_api::A2600FaultsView, DebugError> {
        self.faults.view(&self.exec.obs)
    }

    pub(crate) fn rearm_faults(&mut self) -> Result<(), DebugError> {
        self.faults.rearm(&mut self.exec.obs)
    }

    /// Whether the event viewer's capture is on.
    pub(crate) fn events_on(&self) -> bool {
        self.events_on
    }

    /// Turn the event capture on or off. Turning it off releases the history.
    pub(crate) fn set_events(&mut self, on: bool) {
        if on == self.events_on {
            return;
        }
        self.events_on = on;
        self.restart_events();
    }

    /// Drop the history and start a new epoch.
    pub(crate) fn restart_events(&mut self) {
        self.epoch += 1;
        self.events = Log::new(self.epoch);
        self.exec.obs.capture = None;
    }

    /// The history, as the viewer reads it.
    pub(crate) fn events_view(&self, cut: Time) -> top_host_api::A2600EventsView {
        self.events.view(cut)
    }

    /// Seed the collector of a pass that starts at the machine's cut.
    pub(crate) fn begin_pass(&mut self, system: &System<A2600>) {
        let continuous = self.observed_until == Some(system.cut());
        if let Some(watch) = &mut self.exec.obs.faults
            && (!continuous || !watch.seeded())
        {
            watch.forget();
            watch.seed(system.a2600_line_end(), system.a2600_timing().vsync());
        }
        if !self.events_on {
            return;
        }
        let cut = system.cut();
        let timing = system.a2600_timing();
        let position = timing.position();
        let start =
            (cut.edge - cut.edge % COLOUR_TICKS).saturating_sub(u64::from(position) * COLOUR_TICKS);
        let seed = Seed {
            line: timing.raster(),
            start,
            position,
            end: system.a2600_line_end(),
            // The last pass knows a write that the TIA has not applied yet.
            pins: self.events.pins.unwrap_or(Pins {
                vsync: timing.vsync(),
                blank: timing.vblank_pins() & 2 != 0,
            }),
        };
        let capacity = self.events.capacity(cut);
        self.exec.obs.capture = Some(Capture::new(seed, self.events.pc, capacity));
    }

    /// Fold the pass that ran from `from` to `cut` into the history.
    pub(crate) fn end_pass(&mut self, from: Time, cut: Time) {
        if let Some(capture) = self.exec.obs.capture.take() {
            let pass = capture.finish(cut.edge);
            if pass.power_cycled {
                // The pass crossed a power cycle, so its beam is no longer the
                // one it started with. What came before belongs to another run.
                self.restart_events();
            } else {
                self.events.retain(pass, from, cut);
            }
        }
    }

    /// Turn last-writer tracking on or off.
    pub(crate) fn set_tracking(&mut self, enabled: bool, cut: Time) {
        self.edit.set_tracking(enabled, cut);
        self.exec.obs.writes = enabled.then(WriteJournal::default);
        self.observed_until = None;
    }

    /// Prepare an observed run that starts at `from`.
    pub(crate) fn begin_run(&mut self, from: Time) {
        let continuous = self.observed_until == Some(from);
        if !continuous {
            self.exec.obs.pc = None;
        }
        self.collected.begin(&mut self.exec.obs.collect, continuous);
        Faults::begin(&mut self.exec.obs);
        if let Some(journal) = &mut self.exec.obs.writes {
            journal.clear();
        }
    }

    /// Account an observed run that ended at `cut`. A pass the machine kept folds its
    /// writes into the last-writer table. Any other pass leaves nothing behind.
    pub(crate) fn end_run(&mut self, cut: Time, kept: bool) {
        self.observed_until = kept.then_some(cut);
        self.collected
            .end(&mut self.exec.obs.collect, cut, kept, M6507);
        self.faults.end(&mut self.exec.obs, cut.edge, kept);
        if let Some(journal) = &mut self.exec.obs.writes {
            if kept {
                self.edit.fold(journal, cut);
            } else {
                journal.clear();
            }
        }
    }

    /// The field that ended at `end` is complete.
    pub(crate) fn finish_event_field(&mut self, info: &top_core::av::FieldInfo) {
        self.faults.field(&self.exec.obs, info);
        if self.events_on {
            self.events
                .finish_field(info.index, info.start, info.end, info.complete);
        }
    }

    /// A debugger edit changed the machine. A step in flight and the resume keys no
    /// longer describe it.
    pub(crate) fn mutated(&mut self) {
        Faults::mutated(&mut self.exec.obs);
        self.cancel_step();
        self.exec.invalidate_history();
        self.observed_until = None;
    }

    /// A power cycle was accepted. It re-seeds the RAM and restarts every chip, so a
    /// search, the writer tables and the entries of the transcript describe the machine
    /// before it. Rules, traces and logs follow the program across the reboot (the
    /// event history and the fault detectors restart on their own).
    pub(crate) fn rebooted(&mut self, cut: Time) {
        self.edit.timeline_changed(cut);
    }

    /// The accepted event history changed outside this debugger: a load, a rewind
    /// or a reset of the timeline. History and hit logs start afresh, and the rules stay.
    pub(crate) fn timeline_changed(&mut self, cut: Time) {
        self.edit.timeline_changed(cut);
        if self.events_on {
            self.restart_events();
        }
        self.collected.timeline_changed(&mut self.exec.obs.collect);
        self.faults.timeline_changed(&mut self.exec.obs);
        self.observed_until = None;
        self.exec.invalidate_history();
        self.cancel_step();
        self.hits.clear();
        self.exec.obs.muted.clear();
        for entry in self.conditional.values_mut() {
            entry.status = RuleStatus::default();
            entry.active = true;
        }
    }

    /// Drop every rule and step, as entering an integrity claim does.
    pub(crate) fn clear(&mut self) {
        self.set_events(false);
        self.cancel_step();
        self.edit.clear();
        self.collected.clear(&mut self.exec.obs.collect);
        self.faults.disable(&mut self.exec.obs);
        self.exec.obs.writes = None;
        self.observed_until = None;
        self.exec.obs.rules.clear();
        self.exec.obs.sources.clear();
        self.conditional.clear();
        self.exec.obs.muted.clear();
        self.exec.invalidate_history();
        self.hits.clear();
    }

    /// The source line of the instruction the 6507 is about to run.
    fn source_line_of_next(&self, system: &System<A2600>) -> Option<(usize, u32)> {
        source_key(&self.symbols, system, next_pc(system))
    }

    /// The name at or below `pc` in the current mapping, and the distance.
    pub(crate) fn name_at(&self, system: &System<A2600>, pc: u32) -> Option<(String, u32)> {
        self.symbols
            .resolve(pc, rom_image(system, pc))
            .map(|(name, offset)| (name.into(), offset))
    }

    pub(crate) fn cancel_step(&mut self) {
        if let Some(step) = self.exec.obs.step.take() {
            self.exec.invalidate_rule::<StopDetail>(step.id);
        }
        self.exec.obs.returned = false;
        self.remaining = 0;
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn has_rule(&self, id: RuleId) -> bool {
        self.exec.obs.rules.contains_key(&id)
    }

    pub(crate) fn drop_rule(&mut self, id: RuleId) -> bool {
        let known = self.exec.obs.rules.remove(&id).is_some();
        self.exec.obs.sources.remove(&id);
        self.exec.obs.muted.remove(&id);
        self.conditional.remove(&id);
        self.exec.invalidate_rule::<StopDetail>(id);
        known
    }

    pub(crate) fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.conditional.get(&id).map(|entry| entry.status)
    }

    pub(crate) fn rule_hits(&self) -> Vec<RuleHit> {
        self.hits.iter().copied().collect()
    }

    /// Admit a source-line rule: bind it to the first line at or after the requested
    /// one that has code, and keep the places of that line, bank-qualified. The
    /// rule that stands for the same places is the same rule.
    fn install_source(
        &mut self,
        mut rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        let source = rule.source;
        let RuleSelector::SourceLine {
            file,
            line,
            bound_line,
        } = &mut rule.selector
        else {
            return Err(DebugError::Unsupported);
        };
        if source != M6507 || *line == 0 {
            return Err(DebugError::InvalidTarget);
        }
        let table = self.symbols.source();
        let path = table.resolve_file(file).ok_or(DebugError::InvalidTarget)?;
        let (actual, places) = table
            .code_at_or_after(path, *line)
            .ok_or(DebugError::InvalidTarget)?;
        let places = places.to_vec();
        *file = path.into();
        *bound_line = Some(actual);
        if old.is_some_and(|id| !self.has_rule(id)) {
            return Err(DebugError::UnknownRule);
        }
        let same = self
            .exec
            .obs
            .sources
            .iter()
            .find(|&(id, prior)| Some(*id) != old && *prior == places)
            .map(|(&id, _)| id);
        if let Some(id) = same {
            return if old.is_none() {
                Ok(id)
            } else {
                Err(DebugError::InvalidTarget)
            };
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.drop_rule(old);
        }
        self.exec.obs.sources.insert(id, places);
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    /// Withdraw every source-line rule: the lines they were bound to are gone.
    pub(crate) fn drop_source_rules(&mut self) {
        let ids: Vec<RuleId> = self.exec.obs.sources.keys().copied().collect();
        for id in ids {
            self.drop_rule(id);
        }
    }

    /// Admit a rule, replacing `old` when given.
    pub(crate) fn install(
        &mut self,
        rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        if matches!(rule.selector, RuleSelector::SourceLine { .. }) {
            return self.install_source(rule, old);
        }
        let mut spec = None;
        let valid = match &rule.selector {
            RuleSelector::Instruction { pc } => rule.source == M6507 && *pc <= 0xffff,
            RuleSelector::Access {
                space: AccessSpace::Architectural(BUS),
                addresses,
                kind,
                lanes,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: RuleAction::Stop,
            } => {
                rule.source == M6507
                    && !addresses.is_empty()
                    && *addresses.end() <= 0xffff
                    && match kind {
                        AccessKind::Execute => *lanes == 0 && value.is_none(),
                        AccessKind::Read | AccessKind::Write => {
                            matches!(*lanes, 0 | 1) && value.is_none_or(|v| v <= 0xff)
                        }
                    }
            }
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } => {
                let condition = options
                    .condition
                    .as_deref()
                    .map(Condition::compile)
                    .transpose()
                    .map_err(|diagnostic| DebugError::InvalidCondition {
                        offset: diagnostic.offset,
                    })?;
                spec = Some(Spec {
                    condition,
                    action: options.action,
                    every: options.every,
                    once: options.once,
                });
                rule.source == M6507 && *pc <= 0xffff
            }
            RuleSelector::Field { .. } => rule.source == TIA,
            _ => return Err(DebugError::Unsupported),
        };
        if !valid {
            return Err(DebugError::InvalidTarget);
        }
        if old.is_some_and(|id| !self.has_rule(id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.drop_rule(old);
        }
        if let Some(spec) = spec {
            self.conditional.insert(
                id,
                Conditional {
                    spec,
                    status: RuleStatus::default(),
                    active: true,
                },
            );
        }
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    /// Arm a step from the machine at its cut.
    pub(crate) fn arm_step(
        &mut self,
        system: &System<A2600>,
        unit: StepUnit,
    ) -> Result<RuleId, DebugError> {
        let registers = system.a2600_registers();
        let cpu = |master: SourceId| {
            if master == M6507 {
                Ok(())
            } else {
                Err(DebugError::InvalidTarget)
            }
        };
        let mut line = None;
        let (goal, sp, navigation) = match unit {
            StepUnit::Instruction { master } => {
                cpu(master)?;
                (Goal::Instruction, None, false)
            }
            StepUnit::Over { master } => {
                cpu(master)?;
                // Only a call about to run goes to its return. Anywhere else
                // the step is one instruction.
                match system.a2600_next_opcode() {
                    Some(at) if system.a2600_peek(mirror_u16(at)) == 0x20 => {
                        let ret = mirror(u32::from(at) + 3);
                        (Goal::RunTo { pc: ret }, Some(registers.s), true)
                    }
                    _ => (Goal::Instruction, None, false),
                }
            }
            StepUnit::Out { master } => {
                cpu(master)?;
                (Goal::Out, Some(registers.s), true)
            }
            StepUnit::RunTo { master, pc } => {
                cpu(master)?;
                if pc > 0xffff {
                    return Err(DebugError::InvalidTarget);
                }
                (Goal::RunTo { pc: mirror(pc) }, None, true)
            }
            StepUnit::Source { master } => {
                cpu(master)?;
                // Without a line to leave, a source step is one instruction.
                line = self.source_line_of_next(system);
                if line.is_some() {
                    (Goal::Source, None, true)
                } else {
                    (Goal::Instruction, None, false)
                }
            }
            StepUnit::MariaZone | StepUnit::MariaDli | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
            StepUnit::Line => (Goal::Line, None, false),
            StepUnit::Field => (Goal::Field, None, false),
            StepUnit::Beam(BeamTarget::Wsync) => (Goal::Wsync, None, true),
            StepUnit::Beam(BeamTarget::Position { line, clock }) => {
                if line > LAST_LINE || clock >= LINE_CLOCKS {
                    return Err(DebugError::InvalidTarget);
                }
                (Goal::Beam { line, clock }, None, true)
            }
        };
        let id = self.allocate()?;
        self.cancel_step();
        self.exec.obs.step = Some(Step {
            id,
            unit,
            goal,
            start: system.cut().edge,
            sp,
            line,
        });
        self.remaining = if navigation { STEP_FIELDS } else { 0 };
        Ok(id)
    }

    /// The reason a field-end stop carries when a step field is armed.
    pub(crate) fn frame_step(&self) -> Option<RuleMatch<StopDetail>> {
        self.exec
            .obs
            .step
            .filter(|step| step.goal == Goal::Field)
            .map(|step| RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            })
    }

    /// The exclusive edge a run goes to: the field ceiling, or the earlier end of
    /// a line or beam step.
    pub(crate) fn horizon(&self, system: &System<A2600>, ceiling: u64) -> u64 {
        let from = system.cut().edge;
        let goal = match self.exec.obs.step.map(|step| step.goal) {
            Some(Goal::Line) => system.a2600_line_end(),
            Some(Goal::Beam { line, clock }) => beam_edge(system, line, clock),
            _ => u64::MAX,
        };
        ceiling.min(goal).max(from)
    }

    /// Settle a run that reached its horizon without a stop: a line or beam step
    /// arrives, or has not yet.
    pub(crate) fn arrival(&mut self, system: &System<A2600>, start: Time) -> Option<DebugStop> {
        let step = self.exec.obs.step?;
        let cut = system.cut();
        let timing = system.a2600_timing();
        if cut == start || timing.position() != beam_clock(&step) {
            return None;
        }
        let detail = match step.goal {
            Goal::Line => StopDetail::Line {
                raster: timing.raster(),
            },
            Goal::Beam { line, .. } if timing.raster() == line => StopDetail::Step(step.unit),
            _ => return None,
        };
        self.cancel_step();
        Some(DebugStop {
            source: M6507,
            detail,
            ..field_stop(step.id, cut)
        })
    }

    /// Account a completed field: field rules, and the limit of a navigation step.
    pub(crate) fn field_done(
        &mut self,
        system: &System<A2600>,
        cut: Time,
        stops: &mut Vec<DebugStop>,
    ) {
        let sequence = system.a2600_timing().boundary().map_or(0, |b| b.sequence);
        let index = sequence.saturating_sub(1);
        let first = stops.len();
        for (&id, rule) in &self.exec.obs.rules {
            if rule.selector == (RuleSelector::Field { index }) {
                stops.push(field_stop(id, cut));
            }
        }
        if self.remaining != 0 {
            self.remaining -= 1;
            if self.remaining == 0
                && let Some(step) = self.exec.obs.step
            {
                stops.push(DebugStop {
                    source: M6507,
                    detail: StopDetail::StepLimit {
                        unit: step.unit,
                        fields: STEP_FIELDS,
                    },
                    ..field_stop(step.id, cut)
                });
                self.cancel_step();
            }
        }
        stops[first..].sort_unstable_by_key(|stop| stop.rule_id);
    }

    /// Turn the stops of a run into the reportable ones. A stop that only
    /// asked to look again (a conditional rule that is false, a call whose stack
    /// has not unwound, a line step that must recompute its edge) resumes.
    pub(crate) fn project(
        &mut self,
        system: &System<A2600>,
        hits: Vec<StopRequest<StopDetail>>,
        stops: &mut Vec<DebugStop>,
    ) {
        // Every hit is waived on resume, reported or not, so that the same
        // pending event does not stop the run again.
        self.exec.resume.replace(&hits);
        for hit in hits {
            if let Some(step) = self.exec.obs.step.filter(|step| step.id == hit.rule_id) {
                if !step_reached(&self.symbols, system, step, &hit) {
                    continue;
                }
                self.cancel_step();
            } else if self.exec.obs.sources.contains_key(&hit.rule_id) {
                let StopDetail::Instruction { pc } = hit.reason else {
                    continue;
                };
                // The bus address matched in the observer. Whether the bank the
                // line's code is in is the one mapped is known here.
                if !self.source_mapped(system, hit.rule_id, pc) {
                    continue;
                }
            } else if self.conditional.contains_key(&hit.rule_id) {
                let StopDetail::Instruction { pc } = hit.reason else {
                    continue;
                };
                if !self.resolve(system, hit.rule_id, pc, system.cut()) {
                    continue;
                }
            }
            let mut stop = debug_stop(system, hit);
            if let Some(location) = &mut stop.location {
                location.label = self.name_at(system, location.pc);
            }
            stops.push(stop);
        }
    }

    /// Whether a place of the source-line rule `id` is at `pc` in the current
    /// mapping: a place with no bank is wherever its bus address is, one with a
    /// bank only while that bank's byte is the one a fetch there reaches.
    fn source_mapped(&self, system: &System<A2600>, id: RuleId, pc: u32) -> bool {
        let Some(places) = self.exec.obs.sources.get(&id) else {
            return false;
        };
        let image = rom_image(system, pc);
        places.iter().any(|place| {
            u32::from(place.address) == mirror(pc)
                && place.image.is_none_or(|wanted| image == Some(wanted))
        })
    }

    /// Evaluate a conditional rule at its stop, count the match and say whether the
    /// stop is reported.
    fn resolve(&mut self, system: &System<A2600>, id: RuleId, pc: u32, cut: Time) -> bool {
        let Some(entry) = self.conditional.get_mut(&id) else {
            return true;
        };
        if !entry.active {
            return false;
        }
        let timing = system.a2600_timing();
        let peek = |address: u16| system.a2600_peek(address);
        let result = entry.spec.condition.as_ref().map_or(Ok(1), |condition| {
            condition.evaluate(&condition::Context {
                registers: system.a2600_registers(),
                pc,
                tick: cut.edge,
                beam: condition::Beam {
                    frame: timing.boundary().map_or(0, |b| b.sequence),
                    line: timing.raster(),
                    clock: timing.position(),
                },
                peek: &peek,
            })
        });
        let source = u16::try_from(M6507.0).expect("small source id");
        let mut record = |status: &mut RuleStatus, occurrence: u64, category: RuleHitCategory| {
            let hit = RuleHit {
                rule_id: id,
                source,
                at: cut,
                occurrence,
                category,
            };
            status.last = Some(hit);
            if self.hits.len() == HIT_LOG {
                self.hits.pop_front();
            }
            self.hits.push_back(hit);
        };
        let status = &mut entry.status;
        let value = match result {
            Ok(value) => value,
            Err(diagnostic) => {
                status.unavailable += 1;
                status.disabled = true;
                entry.active = false;
                self.exec.obs.muted.insert(id);
                let matches = status.matches;
                record(
                    status,
                    matches,
                    RuleHitCategory::Unavailable {
                        offset: diagnostic.offset,
                        reason: diagnostic.reason.text(),
                    },
                );
                return false;
            }
        };
        if value == 0 {
            return false;
        }
        status.matches += 1;
        let occurrence = status.matches;
        if entry
            .spec
            .every
            .is_some_and(|every| occurrence % u64::from(every.get()) != 0)
        {
            return false;
        }
        status.actions += 1;
        let stop = entry.spec.action == RuleAction::Stop;
        record(
            status,
            occurrence,
            if stop {
                RuleHitCategory::Stop
            } else {
                RuleHitCategory::Mark
            },
        );
        if entry.spec.once {
            status.disabled = true;
            entry.active = false;
            self.exec.obs.muted.insert(id);
        }
        stop
    }
}

const fn mirror_u16(address: u16) -> u16 {
    address & 0x1fff
}

/// The colour clock a beam step waits for. A line step waits for clock 0.
const fn beam_clock(step: &Step) -> u16 {
    match step.goal {
        Goal::Beam { clock, .. } => clock,
        _ => 0,
    }
}

/// The edge at which the beam reaches `clock` of `line`, if it is ahead on this
/// line, else the end of this line.
fn beam_edge(system: &System<A2600>, line: u16, clock: u16) -> u64 {
    let timing = system.a2600_timing();
    let from = system.cut().edge;
    let position = timing.position();
    if timing.raster() == line && position < clock && !timing.held() {
        (from - from % COLOUR_TICKS) + u64::from(clock - position) * COLOUR_TICKS
    } else {
        system.a2600_line_end()
    }
}

/// The image offset of the cartridge ROM byte a read at `address` reaches in the
/// current mapping. Nothing for a byte that is not ROM or has no plain image offset.
pub(crate) fn rom_image(system: &System<A2600>, address: u32) -> Option<u32> {
    let address = u16::try_from(mirror(address)).expect("13 bits");
    system
        .a2600_backing(address, false)
        .filter(|backing| backing.space == BACKING_ROM)
        .map(|backing| backing.offset)
}

/// The image offset of a byte fetched from ROM bank `bank` at `address`.
pub(crate) fn bank_image(system: &System<A2600>, bank: u16, address: u32) -> u32 {
    image_offset(u32::from(bank), system.a2600_rom_bank_len(), address)
}

/// The address of the instruction the 6507 is about to run.
fn next_pc(system: &System<A2600>) -> u32 {
    u32::from(
        system
            .a2600_next_opcode()
            .unwrap_or_else(|| system.a2600_registers().pc),
    )
}

/// The source line of the instruction at `pc` in the current mapping, as a key.
fn source_key(symbols: &A2600Symbols, system: &System<A2600>, pc: u32) -> Option<(usize, u32)> {
    let rows = symbols.source();
    rom_image(system, pc)
        .and_then(|image| rows.line_key(pc, Some(image)))
        .or_else(|| rows.line_key(pc, None))
}

/// Whether a stop of the armed step is the step's end.
fn step_reached(
    symbols: &A2600Symbols,
    system: &System<A2600>,
    step: Step,
    hit: &StopRequest<StopDetail>,
) -> bool {
    let registers = system.a2600_registers();
    match step.goal {
        Goal::Instruction | Goal::Wsync => true,
        // A line the sidecars do not know is not a new line to stop on.
        Goal::Source => {
            let now = source_key(symbols, system, next_pc(system));
            now.is_some() && now != step.line
        }
        Goal::Field => matches!(hit.site, StopSite::FieldEnd),
        // The call returned when the stack is where it was before the call.
        Goal::RunTo { .. } => step.sp.is_none_or(|sp| registers.s == sp),
        // The return left the stack above where the step began.
        Goal::Out => step.sp.is_none_or(|sp| registers.s > sp),
        Goal::Line | Goal::Beam { .. } => false,
    }
}

/// The location of the instruction at `pc` in the live mapping.
pub(crate) fn location(system: &System<A2600>, pc: u32) -> Location {
    let at = u16::try_from(pc & 0xffff).expect("masked");
    let first = system.a2600_peek(mirror_u16(at));
    let len = mos6502::instruction_len(first);
    let bytes = (0..len)
        .map(|offset| {
            let offset = u16::try_from(offset).expect("at most three bytes");
            system.a2600_peek(mirror_u16(at.wrapping_add(offset)))
        })
        .collect();
    Location {
        pc: u32::from(at),
        bytes,
        complete: true,
        label: None,
    }
}

fn debug_stop(system: &System<A2600>, hit: StopRequest<StopDetail>) -> DebugStop {
    let field = matches!(hit.site, StopSite::FieldEnd);
    let pc = match hit.reason {
        StopDetail::Instruction { pc } => Some(pc),
        _ if field => None,
        _ => Some(u32::from(system.a2600_registers().pc)),
    };
    DebugStop {
        source: if field { TIA } else { M6507 },
        at: hit.at,
        occurrence: hit.occurrence,
        rule_id: hit.rule_id,
        pending: hit.pending,
        detail: hit.reason,
        location: pc.map(|pc| location(system, pc)),
        activity: hit.activity.map(|activity| CpuActivity {
            access: activity.access.map(|access| CpuAccess {
                address: access.address,
                kind: access.kind,
                pending: access.pending,
            }),
            address_registers: Vec::new(),
            exception_vector: activity.exception_vector,
            interrupt_accepted: activity.interrupt_accepted,
        }),
    }
}
