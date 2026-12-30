// SPDX-License-Identifier: MPL-2.0
//! Join instruction starts with the boundaries used by the stack journal in the
//! retained prefix. A boundary describes the stack *after* the instruction,
//! so charge the current function before applying the transition.

use alloc::{collections::BTreeMap, vec::Vec};
use core::{cell::RefCell, cmp::Reverse, mem};
use top_core::{
    Flow, Observer, ProbeEvent, Rewind, Time,
    observe::{InputKind, InstructionStart, StackBoundary, StackFlow, StackLevel},
};
use top_host_api::{
    MAX_PROFILE_CALL_NODES, MAX_PROFILE_FUNCTIONS, MAX_PROFILE_PASS_EVENTS, MAX_PROFILE_PCS,
    MAX_PROFILE_PENDING_EVENTS, MAX_PROFILE_STACK_DEPTH, MAX_PROFILE_SYMBOL_BYTES, MdProfilerView,
    ProfileAddress, ProfileCallNode, ProfileCallTree, ProfileCost, ProfileCpu, ProfileFunction,
    ProfileLoss, ProfilePc,
    evidence::{ContextDictionary, ContextId, InstructionMapping, MappedStart},
};
use top_probe::{listing::Cpu, symbols::Symbols};

/// How a board qualifies a program address with a bank.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Banking {
    /// The Mega Drive: the Z80 window `$8000`-`$FFFF` carries its bank register, and
    /// symbols resolve through the translated 68000 address.
    #[default]
    Md,
    /// Fixed code windows (Neo Geo CD). RAM occurrences can still change.
    None,
    /// Resolve destinations at the next retained start. The stack callback
    /// alone does not identify a cartridge mapping.
    Reported,
}

#[derive(Clone, Copy)]
enum Targets {
    /// MD supplies a live window register, usable at any Z80 window PC.
    Md(u16),
    /// Optional independent proof for the saved return PC, never the callee.
    Return(Option<InstructionMapping>),
}

#[derive(Clone, Copy)]
enum Sample {
    Start(MappedStart),
    Boundary(StackBoundary, Targets),
    Reset(u64),
    Halted(u64),
}

impl Sample {
    fn retained(self, cut: Time) -> bool {
        match self {
            Self::Start(sample) => sample.start.at.edge < cut.edge,
            // A CPU can commit the final work before the retirement edge.
            Self::Boundary(event, _) => event.at <= cut.edge,
            Self::Reset(at) | Self::Halted(at) => at < cut.edge,
        }
    }
}

#[derive(Default)]
struct Stream {
    events: Vec<Sample>,
    dropped: u64,
}

#[derive(Default)]
pub(crate) struct Pass([Stream; 2]);

/// A pass's position, to return to when the scheduler withdraws what followed.
pub(super) type PassMark = [(usize, u64); 2];

impl Pass {
    /// Attach identities assigned at retention before any cost is charged.
    pub(super) fn qualify(&mut self, lookup: &impl Fn(usize, u64) -> Option<InstructionMapping>) {
        for (cpu, stream) in self.0.iter_mut().enumerate() {
            for event in &mut stream.events {
                if let Sample::Start(sample) = event {
                    sample.mapping = sample.mapping.or_else(|| lookup(cpu, sample.start.at.edge));
                }
            }
        }
    }

    /// An instruction started on `master`.
    pub(super) fn start(&mut self, master: u8, start: MappedStart) {
        self.record(master, Sample::Start(start));
    }

    /// A stack boundary was committed on `master`.
    pub(super) fn boundary(
        &mut self,
        master: u8,
        boundary: StackBoundary,
        saved: Option<InstructionMapping>,
    ) {
        self.record(master, Sample::Boundary(boundary, Targets::Return(saved)));
    }

    /// `master` accepted a reset or halted.
    pub(super) fn accept(&mut self, master: u8, kind: InputKind, at: u64) {
        let sample = match kind {
            InputKind::Reset => Some(Sample::Reset(at)),
            InputKind::Halted => Some(Sample::Halted(at)),
            _ => None,
        };
        if let Some(sample) = sample {
            self.record(master, sample);
        }
    }

    pub(super) fn mark(&self) -> PassMark {
        core::array::from_fn(|cpu| (self.0[cpu].events.len(), self.0[cpu].dropped))
    }

    pub(super) fn rewind(&mut self, mark: &PassMark) {
        for (stream, &(len, dropped)) in self.0.iter_mut().zip(mark) {
            stream.events.truncate(len);
            stream.dropped = dropped;
        }
    }

    fn record(&mut self, master: u8, sample: Sample) {
        if let Some(stream) = self.0.get_mut(usize::from(master)) {
            if stream.events.len() < MAX_PROFILE_PASS_EVENTS {
                stream.events.push(sample);
            } else {
                stream.dropped = stream.dropped.saturating_add(1);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PendingCall {
    destination: u32,
    level: StackLevel,
    return_to: ProfileAddress,
    caller: StackLevel,
}

#[derive(Clone, Copy)]
struct Frame {
    entry: ProfileAddress,
    level: StackLevel,
    return_to: ProfileAddress,
    caller: StackLevel,
    /// This frame's call path, or `None` when the call tree had no room for it.
    path: Option<usize>,
}

/// The parent of a call path that starts a tree.
const PATH_START: usize = usize::MAX;

/// One node of the call tree: a function reached through one chain of callers.
#[derive(Clone, Copy)]
struct CallPath {
    /// The caller's node, or [`PATH_START`].
    parent: usize,
    entry: ProfileAddress,
    entries: u64,
    own: ProfileCost,
}

#[derive(Clone, Copy, Default)]
struct FunctionCost {
    entries: u64,
    own: ProfileCost,
    inclusive: ProfileCost,
    approximate_own: ProfileCost,
    approximate_inclusive: ProfileCost,
}

#[derive(Default)]
struct CpuLog {
    banking: Banking,
    pcs: BTreeMap<ProfileAddress, ProfileCost>,
    functions: BTreeMap<ProfileAddress, FunctionCost>,
    total: ProfileCost,
    loss: ProfileLoss,
    resets: u64,
    contexts: ContextDictionary,
    start: Option<(MappedStart, ProfileAddress)>,
    pending_call: Option<PendingCall>,
    // Calls interrupted before their first opcode, paired with the depth
    // to which the matching interrupt return must unwind.
    suspended: Vec<(usize, PendingCall)>,
    pending_return: Option<ProfileAddress>,
    root: Option<ProfileAddress>,
    /// The call path of `root`, or `None` when the call tree had no room for it.
    root_path: Option<usize>,
    stack: Vec<Frame>,
    /// The call tree, in first-seen order: a parent precedes its children.
    paths: Vec<CallPath>,
    /// Finds a node from its parent and entry.
    path_index: BTreeMap<(usize, ProfileAddress), usize>,
    /// Cost of the paths the full tree left out.
    omitted_paths: ProfileCost,
    future: [Option<Sample>; MAX_PROFILE_PENDING_EVENTS],
}

fn address(banking: Banking, cpu: Cpu, pc: u32, bank: Option<u16>) -> ProfileAddress {
    let pc = pc & cpu.mask();
    ProfileAddress {
        context: None,
        pc,
        bank: match banking {
            Banking::Md => (cpu == Cpu::Z80 && pc >= 0x8000).then_some(bank.unwrap_or(0)),
            Banking::None => None,
            Banking::Reported => bank,
        },
    }
}

fn resolve(
    banking: Banking,
    symbols: &Symbols,
    cpu: Cpu,
    address: ProfileAddress,
) -> Option<(&str, u32)> {
    // A flat label can precede this window or belong to another occurrence.
    if address.context.is_some() {
        return None;
    }
    let (owner, pc, first) = if let (Banking::Md, Some(bank)) = (banking, address.bank) {
        let first = u32::from(bank) << 15;
        (Cpu::M68k, first | (address.pc & 0x7fff), first)
    } else {
        (cpu, address.pc, 0)
    };
    symbols
        .resolve(owner, pc)
        .filter(|&(_, offset)| pc - offset >= first)
}

fn bounded_name(name: &str) -> &str {
    let mut end = name.len().min(MAX_PROFILE_SYMBOL_BYTES);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

fn add(total: &mut ProfileCost, ticks: u64) {
    total.executions = total.executions.saturating_add(1);
    total.ticks = total.ticks.saturating_add(ticks);
}

fn increment(counter: &mut u64) {
    *counter = counter.saturating_add(1);
}

fn bounded_entry<K: Ord, V: Default>(
    map: &mut BTreeMap<K, V>,
    key: K,
    bound: usize,
) -> Option<&mut V> {
    if map.len() < bound {
        Some(map.entry(key).or_default())
    } else {
        map.get_mut(&key)
    }
}

fn above(cpu: Cpu, sp: u32, base: u32) -> bool {
    let mask = if cpu == Cpu::Z80 { 0xffff } else { u32::MAX };
    (1..=(mask >> 1)).contains(&(sp.wrapping_sub(base) & mask))
}

impl CpuLog {
    fn abandon_start(&mut self) {
        if self.start.take().is_some() {
            increment(&mut self.loss.abandoned_starts);
        }
    }

    fn forget_context(&mut self) {
        if self.pending_call.take().is_some() {
            increment(&mut self.loss.omitted_function_entries);
        }
        self.loss.omitted_function_entries = self
            .loss
            .omitted_function_entries
            .saturating_add(self.suspended.len() as u64);
        self.suspended.clear();
        self.pending_return = None;
        self.stack.clear();
        self.root = None;
        self.root_path = None;
    }

    /// The call path of `entry` under `parent`, added when the tree has room.
    /// A parent the tree left out leaves its callees out too.
    fn path(&mut self, parent: Option<usize>, entry: ProfileAddress) -> Option<usize> {
        let parent = parent?;
        if let Some(&path) = self.path_index.get(&(parent, entry)) {
            return Some(path);
        }
        if self.paths.len() >= MAX_PROFILE_CALL_NODES {
            return None;
        }
        let path = self.paths.len();
        self.paths.push(CallPath {
            parent,
            entry,
            entries: 0,
            own: ProfileCost::default(),
        });
        self.path_index.insert((parent, entry), path);
        Some(path)
    }

    /// Charge one instruction to the call path that ran it.
    fn credit_path(&mut self, path: Option<usize>, ticks: u64) {
        if let Some(path) = path
            && let Some(node) = self.paths.get_mut(path)
        {
            add(&mut node.own, ticks);
        } else {
            add(&mut self.omitted_paths, ticks);
        }
    }

    fn lose_stack(&mut self) {
        increment(&mut self.loss.stack_discontinuities);
        self.forget_context();
    }

    fn gap(&mut self) {
        self.abandon_start();
        self.forget_context();
        self.future.fill(None);
    }

    fn credit_function(&mut self, entry: ProfileAddress, ticks: u64, own: bool, approximate: bool) {
        let Some(cost) = bounded_entry(&mut self.functions, entry, MAX_PROFILE_FUNCTIONS) else {
            add(&mut self.loss.omitted_function_inclusive, ticks);
            if own {
                add(&mut self.loss.omitted_function_self, ticks);
            }
            return;
        };
        add(&mut cost.inclusive, ticks);
        if own {
            add(&mut cost.own, ticks);
        }
        if approximate {
            add(&mut cost.approximate_inclusive, ticks);
            if own {
                add(&mut cost.approximate_own, ticks);
            }
        }
    }

    // A fixed-map function can span many independently installed words.
    // Preserve its entry while charging each PC to its own occurrence.
    // A new segment or a replacement at the entry itself breaks ownership.
    fn same_context(&self, entry: ProfileAddress, pc: ProfileAddress) -> bool {
        if entry.context == pc.context {
            return true;
        }
        if self.banking != Banking::None || entry.pc == pc.pc {
            return false;
        }
        let segment = |address: ProfileAddress| {
            self.contexts
                .get(address.context?)
                .map(|m| m.scope.occurrence().segment)
        };
        matches!((segment(entry), segment(pc)), (Some(a), Some(b)) if a == b)
    }

    fn complete_instruction(
        &mut self,
        cpu: Cpu,
        symbols: &Symbols,
        (sample, pc): (MappedStart, ProfileAddress),
        end: u64,
    ) {
        let Some(ticks) = end.checked_sub(sample.start.at.edge) else {
            increment(&mut self.loss.abandoned_starts);
            self.lose_stack();
            return;
        };
        add(&mut self.total, ticks);
        if pc.context == Some(ContextId::LOST) {
            add(&mut self.loss.omitted_pcs, ticks);
            add(&mut self.loss.omitted_function_self, ticks);
            add(&mut self.loss.omitted_function_inclusive, ticks);
            add(&mut self.omitted_paths, ticks);
            return;
        }
        if let Some(cost) = bounded_entry(&mut self.pcs, pc, MAX_PROFILE_PCS) {
            add(cost, ticks);
        } else {
            add(&mut self.loss.omitted_pcs, ticks);
        }

        if self.stack.last().is_some_and(|frame| {
            !self.same_context(frame.entry, pc)
                || matches!((frame.entry.bank, pc.bank), (Some(entry), Some(bank)) if entry != bank)
        }) {
            self.lose_stack();
        }
        if self.stack.is_empty() {
            let entry = if let Some((_, offset)) = resolve(self.banking, symbols, cpu, pc) {
                ProfileAddress {
                    pc: pc.pc - offset,
                    ..pc
                }
            } else {
                self.root
                    .filter(|root| root.bank == pc.bank && self.same_context(*root, pc))
                    .unwrap_or(pc)
            };
            // An inferred root that stays the same keeps its path.
            if self.root != Some(entry) || self.root_path.is_none() {
                self.root_path = self.path(Some(PATH_START), entry);
            }
            self.root = Some(entry);
            self.credit_function(entry, ticks, true, true);
            self.credit_path(self.root_path, ticks);
            return;
        }

        let running = self.stack.last().and_then(|frame| frame.path);
        self.credit_path(running, ticks);
        for index in (0..self.stack.len()).rev() {
            let entry = self.stack[index].entry;
            self.credit_function(entry, ticks, index + 1 == self.stack.len(), false);
        }
        if let Some(root) = self.root {
            self.credit_function(root, ticks, false, true);
        }
    }

    fn enter(&mut self, call: PendingCall, entry: ProfileAddress) {
        if let Some(cost) = bounded_entry(&mut self.functions, entry, MAX_PROFILE_FUNCTIONS) {
            increment(&mut cost.entries);
        } else {
            increment(&mut self.loss.omitted_function_entries);
        }
        if self.stack.len() == MAX_PROFILE_STACK_DEPTH {
            increment(&mut self.loss.stack_overflows);
            self.forget_context();
        }
        let parent = match self.stack.last() {
            Some(frame) => frame.path,
            None if self.root.is_some() => self.root_path,
            None => Some(PATH_START),
        };
        let path = self.path(parent, entry);
        if let Some(path) = path {
            increment(&mut self.paths[path].entries);
        }
        self.stack.push(Frame {
            entry,
            level: call.level,
            return_to: call.return_to,
            caller: call.caller,
            path,
        });
    }

    fn begin_instruction(&mut self, cpu: Cpu, sample: MappedStart) {
        if let Some((previous, _)) = self.start {
            if previous == sample {
                return;
            }
            self.abandon_start();
            self.lose_stack();
        }
        let start = sample.start;
        let pc = if sample.mapping.is_some() {
            self.contexts.project(sample)
        } else {
            address(self.banking, cpu, start.pc, start.bank)
        };
        if pc.context == Some(ContextId::LOST)
            || self
                .pending_return
                .take()
                .is_some_and(|expected| expected != pc)
        {
            self.lose_stack();
        }
        if let Some(call) = self.pending_call {
            if call.destination == pc.pc
                && (self.banking == Banking::None || pc.context.is_some() || pc.bank.is_some())
            {
                self.pending_call = None;
                self.enter(call, pc);
            } else {
                // A redirect or missing evidence is a gap. Do not assign
                // the entry to a later matching PC.
                self.lose_stack();
            }
        }
        self.start = Some((sample, pc));
    }

    fn pending_at_boundary(&mut self, boundary: StackBoundary) {
        if self.pending_return.is_some() {
            self.lose_stack();
            return;
        }
        let Some(call) = self.pending_call else {
            return;
        };
        // Interrupt entry can precede Insn. Only a proven saved PC and
        // pre-entry stack can defer the still-unqualified destination.
        if boundary.flow == StackFlow::Interrupt
            && boundary.interrupt_frame == Some((call.destination, call.level))
        {
            if self.suspended.len() < MAX_PROFILE_STACK_DEPTH {
                self.suspended.push((self.stack.len(), call));
                self.pending_call = None;
                return;
            }
            increment(&mut self.loss.stack_overflows);
        }
        self.lose_stack();
    }

    fn boundary(&mut self, cpu: Cpu, symbols: &Symbols, boundary: StackBoundary, targets: Targets) {
        use StackFlow::{Call, Exception, Interrupt, Ordinary, Return};
        self.pending_at_boundary(boundary);
        let start = self.start.take();
        if boundary.flow == Interrupt {
            if start.is_some() {
                increment(&mut self.loss.abandoned_starts);
            }
        } else if let Some(start) = start {
            self.complete_instruction(cpu, symbols, start, boundary.at);
        } else {
            increment(&mut self.loss.unpaired_boundaries);
        }

        let bank = match targets {
            Targets::Md(bank) => Some(bank),
            Targets::Return(_) => None,
        };
        let pc = address(self.banking, cpu, boundary.pc, bank);
        match (boundary.flow, boundary.interrupt_frame) {
            (
                Call { return_pc, caller }
                | Exception {
                    return_pc, caller, ..
                },
                _,
            )
            | (Interrupt, Some((return_pc, caller))) => {
                let return_to = if let Targets::Return(Some(mapping)) = targets {
                    self.contexts.project_mapping(return_pc, mapping)
                } else {
                    let saved = bank.map(|live| {
                        start
                            .and_then(|(sample, _)| sample.start.bank)
                            .unwrap_or(live)
                    });
                    address(self.banking, cpu, return_pc, saved)
                };
                let call = PendingCall {
                    destination: pc.pc,
                    level: boundary.level,
                    return_to,
                    caller,
                };
                if self.banking == Banking::Md {
                    self.enter(call, pc);
                } else {
                    self.pending_call = Some(call);
                }
            }
            (Return { popped }, _) => {
                if let Some(frame) = self.stack.pop()
                    && frame.return_to.pc == pc.pc
                    && frame.caller == boundary.level
                    && frame.level.supervisor == popped.supervisor
                    && above(cpu, popped.sp, frame.level.sp)
                    && (self.banking == Banking::Reported || frame.return_to == pc)
                {
                    if self.banking == Banking::Reported {
                        self.pending_return = Some(frame.return_to);
                    }
                    if self
                        .suspended
                        .last()
                        .is_some_and(|(depth, _)| *depth == self.stack.len())
                    {
                        self.pending_call = self.suspended.pop().map(|(_, call)| call);
                    }
                } else {
                    self.lose_stack();
                }
            }
            (Ordinary, _) => {
                // Local pushes and pops are compatible with the frame. An
                // ordinary instruction escaping its entry SP or switching
                // stack banks ends the trustworthy chain.
                if self.stack.last().is_some_and(|frame| {
                    frame.level.supervisor != boundary.level.supervisor
                        || above(cpu, boundary.level.sp, frame.level.sp)
                }) {
                    self.lose_stack();
                }
            }
            (Interrupt, None) => self.lose_stack(),
        }
    }

    fn observe(&mut self, cpu: Cpu, symbols: &Symbols, sample: Sample) {
        match sample {
            Sample::Start(sample) => self.begin_instruction(cpu, sample),
            Sample::Boundary(boundary, targets) => self.boundary(cpu, symbols, boundary, targets),
            Sample::Reset(_) => {
                increment(&mut self.resets);
                self.abandon_start();
                self.forget_context();
            }
            Sample::Halted(_) => {
                self.abandon_start();
                if self.pending_call.is_some() || self.pending_return.is_some() {
                    self.lose_stack();
                }
            }
        }
    }

    fn retain(&mut self, cpu: Cpu, symbols: &Symbols, stream: &mut Stream, cut: Time) {
        let future = mem::take(&mut self.future);
        let mut pending = 0;
        for sample in future.into_iter().flatten().chain(stream.events.drain(..)) {
            if sample.retained(cut) {
                self.observe(cpu, symbols, sample);
            } else if !matches!(sample, Sample::Start(_)) {
                // A pre-start at the exclusive cut is still due. An edit
                // can replace it before resume, so only execution can bind it.
                if let Some(slot) = self.future.get_mut(pending) {
                    *slot = Some(sample);
                    pending += 1;
                } else {
                    increment(&mut stream.dropped);
                }
            }
        }
        if stream.dropped != 0 {
            let dropped = stream.dropped.saturating_add(pending as u64);
            self.loss.dropped_events = self.loss.dropped_events.saturating_add(dropped);
            self.gap();
        }
    }

    fn view(&self, cpu: Cpu, symbols: &Symbols) -> ProfileCpu {
        let mut pcs: Vec<_> = self
            .pcs
            .iter()
            .map(|(&address, &cost)| ProfilePc { address, cost })
            .collect();
        pcs.sort_unstable_by_key(|row| {
            (
                Reverse(row.cost.ticks),
                Reverse(row.cost.executions),
                row.address,
            )
        });
        let mut functions: Vec<_> = self
            .functions
            .iter()
            .map(|(&entry, cost)| ProfileFunction {
                entry,
                symbol: resolve(self.banking, symbols, cpu, entry)
                    .and_then(|(name, offset)| (offset == 0).then(|| bounded_name(name).into())),
                entries: cost.entries,
                self_cost: cost.own,
                inclusive_cost: cost.inclusive,
                approximate_self: cost.approximate_own,
                approximate_inclusive: cost.approximate_inclusive,
            })
            .collect();
        functions.sort_unstable_by_key(|row| {
            (
                Reverse(row.self_cost.ticks),
                Reverse(row.self_cost.executions),
                row.entry,
            )
        });
        let calls = ProfileCallTree {
            nodes: self
                .paths
                .iter()
                .map(|path| ProfileCallNode {
                    parent: (path.parent != PATH_START).then_some(path.parent),
                    entry: path.entry,
                    symbol: resolve(self.banking, symbols, cpu, path.entry).and_then(
                        |(name, offset)| (offset == 0).then(|| bounded_name(name).into()),
                    ),
                    entries: path.entries,
                    self_cost: path.own,
                })
                .collect(),
            omitted: self.omitted_paths,
        };
        ProfileCpu {
            contexts: self.contexts.clone(),
            total: self.total,
            pcs,
            functions,
            calls,
            resets: self.resets,
            loss: self.loss.clone(),
        }
    }
}

pub(super) struct Log {
    cpus: [CpuLog; 2],
    scratch: Pass,
    epoch: u64,
    through: Option<Time>,
    next: Option<(Time, u64)>,
    gaps: u64,
}

impl Log {
    pub(super) fn new(epoch: u64) -> Self {
        Self::with_banking(epoch, Banking::Md)
    }

    /// A log for a board whose addresses are qualified by `banking`.
    pub(super) fn with_banking(epoch: u64, banking: Banking) -> Self {
        Self {
            cpus: core::array::from_fn(|_| CpuLog {
                banking,
                ..CpuLog::default()
            }),
            scratch: Pass::default(),
            epoch,
            through: None,
            next: None,
            gaps: 0,
        }
    }

    pub(super) fn banking(&self) -> Banking {
        self.cpus[0].banking
    }

    pub(super) fn sync(&mut self, cut: Time, machine_epoch: u64) {
        if self
            .next
            .is_some_and(|previous| previous != (cut, machine_epoch))
        {
            increment(&mut self.gaps);
            for cpu in &mut self.cpus {
                cpu.gap();
            }
        }
        self.next = Some((cut, machine_epoch));
    }

    pub(super) fn restore_prediction(&mut self, cut: Time, previous: u64, current: u64) {
        if self.next == Some((cut, previous)) {
            self.next = Some((cut, current));
        }
    }

    pub(super) fn begin(&mut self) -> Pass {
        mem::take(&mut self.scratch)
    }

    pub(super) fn finish<R>(
        &mut self,
        pass: Pass,
        outcome: &top_core::RunOutcome<R>,
        symbols: &Symbols,
    ) {
        use top_core::RunOutcome;
        let cut = match *outcome {
            RunOutcome::Reached(cut)
            | RunOutcome::Stopped { cut, .. }
            | RunOutcome::DeviceStopped { cut, .. }
            | RunOutcome::UnknownHardware { cut, .. }
            | RunOutcome::MediaFault { cut, .. } => Some(cut),
            _ => None,
        };
        self.finish_at(pass, cut, symbols);
    }

    /// Fold a pass up to `cut`, or discard it when the run left no retained prefix.
    pub(super) fn finish_at(&mut self, mut pass: Pass, cut: Option<Time>, symbols: &Symbols) {
        if let Some(cut) = cut {
            for ((log, stream), cpu) in self
                .cpus
                .iter_mut()
                .zip(&mut pass.0)
                .zip([Cpu::M68k, Cpu::Z80])
            {
                log.retain(cpu, symbols, stream, cut);
            }
            self.through = Some(cut);
            if let Some((next, _)) = &mut self.next {
                *next = cut;
            }
        }
        for stream in &mut pass.0 {
            stream.events.clear();
            stream.dropped = 0;
        }
        self.scratch = pass;
    }

    pub(super) fn view(&self, symbols: &Symbols) -> MdProfilerView {
        MdProfilerView {
            m68k: self.cpus[0].view(Cpu::M68k, symbols),
            z80: self.cpus[1].view(Cpu::Z80, symbols),
            epoch: self.epoch,
            through: self.through,
            gaps: self.gaps,
        }
    }
}

pub(super) struct ProfilerObserver<'a, O> {
    base: &'a mut O,
    pass: RefCell<&'a mut Pass>,
}

impl<'a, O> ProfilerObserver<'a, O> {
    pub(super) fn new(base: &'a mut O, pass: &'a mut Pass) -> Self {
        Self {
            base,
            pass: RefCell::new(pass),
        }
    }
}

impl<O: Rewind> Rewind for ProfilerObserver<'_, O> {
    type Mark = (O::Mark, PassMark);

    fn mark(&mut self) -> Self::Mark {
        (self.base.mark(), self.pass.get_mut().mark())
    }

    fn rewind(&mut self, mark: &Self::Mark) {
        self.base.rewind(&mark.0);
        self.pass.get_mut().rewind(&mark.1);
    }
}

impl<O: Observer> Observer for ProfilerObserver<'_, O> {
    type Reason = O::Reason;
    const ENABLED: bool = true;
    const BUS_PROBES: u8 = O::BUS_PROBES;
    const BUS_STREAMS: bool = O::BUS_STREAMS;
    const VDP_DMA_FIFO: bool = O::VDP_DMA_FIFO;
    const VDP_RASTER: bool = O::VDP_RASTER;
    const BUS_IRQ_TELEMETRY: bool = O::BUS_IRQ_TELEMETRY;
    const MD_LATCHES: bool = O::MD_LATCHES;
    const MD_RAM_WRITES: bool = O::MD_RAM_WRITES;
    const STACK_BOUNDARIES: bool = O::STACK_BOUNDARIES;
    const MD_EVENTS: bool = O::MD_EVENTS;
    const RULE_EVENTS: bool = O::RULE_EVENTS;

    fn md_instruction(&self, master: u8, start: InstructionStart) {
        self.pass.borrow_mut().start(
            master,
            MappedStart {
                start,
                mapping: None,
            },
        );
        self.base.md_instruction(master, start);
    }

    fn md_stack(&mut self, master: u8, boundary: StackBoundary, bank: u16) {
        self.pass
            .get_mut()
            .record(master, Sample::Boundary(boundary, Targets::Md(bank)));
        self.base.md_stack(master, boundary, bank);
    }

    fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
        if let ProbeEvent::Accept { master, kind, at } = *event {
            let sample = match kind {
                InputKind::Reset => Some(Sample::Reset(at)),
                InputKind::Halted => Some(Sample::Halted(at)),
                _ => None,
            };
            if let Some(sample) = sample {
                self.pass.get_mut().record(master, sample);
            }
        }
        self.base.probe(event, resumed)
    }

    fn wants_vdp_fifo(&self) -> bool {
        self.base.wants_vdp_fifo()
    }
    fn md_vdp_fifo(&self, event: top_core::VdpFifoEvent) {
        self.base.md_vdp_fifo(event);
    }
    fn wants_vdp_raster(&self) -> bool {
        self.base.wants_vdp_raster()
    }
    fn md_vdp_raster(&self, event: top_core::av::md_raster::MdRasterEvent) {
        self.base.md_vdp_raster(event);
    }
    fn wants_bus_irq(&self) -> bool {
        self.base.wants_bus_irq()
    }
    fn md_bus_irq(&self, event: top_core::BusIrqEvent) {
        self.base.md_bus_irq(event);
    }
    fn md_latches(&mut self, latches: top_core::observe::MdLatches) {
        self.base.md_latches(latches);
    }
    fn md_ram_write(&mut self, write: top_core::MdRamWrite) {
        self.base.md_ram_write(write);
    }
    fn md_finish(
        &mut self,
        from: Time,
        until: Time,
        stop: impl FnMut(u16, Time, u64, u16, Self::Reason),
    ) -> Time {
        self.base.md_finish(from, until, stop)
    }
    fn md_fact(&self, fact: top_core::observe::ObservationFact) {
        self.base.md_fact(fact);
    }
    fn md_announced_handler(&self, fact: &top_core::observe::ObservationFact) {
        self.base.md_announced_handler(fact);
    }
    const PHYSICAL_EVIDENCE: bool = O::PHYSICAL_EVIDENCE;
    fn wants_physical_evidence(&self) -> bool {
        self.base.wants_physical_evidence()
    }
    fn md_origin(&mut self, origin: top_core::observe::MdOrigin) {
        self.base.md_origin(origin);
    }
    fn md_bytes(&self, master: u8, addr: u32, bytes: &[u8]) {
        self.base.md_bytes(master, addr, bytes);
    }
    fn wants_pc_registers(&self, master: u8, pc: u32) -> bool {
        self.base.wants_pc_registers(master, pc)
    }
    fn md_registers(&mut self, regs: Option<top_core::observe::RegisterSample>) {
        self.base.md_registers(regs);
    }
    fn event(&mut self, master: u8, event: &top_core::Event) {
        self.base.event(master, event);
    }
    fn apply(&mut self, resource: u16, event: &top_core::Apply) {
        self.base.apply(resource, event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_probe::Mux;

    const LEVEL: StackLevel = StackLevel {
        sp: 0x1000,
        supervisor: false,
    };

    fn start(at: u64, pc: u32) -> InstructionStart {
        InstructionStart {
            at: Time::md(at),
            pc,
            bank: None,
        }
    }

    fn mapped(at: u64, pc: u32) -> MappedStart {
        MappedStart {
            start: start(at, pc),
            mapping: None,
        }
    }

    fn ordinary(at: u64) -> StackBoundary {
        StackBoundary {
            at,
            pc: 0x100,
            level: LEVEL,
            flow: StackFlow::Ordinary,
            interrupt_frame: None,
        }
    }

    #[test]
    fn md_profiler_bounds_tables_stack_pending_and_provisional_pass() {
        let symbols = Symbols::default();
        let mut cpu = CpuLog::default();
        for index in 0..=MAX_PROFILE_PCS {
            let pc = u32::try_from(index).unwrap() * 2;
            cpu.begin_instruction(Cpu::M68k, mapped(1, pc));
            cpu.boundary(Cpu::M68k, &symbols, ordinary(3), Targets::Md(0));
            // Give each otherwise unlabeled test address a new root.
            cpu.forget_context();
        }
        assert_eq!(cpu.pcs.len(), MAX_PROFILE_PCS);
        assert_eq!(cpu.functions.len(), MAX_PROFILE_FUNCTIONS);
        assert_eq!(
            cpu.loss.omitted_pcs,
            ProfileCost {
                executions: 1,
                ticks: 2
            }
        );
        assert_eq!(
            cpu.loss.omitted_function_self.executions,
            (MAX_PROFILE_PCS + 1 - MAX_PROFILE_FUNCTIONS) as u64
        );

        let call = StackBoundary {
            flow: StackFlow::Call {
                return_pc: 0x10,
                caller: LEVEL,
            },
            ..ordinary(10)
        };
        for _ in 0..=MAX_PROFILE_STACK_DEPTH {
            cpu.boundary(Cpu::M68k, &symbols, call, Targets::Md(0));
        }
        assert_eq!(cpu.stack.len(), 1);
        assert_eq!(cpu.loss.stack_overflows, 1);

        let mut mux = Mux::default();
        let mut pass = Pass::default();
        let mut observer = ProfilerObserver::new(&mut mux, &mut pass);
        observer.md_instruction(0, start(1, 0x100));
        observer.md_stack(0, ordinary(10), 0);
        let mark = observer.mark();
        for _ in 0..MAX_PROFILE_PASS_EVENTS {
            observer.md_instruction(0, start(11, 0x102));
        }
        assert_eq!(
            observer.pass.get_mut().0[0].events.len(),
            MAX_PROFILE_PASS_EVENTS
        );
        assert_eq!(observer.pass.get_mut().0[0].dropped, 2);
        observer.rewind(&mark);
        assert_eq!(pass.0[0].dropped, 0);

        let mut log = Log::new(1);
        log.finish(
            pass,
            &top_core::RunOutcome::<()>::Reached(Time::md(8)),
            &symbols,
        );
        assert_eq!(log.cpus[0].total, ProfileCost::default());
        let mut pass = log.begin();
        pass.record(0, Sample::Start(mapped(10, 0x102)));
        log.finish(pass, &top_core::RunOutcome::<()>::InvalidPolicy, &symbols);
        assert_eq!(log.view(&symbols).through, Some(Time::md(8)));
        let pass = log.begin();
        log.finish(
            pass,
            &top_core::RunOutcome::<()>::Reached(Time::md(10)),
            &symbols,
        );
        assert_eq!(
            log.cpus[0].total,
            ProfileCost {
                executions: 1,
                ticks: 9
            }
        );
        assert!(log.cpus[0].start.is_none());

        let mut pass = log.begin();
        for _ in 0..=MAX_PROFILE_PENDING_EVENTS {
            pass.record(0, Sample::Boundary(ordinary(20), Targets::Md(0)));
        }
        log.finish(
            pass,
            &top_core::RunOutcome::<()>::Reached(Time::md(11)),
            &symbols,
        );
        assert!(log.cpus[0].future.iter().all(Option::is_none));
        assert_eq!(
            log.cpus[0].loss.dropped_events,
            (MAX_PROFILE_PENDING_EVENTS + 1) as u64
        );
    }

    #[test]
    fn md_profiler_call_tree_follows_calls_and_returns() {
        let symbols = Symbols::default();
        let mut cpu = CpuLog::default();
        let inside = StackLevel {
            sp: 0xffc,
            supervisor: false,
        };
        let run = |cpu: &mut CpuLog, from: u64, pc: u32, boundary: StackBoundary| {
            cpu.observe(Cpu::M68k, &symbols, Sample::Start(mapped(from, pc)));
            cpu.observe(
                Cpu::M68k,
                &symbols,
                Sample::Boundary(boundary, Targets::Md(0)),
            );
        };
        // Two instructions of the unlabeled root, the second one a call.
        run(&mut cpu, 0, 0x100, ordinary(4));
        run(
            &mut cpu,
            4,
            0x102,
            StackBoundary {
                pc: 0x200,
                level: inside,
                flow: StackFlow::Call {
                    return_pc: 0x106,
                    caller: LEVEL,
                },
                ..ordinary(10)
            },
        );
        // Two instructions of the callee, the second one its return.
        run(
            &mut cpu,
            10,
            0x200,
            StackBoundary {
                pc: 0x202,
                level: inside,
                ..ordinary(13)
            },
        );
        run(
            &mut cpu,
            13,
            0x202,
            StackBoundary {
                pc: 0x106,
                flow: StackFlow::Return { popped: LEVEL },
                ..ordinary(20)
            },
        );
        // Back in the root, which keeps its path.
        run(&mut cpu, 20, 0x106, ordinary(22));

        assert_eq!(cpu.loss, ProfileLoss::default());
        assert!(cpu.stack.is_empty());
        let view = cpu.view(Cpu::M68k, &symbols);
        let calls = &view.calls;
        assert_eq!(calls.nodes.len(), 2);
        assert_eq!(calls.nodes[0].parent, None);
        assert_eq!(calls.nodes[0].entries, 0);
        assert_eq!(
            calls.nodes[0].self_cost,
            ProfileCost {
                executions: 3,
                ticks: 12
            }
        );
        assert_eq!(calls.nodes[1].parent, Some(0));
        assert_eq!(calls.nodes[1].entry.pc, 0x200);
        assert_eq!(calls.nodes[1].entries, 1);
        assert_eq!(
            calls.nodes[1].self_cost,
            ProfileCost {
                executions: 2,
                ticks: 10
            }
        );
        assert_eq!(calls.omitted, ProfileCost::default());
        assert_eq!(view.total.ticks, 22);
        assert_eq!(calls.folded(6), "$000100 12\n$000100;$000200 10\n");
    }

    #[test]
    fn md_profiler_call_tree_is_bounded_and_keeps_the_total() {
        let symbols = Symbols::default();
        let mut cpu = CpuLog::default();
        for index in 0..MAX_PROFILE_CALL_NODES + 3 {
            let pc = u32::try_from(index).unwrap() * 2;
            cpu.begin_instruction(Cpu::M68k, mapped(1, pc));
            cpu.boundary(Cpu::M68k, &symbols, ordinary(3), Targets::Md(0));
            // Give each otherwise unlabeled test address a new root.
            cpu.forget_context();
        }
        assert_eq!(cpu.paths.len(), MAX_PROFILE_CALL_NODES);
        assert_eq!(
            cpu.omitted_paths,
            ProfileCost {
                executions: 3,
                ticks: 6
            }
        );
        let calls = cpu.view(Cpu::M68k, &symbols).calls;
        let kept: u64 = calls.nodes.iter().map(|node| node.self_cost.ticks).sum();
        assert_eq!(kept + calls.omitted.ticks, cpu.total.ticks);
    }
}

#[cfg(test)]
pub(super) mod mapping_tests;
