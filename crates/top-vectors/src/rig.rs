// SPDX-License-Identifier: MPL-2.0
use std::{fmt, num::NonZeroU64};

use top_bus::{CycleKind, CycleReq, Limit, Master, ProbeEvent, Received, Stop};
use top_state::{
    Form, Get, MachineIdentity, MemBlock, Pod, Put, Scratch, StateError, Stateful, Synced, decode,
    describe_instance, encode, scalar_hash, size_bound,
};
use top_time::{Ratio, Time};

use crate::test_bus::{Applied, BusConfig, BusScalars, INPUT_LINES};
use crate::{
    Corpus, Port, Registers, RowKind, Signals, TestBus, Trace, TransactionRow, Tstate, Vector,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitPlan {
    Straight,
    EveryStopPoint(u64),
    Random(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    pub edge: u64,
    pub transaction: Option<usize>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail(Difference),
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pass => f.write_str("PASS"),
            Self::Fail(diff) => {
                write!(f, "FAIL at edge {}", diff.edge)?;
                if let Some(index) = diff.transaction {
                    write!(f, ", transaction {index}")?;
                }
                write!(f, " — {}", diff.detail)
            }
        }
    }
}

/// Sampled lines and the captured reset input for a vector adapter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RigInputs {
    pub lines: [Received; INPUT_LINES],
    pub reset: top_bus::AsyncIn,
}

/// An adapter supplies setup, pin mapping and final introspection. The CPU
/// itself remains generic over `Bus` and knows nothing about the corpus.
pub trait VectorMaster: Master + Stateful<Scalars: Pod>
where
    Self::Config: Clone,
{
    /// The vectors are of a related processor: compare the registers and the
    /// memory at the end, and not the bus trace and the clocks.
    const RESULTS_ONLY: bool = false;
    /// Address bits that reach the memory.
    const ADDRESS_MASK: u32 = u32::MAX;

    /// Builds a fresh master and gives the rig a scalar codec seed.
    ///
    /// # Errors
    /// Rejects unsupported vector setup.
    fn from_vector(vector: &Vector) -> Result<(Self, Self::Scalars), &'static str>
    where
        Self: Sized;

    fn vector_inputs(&self, inputs: &RigInputs) -> Self::Inputs;
    fn registers(&self) -> Registers;
}

pub struct Rig<M: Master + Stateful> {
    pub core: M,
    pub bus: TestBus,
    config: RigConfig<M::Config>,
}

pub struct RigConfig<C> {
    core: C,
    bus: BusConfig,
}

impl<M: Master + Stateful> Rig<M>
where
    M::Config: Clone,
{
    #[must_use]
    pub fn new(core: M, bus: TestBus) -> Self {
        let config = RigConfig {
            core: core.config().clone(),
            bus: bus.config().clone(),
        };
        Self { core, bus, config }
    }
}

#[derive(Clone, Copy)]
pub struct RigScalars<S: Pod> {
    core: S,
    bus: BusScalars,
}

impl<S: Pod> Pod for RigScalars<S> {
    const WIRE_LEN: usize = S::WIRE_LEN + BusScalars::WIRE_LEN;

    fn put<W: Put>(&self, w: &mut W) {
        self.core.put(w);
        self.bus.put(w);
    }

    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.core.get(r)?;
        self.bus.get(r)
    }

    fn describe<W: Put>(w: &mut W) {
        S::describe(w);
        BusScalars::describe(w);
    }
}

impl<M: Master + Stateful<Scalars: Pod>> Stateful for Rig<M> {
    type Scalars = RigScalars<M::Scalars>;
    type Config = RigConfig<M::Config>;
    const CHUNK: [u8; 4] = *b"VRIG";
    const VERSION: u16 = 3;

    fn config(&self) -> &Self::Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Self::Scalars) {
        self.core.save_scalars(&mut out.core);
        self.bus.save_scalars(&mut out.bus);
    }
    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.core.load_scalars(&src.core);
        self.bus.load_scalars(&src.bus);
    }
    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        M::validate(&s.core, &config.core)?;
        TestBus::validate(&s.bus, &config.bus)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.core.blocks(&mut f);
        self.bus.blocks(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.core.blocks_mut(&mut f);
        self.bus.blocks_mut(f);
    }
    fn describe_instances<W: Put>(w: &mut W) {
        w.put(&[0; 4]);
        w.put(&Self::CHUNK);
        Self::VERSION.put(w);
        describe_instance::<M, W>([1, 0, 0, 0], w);
        describe_instance::<TestBus, W>([2, 0, 0, 0], w);
    }
    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Self::Scalars, mut f: F) {
        let core = [1, 0, 0, 0];
        let bus = [2, 0, 0, 0];
        f(core, M::CHUNK, scalar_hash(core, M::CHUNK, &s.core));
        f(
            bus,
            TestBus::CHUNK,
            scalar_hash(bus, TestBus::CHUNK, &s.bus),
        );
    }
}

pub(crate) fn mix(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

fn difference(edge: u64, transaction: Option<usize>, detail: impl Into<String>) -> Difference {
    Difference {
        edge,
        transaction,
        detail: detail.into(),
    }
}

type Checkpoint<M> = (Synced<Rig<M>>, Scratch<Rig<M>>);

fn build<M: VectorMaster>(
    vector: &Vector,
    plan: SplitPlan,
    instance: NonZeroU64,
    cost_ratio: Ratio,
) -> Result<Checkpoint<M>, Difference>
where
    M::Config: Clone,
{
    let (core, seed) = M::from_vector(vector).map_err(|reason| difference(0, None, reason))?;
    let mut bus = TestBus::with_cost_ratio(vector, plan, cost_ratio);
    bus.cut_addresses(M::ADDRESS_MASK);
    let scratch = Scratch::new(RigScalars {
        core: seed,
        bus: bus.state,
    });
    let rig = Rig::new(core, bus);
    let mut fingerprint = [0; 16];
    let (p, q) = cost_ratio.parts();
    let seed = (u64::from(p) << 16) | u64::from(q);
    fingerprint[..8].copy_from_slice(&top_state::xxh64(seed, vector.name.as_bytes()).to_be_bytes());
    fingerprint[8..].copy_from_slice(&top_state::xxh64(0, vector.file.as_bytes()).to_be_bytes());
    let identity = MachineIdentity {
        fingerprint,
        behaviour_epoch: 1,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let machine = Synced::new(rig, instance, &identity)
        .map_err(|error| difference(0, None, format!("rig layout {error:?}")))?;
    Ok((machine, scratch))
}

struct EndState {
    #[cfg(test)]
    decisions: Vec<(u8, u64, bool)>,
    #[cfg(test)]
    offers: Vec<(u8, u64)>,
    effects: Vec<Applied>,
    pins: Vec<Applied>,
    probes: Vec<ProbeEvent>,
    bytes: Vec<u8>,
    edge: u64,
}

fn execute<M: VectorMaster>(
    vector: &Vector,
    plan: SplitPlan,
    cost_ratio: Ratio,
) -> Result<EndState, Difference>
where
    M::Config: Clone,
{
    let (mut machine, mut scratch) = build::<M>(vector, plan, NonZeroU64::MIN, cost_ratio)?;
    let mut bytes = vec![0; size_bound(&machine)];
    let hard_limit = if M::RESULTS_ONLY {
        // An overflowing divide ends early on the MC68000 and never on the
        // SCC68070, which takes up to 169 clocks and the operand time.
        vector.clocks.saturating_mul(4).saturating_add(256)
    } else {
        vector.clocks.saturating_add(1)
    };
    let mut cursor = RunCursor {
        settled: 0,
        stop: Stop::Bound,
        edge: 0,
    };
    let mut turns = 0;
    loop {
        let now = machine.sys.core.now();
        if now >= hard_limit || turns >= hard_limit.saturating_mul(32).saturating_add(64) {
            let rig = &machine.sys;
            let seen = now.min(vector.clocks);
            let trace = if M::RESULTS_ONLY {
                Ok(())
            } else {
                compare_trace(vector, &rig.bus.log.effects, &rig.bus.log.probes, seen)
            };
            let limit = "instruction did not reach a terminal probe within the vector limit";
            return Err(earliest(trace.err(), bus_failure(&rig.bus)).map_or_else(
                || difference(now, None, limit),
                |first| Difference {
                    detail: format!("{} ({limit})", first.detail),
                    ..first
                },
            ));
        }
        let bound = cursor.run(&mut machine.sys, plan, turns, hard_limit);
        if let Some(edge) = machine.sys.bus.stopped {
            machine.sys.bus.advance_inputs(edge);
            validate_end(vector, &machine.sys, edge)?;
            machine.set_cut(Time::md(edge));
            write_image(&machine, &mut bytes, &mut scratch, edge)?;
            return Ok(EndState {
                #[cfg(test)]
                decisions: machine.sys.bus.log.decisions,
                #[cfg(test)]
                offers: machine.sys.bus.log.offers,
                effects: machine.sys.bus.log.effects,
                pins: machine.sys.bus.log.pins,
                probes: machine.sys.bus.log.probes,
                bytes,
                edge,
            });
        }
        if let Some(error) = bus_failure(&machine.sys.bus) {
            return Err(error);
        }
        turns += 1;
        if matches!(plan, SplitPlan::EveryStopPoint(_)) {
            let cut = bound
                .min(machine.sys.core.now().max(cursor.edge))
                .max(machine.cut().edge);
            machine.sys.bus.advance_inputs(cut.saturating_sub(1));
            machine.sys.bus.apply_before(cut);
            machine.set_cut(Time::md(cut));
            write_image(&machine, &mut bytes, &mut scratch, cut)?;
            let instance = NonZeroU64::new(turns + 1).unwrap_or(NonZeroU64::MIN);
            let (mut fresh, mut fresh_scratch) = build::<M>(vector, plan, instance, cost_ratio)?;
            decode(&mut fresh, Form::Positional, &bytes, &mut fresh_scratch)
                .map_err(|error| difference(cut, None, format!("cannot restore rig {error:?}")))?;
            fresh.sys.bus.log = std::mem::take(&mut machine.sys.bus.log);
            machine = fresh;
            scratch = fresh_scratch;
            cursor.settled = cut;
        }
    }
}

/// Transient loop bookkeeping. A restored scheduler takes its cut for
/// the settled limit, while the receiver and decided count live on the bus.
struct RunCursor {
    settled: u64,
    stop: Stop,
    edge: u64,
}

impl RunCursor {
    fn run<M: VectorMaster>(
        &mut self,
        rig: &mut Rig<M>,
        plan: SplitPlan,
        turn: u64,
        hard: u64,
    ) -> u64
    where
        M::Config: Clone,
    {
        let now = rig.core.now();
        let ordinary = match self.stop {
            Stop::Dormant => hard,
            Stop::Blocked => rig.bus.ready_edge(0).unwrap_or(now),
            Stop::Bound => now,
        }
        .max(self.edge);
        let (edge, offered) = loop {
            let input = rig
                .bus
                .next_input()
                .into_iter()
                .chain(rig.bus.next_direct_sample(self.edge))
                .min();
            let offer = reset_offer(&rig.bus, 0, now, self.settled);
            let exit = reset_exit(&rig.bus, 0, now, self.settled, self.stop);
            let edge = [Some(ordinary), input, offer, exit]
                .into_iter()
                .flatten()
                .min()
                .unwrap_or(hard)
                .max(self.edge);
            self.edge = edge;
            rig.bus.advance_inputs(edge);
            rig.bus.ready_through(0, edge);
            let offered =
                edge < ordinary && reset_offer(&rig.bus, 0, now, self.settled) == Some(edge);
            let wake = self.stop == Stop::Dormant
                && now <= edge
                && (input == Some(edge)
                    || offered
                    || reset_exit(&rig.bus, 0, now, self.settled, self.stop) == Some(edge));
            if wake {
                rig.core.skip_to(edge);
            }
            if edge >= ordinary || offered || wake || rig.bus.revocable_pin(0, edge) {
                break (edge, offered);
            }
        };
        let bound = [
            rig.bus.next_input(),
            rig.bus.next_direct_sample(edge),
            rig.bus.ready_edge(0),
        ]
        .into_iter()
        .flatten()
        .fold(next_bound(plan, edge, turn, hard), u64::min);
        rig.bus.apply_before(edge);
        rig.bus.schedule(0, edge, bound);
        #[cfg(test)]
        if offered {
            rig.bus.log.offers.push((0, edge));
        }
        #[cfg(not(test))]
        let _ = offered;
        let snapshot = rig.bus.inputs(edge);
        let inputs = rig.core.vector_inputs(&snapshot);
        let steps = if matches!(plan, SplitPlan::EveryStopPoint(_)) {
            1
        } else {
            u32::MAX
        };
        let decided = rig.bus.reset_decided(0);
        let stop = rig.core.run(
            &mut rig.bus,
            &inputs,
            Limit {
                until: bound,
                steps,
            },
        );
        if settles(stop, rig.core.now(), bound) {
            self.settled = bound;
            // The capture was constant in this run. In a split plan the
            // cut can now retire its settled edges even if an open wait
            // still reports its original grant as the master's phase edge.
            if snapshot.reset.edge_id != decided {
                self.edge = bound;
            }
        }
        self.stop = if snapshot.reset.level != 0 && rig.bus.reset_decided(0) != decided {
            Stop::Dormant
        } else {
            stop
        };
        bound
    }
}

fn settles(stop: Stop, now: u64, bound: u64) -> bool {
    matches!(stop, Stop::Blocked | Stop::Dormant) || (stop == Stop::Bound && now >= bound)
}

fn reset_offer(bus: &TestBus, master: u8, now: u64, settled: u64) -> Option<u64> {
    let input = bus.inputs_for(master, now).reset;
    if input.edge_id == bus.reset_decided(master) {
        return None;
    }
    let edge = bus.align(master, input.since.max(now).max(settled));
    input
        .released
        .is_none_or(|released| edge <= released.max(now))
        .then_some(edge)
}

fn reset_exit(bus: &TestBus, master: u8, now: u64, settled: u64, stop: Stop) -> Option<u64> {
    let input = bus.inputs_for(master, now).reset;
    (stop == Stop::Dormant && input.edge_id != 0 && input.edge_id == bus.reset_decided(master))
        .then_some(input.released)
        .flatten()
        .filter(|&edge| edge >= now || input.level == 0)
        .map(|edge| edge.max(now))
        .filter(|&edge| edge >= settled)
}

fn bus_failure(bus: &TestBus) -> Option<Difference> {
    let (at, detail) = bus.log.fault.as_ref()?;
    let index = bus.log.effects.iter().position(|entry| entry.effect == *at);
    Some(difference(
        index.map_or(*at, |index| bus.log.effects[index].grant),
        index,
        detail.clone(),
    ))
}

fn validate_end<M: VectorMaster>(vector: &Vector, rig: &Rig<M>, edge: u64) -> Result<(), Difference>
where
    M::Config: Clone,
{
    if M::RESULTS_ONLY {
        return bus_failure(&rig.bus).map_or_else(|| compare_result(vector, rig, edge), Err);
    }
    let trace_error = compare_trace(vector, &rig.bus.log.effects, &rig.bus.log.probes, edge).err();
    if let Some(error) = earliest(trace_error, bus_failure(&rig.bus)) {
        return Err(error);
    }
    if edge != vector.clocks {
        return Err(difference(
            edge.min(vector.clocks),
            None,
            format!("clock count expected {}, got {edge}", vector.clocks),
        ));
    }
    compare_result(vector, rig, edge)
}

fn next_bound(plan: SplitPlan, now: u64, turn: u64, hard: u64) -> u64 {
    let next = match plan {
        SplitPlan::Straight => hard,
        SplitPlan::EveryStopPoint(seed) => now.saturating_add(1 + mix(seed ^ turn) % 2),
        SplitPlan::Random(seed) => now.saturating_add(1 + mix(seed ^ turn) % 11),
    };
    next.min(hard)
}

fn earliest(left: Option<Difference>, right: Option<Difference>) -> Option<Difference> {
    match (left, right) {
        (Some(a), Some(b)) => Some(if a.edge <= b.edge { a } else { b }),
        (one, None) | (None, one) => one,
    }
}

fn write_image<M: Master + Stateful<Scalars: Pod>>(
    machine: &Synced<Rig<M>>,
    bytes: &mut [u8],
    scratch: &mut Scratch<Rig<M>>,
    edge: u64,
) -> Result<(), Difference> {
    encode(machine, Form::Positional, bytes, scratch)
        .map_err(|error| difference(edge, None, format!("cannot save rig {error:?}")))
}

fn compare_result<M: VectorMaster>(v: &Vector, rig: &Rig<M>, edge: u64) -> Result<(), Difference>
where
    M::Config: Clone,
{
    let actual = rig.core.registers();
    if actual != v.expected {
        return Err(difference(
            edge,
            None,
            format!("registers expected {:?}, got {actual:?}", v.expected),
        ));
    }
    for (&addr, &value) in &v.final_ram {
        let actual = rig.bus.peek(addr);
        // The 68000 oracle lists RAM as words. A byte written into a word it
        // did not list before gets a zero companion byte in the final list
        // that no access produced (corpus rule `untouched-new-lane`). The
        // transaction comparison already holds every store to its lane.
        let unrecorded_lane = actual.is_none()
            && value == 0
            && v.corpus.exception("untouched-new-lane").is_some()
            && !v.ram.contains_key(&addr)
            && !v.ram.contains_key(&(addr ^ 1))
            && rig.bus.peek(addr ^ 1).is_some();
        if actual != Some(value) && !unrecorded_lane {
            return Err(difference(
                edge,
                None,
                format!("RAM {addr:#x} expected {value:#x}, got {actual:?}"),
            ));
        }
    }
    Ok(())
}

/// Runs the oracle check. Split plans also compare the final rig image and
/// observations against a straight run of the same master.
#[must_use]
pub fn run_vector<M: VectorMaster>(vector: &Vector, plan: SplitPlan) -> Verdict
where
    M::Config: Clone,
{
    let result = execute::<M>(vector, plan, Ratio::IDENTITY).and_then(|actual| {
        if plan == SplitPlan::Straight {
            return Ok(());
        }
        let expected = execute::<M>(vector, SplitPlan::Straight, Ratio::IDENTITY)?;
        compare_split(&expected, &actual)
    });
    result.map_or_else(Verdict::Fail, |()| Verdict::Pass)
}

fn compare_split(expected: &EndState, actual: &EndState) -> Result<(), Difference> {
    let transaction =
        compare_list(&expected.effects, &actual.effects, |row, _| row.grant, true).err();
    let pins = compare_list(&expected.pins, &actual.pins, |row, _| row.effect, false).err();
    let probe = compare_list(
        &expected.probes,
        &actual.probes,
        |event, _| match *event {
            ProbeEvent::Insn { at, .. }
            | ProbeEvent::InsnEnd { at, .. }
            | ProbeEvent::HandlerEntry { at, .. }
            | ProbeEvent::Before { at, .. }
            | ProbeEvent::After { at, .. }
            | ProbeEvent::AfterWithStatus { at, .. }
            | ProbeEvent::Accept { at, .. } => at,
            ProbeEvent::AddressError { attempted, .. } => attempted.request.edge,
        },
        false,
    )
    .err();
    if let Some(error) = earliest(earliest(transaction, pins), probe) {
        return Err(error);
    }
    if expected.bytes != actual.bytes {
        return Err(difference(
            actual.edge,
            None,
            "final positional image differs from the straight run",
        ));
    }
    Ok(())
}

fn compare_list<T: Eq + fmt::Debug>(
    expected: &[T],
    actual: &[T],
    edge: impl Fn(&T, usize) -> u64,
    transaction: bool,
) -> Result<(), Difference> {
    for i in 0..expected.len().max(actual.len()) {
        let left = expected.get(i);
        let right = actual.get(i);
        if left != right {
            let at = left
                .into_iter()
                .chain(right)
                .map(|row| edge(row, i))
                .min()
                .unwrap_or_default();
            return Err(difference(
                at,
                transaction.then_some(i),
                format!("expected {left:?}, got {right:?}"),
            ));
        }
    }
    Ok(())
}

fn compare_trace(
    vector: &Vector,
    effects: &[Applied],
    probes: &[ProbeEvent],
    end: u64,
) -> Result<(), Difference> {
    match &vector.trace {
        Trace::M68000(expected) => {
            // RESET pin transactions remain in the pin log. The oracle
            // reconstructs their clocks as part of the single idle gap.
            let mut observed = Vec::new();
            for (index, tx) in effects.iter().enumerate() {
                let row = md_row(&tx.req, tx.grant, tx.end - tx.grant, tx.data, false)
                    .map_err(|detail| difference(tx.grant, Some(index), detail))?;
                observed.push(row);
            }
            for probe in probes {
                let ProbeEvent::AddressError { attempted, clocks } = probe else {
                    continue;
                };
                let at = attempted.request.edge;
                if vector.corpus.exception("address-error-memory").is_none() {
                    return Err(difference(at, None, "address error without a corpus rule"));
                }
                let row = md_row(attempted, at, u64::from(*clocks), attempted.data, true)
                    .map_err(|detail| difference(at, None, detail))?;
                observed.push(row);
            }
            observed.sort_by_key(|row| row.start);
            let mut actual = Vec::new();
            let mut edge = 0;
            for row in observed {
                if row.start > edge {
                    actual.push(idle(edge, row.start - edge));
                }
                edge = row.start.saturating_add(u64::from(row.clocks));
                actual.push(row);
            }
            if end > edge {
                actual.push(idle(edge, end - edge));
            }
            if vector.corpus.exception("address-error-read-data").is_some() {
                for (want, got) in expected.iter().zip(&mut actual) {
                    if want.kind == RowKind::ReadAddressError && got.kind == want.kind {
                        got.data = want.data;
                    }
                }
            }
            compare_list(expected, &actual, |row, _| row.start, true)
        }
        Trace::Z80 { rows, ports } => {
            let (actual, actual_ports) = z80_trace(effects, end)?;
            let row_error = compare_list(rows, &actual, |_, index| index as u64, false).err();
            let observed: Vec<_> = actual_ports.iter().map(|&(_, port)| port).collect();
            let port_error = compare_list(
                ports,
                &observed,
                |_, index| actual_ports.get(index).map_or(end, |&(at, _)| at),
                true,
            )
            .err();
            earliest(row_error, port_error).map_or(Ok(()), Err)
        }
    }
}

/// The oracle's row for one request: what the pins showed. The address bus
/// has no bit 0, the strobes name the lane, and a byte sits on its lane of
/// the data bus. `TAS` halves appear as the read and the write the oracle
/// records for them.
fn md_row(
    req: &CycleReq,
    start: u64,
    clocks: u64,
    data: u32,
    fault: bool,
) -> Result<TransactionRow, String> {
    let kind = match (req.kind, fault) {
        (CycleKind::Read | CycleKind::Fetch, true) => RowKind::ReadAddressError,
        (CycleKind::Write, true) => RowKind::WriteAddressError,
        (CycleKind::Read | CycleKind::Fetch | CycleKind::RmwRead, false) => RowKind::Read,
        (CycleKind::Write | CycleKind::RmwWrite, false) => RowKind::Write,
        _ => return Err(format!("the oracle has no row for {:?}", req.kind)),
    };
    let (upper, lower) = req.strobes();
    Ok(TransactionRow {
        start,
        clocks: clocks32(clocks),
        kind,
        addr: req.addr & !1,
        data: match (upper, lower) {
            (true, false) => (data & 0xFF) << 8,
            (false, true) => data & 0xFF,
            _ => data & 0xFFFF,
        },
        signals: Signals {
            function_code: req.fc,
            upper,
            lower,
        },
    })
}

fn clocks32(clocks: u64) -> u32 {
    u32::try_from(clocks).unwrap_or(u32::MAX)
}

fn idle(start: u64, clocks: u64) -> TransactionRow {
    TransactionRow {
        start,
        clocks: clocks32(clocks),
        kind: RowKind::Idle,
        addr: 0,
        data: 0,
        signals: Signals::default(),
    }
}

type PinTrace = (Vec<Tstate>, Vec<(u64, Port)>);

fn z80_trace(effects: &[Applied], end: u64) -> Result<PinTrace, Difference> {
    let mut rows = Vec::new();
    let mut ports = Vec::new();
    let mut held = Tstate {
        addr: None,
        data: None,
        pins: 0,
    };
    for (index, tx) in effects.iter().enumerate() {
        while (rows.len() as u64) < tx.grant {
            rows.push(held);
        }
        let addr = u16::try_from(tx.req.addr)
            .map_err(|_| difference(tx.grant, Some(index), "Z80 address exceeds 16 bits"))?;
        let value = tx.data.to_le_bytes()[0];
        let quiet = Tstate {
            addr: Some(addr),
            data: None,
            pins: 0,
        };
        let (template, base) = pin_template(tx, index, quiet, value)?;
        // The M-cycle is its template, then the T-states its micro-program
        // adds, which hold the last address. A wait is neither: the corpus
        // has none, and the rig shows a scripted one as quiet rows before
        // the strobe.
        let extra = u64::from(tx.req.extra_clocks);
        let wait = (tx.end - tx.grant).checked_sub(base as u64 + extra);
        let Some(wait) = wait.filter(|_| tx.grant >= rows.len() as u64 && tx.end <= end) else {
            return Err(difference(
                tx.grant,
                Some(index),
                "Z80 transaction has invalid duration or overlap",
            ));
        };
        for _ in 0..wait {
            rows.push(quiet);
        }
        rows.extend_from_slice(&template[..base]);
        held = Tstate {
            data: None,
            pins: 0,
            ..template[base - 1]
        };
        for _ in 0..extra {
            rows.push(held);
        }
        if matches!(tx.req.kind, CycleKind::IoRead | CycleKind::IoWrite) {
            ports.push((
                tx.grant,
                Port {
                    addr,
                    value,
                    write: tx.req.kind == CycleKind::IoWrite,
                },
            ));
        }
    }
    while (rows.len() as u64) < end {
        rows.push(held);
    }
    Ok((rows, ports))
}

fn pin_template(
    tx: &Applied,
    index: usize,
    quiet: Tstate,
    value: u8,
) -> Result<([Tstate; 4], usize), Difference> {
    let driven = |pins, data| Tstate {
        data,
        pins,
        ..quiet
    };
    let template = match tx.req.kind {
        CycleKind::Fetch => {
            let refresh = tx
                .req
                .refresh
                .filter(|_| Corpus::Z80.exception("refresh-memory").is_some())
                .ok_or_else(|| difference(tx.grant, Some(index), "M1 has no refresh address"))?;
            let refresh = Tstate {
                addr: Some(refresh),
                ..quiet
            };
            (
                [
                    quiet,
                    driven(Tstate::RD | Tstate::MREQ, None),
                    Tstate {
                        data: Some(value),
                        ..refresh
                    },
                    refresh,
                ],
                4,
            )
        }
        CycleKind::Read => (
            [
                quiet,
                driven(Tstate::RD | Tstate::MREQ, None),
                driven(0, Some(value)),
                quiet,
            ],
            3,
        ),
        CycleKind::Write => (
            [
                quiet,
                driven(Tstate::WR | Tstate::MREQ, Some(value)),
                quiet,
                quiet,
            ],
            3,
        ),
        CycleKind::IoRead => (
            [
                quiet,
                quiet,
                driven(Tstate::RD | Tstate::IORQ, None),
                driven(0, Some(value)),
            ],
            4,
        ),
        CycleKind::IoWrite => (
            [
                quiet,
                quiet,
                driven(Tstate::WR | Tstate::IORQ, Some(value)),
                quiet,
            ],
            4,
        ),
        _ => {
            return Err(difference(
                tx.grant,
                Some(index),
                format!("unsupported Z80 cycle {:?}", tx.req.kind),
            ));
        }
    };
    Ok(template)
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{CycleStatus, Size};

    fn applied(req: CycleReq, grant: u64, end: u64, data: u32) -> Applied {
        Applied {
            req,
            grant,
            effect: end,
            end,
            data,
            status: CycleStatus::Ok,
        }
    }

    #[test]
    fn a_68000_row_shows_the_pins_of_a_request() {
        let req = |kind, addr, size| CycleReq {
            kind,
            addr,
            size,
            fc: 5,
            ..CycleReq::default()
        };
        let row = |req, data, fault| md_row(&req, 8, 4, data, fault).unwrap();
        let pins = |upper, lower| Signals {
            function_code: 5,
            upper,
            lower,
        };

        let even = row(req(CycleKind::Read, 0x1000, Size::Byte), 0xAB, false);
        assert_eq!(
            (even.kind, even.addr, even.data, even.signals),
            (RowKind::Read, 0x1000, 0xAB00, pins(true, false))
        );
        let odd = row(req(CycleKind::Write, 0x1001, Size::Byte), 0xAB, false);
        assert_eq!(
            (odd.kind, odd.addr, odd.data, odd.signals),
            (RowKind::Write, 0x1000, 0x00AB, pins(false, true))
        );
        let word = row(req(CycleKind::Fetch, 0x1000, Size::Word), 0x1234, false);
        assert_eq!(
            (word.kind, word.addr, word.data, word.signals),
            (RowKind::Read, 0x1000, 0x1234, pins(true, true))
        );
        let fault = row(req(CycleKind::Write, 0x1001, Size::Word), 0x1234, true);
        assert_eq!(
            (fault.kind, fault.addr, fault.data, fault.signals),
            (RowKind::WriteAddressError, 0x1000, 0x1234, pins(true, true))
        );
        let rmw = row(req(CycleKind::RmwWrite, 0x1001, Size::Byte), 0x80, false);
        assert_eq!((rmw.kind, rmw.data), (RowKind::Write, 0x80));
        assert!(md_row(&req(CycleKind::IoRead, 0, Size::Byte), 0, 4, 0, false).is_err());
    }

    #[test]
    fn extra_t_states_follow_the_template_and_hold_its_last_address() {
        let fetch = CycleReq {
            kind: CycleKind::Fetch,
            addr: 0x1234,
            refresh: Some(0x807F),
            extra_clocks: 2,
            ..CycleReq::default()
        };
        // Seven clocks: one scripted wait, the four of an M1, two added.
        let (rows, ports) = z80_trace(&[applied(fetch, 1, 8, 0x76)], 9).unwrap();
        let row = |addr, data, pins| Tstate {
            addr: Some(addr),
            data,
            pins,
        };
        assert_eq!(
            rows,
            [
                Tstate {
                    addr: None,
                    data: None,
                    pins: 0
                },
                row(0x1234, None, 0),
                row(0x1234, None, 0),
                row(0x1234, None, Tstate::RD | Tstate::MREQ),
                row(0x807F, Some(0x76), 0),
                row(0x807F, None, 0),
                row(0x807F, None, 0),
                row(0x807F, None, 0),
                row(0x807F, None, 0),
            ]
        );
        assert!(ports.is_empty());
        // A cycle shorter than its template plus its extension is refused.
        let error = z80_trace(&[applied(fetch, 1, 6, 0x76)], 9).unwrap_err();
        assert_eq!((error.edge, error.transaction), (1, Some(0)));
    }
    pub(super) const PLANS: [SplitPlan; 3] = [
        SplitPlan::Straight,
        SplitPlan::EveryStopPoint(7),
        SplitPlan::Random(2),
    ];

    fn m68000_case(opcode: u16, next: u16, lookahead: u16) -> Vector {
        let initial = crate::M68000Registers {
            au: 0x1004,
            sr: 0x2000,
            ssp: 0x8000,
            a: [0x3000, 0, 0, 0, 0, 0, 0],
            ird: opcode,
            irc: next,
            ..crate::M68000Registers::default()
        };
        let [high, low] = lookahead.to_be_bytes();
        Vector {
            name: format!("MC68000 {opcode:04x}"),
            file: "synthetic".into(),
            corpus: Corpus::M68000,
            initial: Registers::M68000(initial.clone()),
            expected: Registers::M68000(initial),
            ram: [
                (0x1004, high),
                (0x1005, low),
                (0x1006, 0x4e),
                (0x1007, 0x71),
            ]
            .into(),
            final_ram: std::collections::BTreeMap::new(),
            trace: Trace::M68000(Vec::new()),
            clocks: 132,
            inputs: Vec::new(),
            cycles: Vec::new(),
        }
    }

    fn m68000_to(
        rig: &mut Rig<top_m68000::M68000>,
        inputs: &top_m68000::Inputs,
        until: u64,
        steps: u32,
    ) -> Stop {
        rig.bus.set_bound(until);
        for _ in 0..512 {
            let stop = rig.core.run(&mut rig.bus, inputs, Limit { until, steps });
            assert!(rig.bus.log.fault.is_none(), "{:?}", rig.bus.log.fault);
            if stop == Stop::Dormant || rig.bus.stopped.is_some() || rig.core.now() >= until {
                return stop;
            }
        }
        panic!("MC68000 did not reach edge {until}");
    }

    #[test]
    fn class_b_poll_leaves_the_first_prefetched_opcode_next() {
        use top_m68000::{Inputs, M68000};

        // ADDQ.W #1,(A0); MOVEQ #7,D0; RTS.
        let mut case = m68000_case(0x5250, 0x7007, 0x4e75);
        case.ram.extend([(0x3000, 0), (0x3001, 0)]);
        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            let (mut machine, mut scratch) =
                build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
            machine.sys.bus.stop_at_end = false;
            m68000_to(&mut machine.sys, &Inputs::default(), 12, steps);
            restore_cut(&case, plan, Ratio::IDENTITY, &mut machine, &mut scratch, 12);
            machine.sys.bus.stop_at_end = false;
            machine.sys.bus.break_at_insn = Some(16);
            m68000_to(&mut machine.sys, &Inputs::default(), 17, steps);
            assert_eq!(machine.sys.core.registers().d[0], 7, "{plan:?}");
            let fetches: Vec<_> = machine
                .sys
                .bus
                .log
                .effects
                .iter()
                .filter(|cycle| cycle.req.kind == CycleKind::Fetch)
                .map(|cycle| cycle.req.addr)
                .collect();
            assert_eq!(fetches, [0x1004, 0x1006], "{plan:?}");
        }
    }

    fn reset_case() -> Vector {
        let mut case = m68000_case(0x4e70, 0x4e71, 0x4e75);
        let Registers::M68000(expected) = &mut case.expected else {
            unreachable!()
        };
        expected.au = 0x1006;
        expected.ird = 0x4e71;
        expected.irc = 0x4e75;
        let prefetch = CycleReq {
            kind: CycleKind::Fetch,
            addr: 0x1004,
            size: Size::Word,
            fc: 6,
            ..CycleReq::default()
        };
        case.trace = Trace::M68000(vec![
            idle(0, 128),
            md_row(&prefetch, 128, 4, 0x4e75, false).unwrap(),
        ]);
        case
    }

    #[test]
    fn reset_pins_are_timed_and_project_to_one_oracle_idle() {
        let case = reset_case();
        let expected =
            execute::<top_m68000::M68000>(&case, SplitPlan::Straight, Ratio::IDENTITY).unwrap();
        let edges: Vec<_> = expected
            .pins
            .iter()
            .map(|pin| (pin.grant, pin.effect, pin.end, pin.req.addr, pin.req.data))
            .collect();
        assert_eq!(
            edges,
            [
                (2, 4, 4, top_m68000::RESET_PIN, 1),
                (126, 128, 128, top_m68000::RESET_PIN, 0)
            ]
        );
        assert_eq!(expected.effects.len(), 1);
        for plan in PLANS {
            let actual = execute::<top_m68000::M68000>(&case, plan, Ratio::IDENTITY).unwrap();
            compare_split(&expected, &actual).unwrap();
        }
    }

    #[test]
    fn reset_pulse_survives_a_restore_and_leaves_the_shared_bus_free() {
        use top_m68000::{Inputs, M68000};

        let mut case = reset_case();
        case.cycles.push(crate::CycleScript {
            seq: 99,
            ..crate::CycleScript::default()
        });
        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            let (mut machine, mut scratch) =
                build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
            // Two stops in the pulse. Issue the other master's read before
            // the release is granted. Its occupancy extends across the release.
            m68000_to(&mut machine.sys, &Inputs::default(), 64, steps);
            assert!(machine.sys.bus.reset_pin());
            restore_cut(&case, plan, Ratio::IDENTITY, &mut machine, &mut scratch, 64);
            assert!(machine.sys.bus.reset_pin());
            m68000_to(&mut machine.sys, &Inputs::default(), 124, steps);
            let mut contender = BusContender {
                req: CycleReq {
                    master: 1,
                    seq: 99,
                    addr: 0x1004,
                    size: Size::Word,
                    request: Time::md(124),
                    extra_clocks: 2,
                    ..CycleReq::default()
                },
                grant: None,
            };
            machine.sys.bus.set_bound(131);
            contender.run(
                &mut machine.sys.bus,
                &(),
                Limit {
                    until: 131,
                    steps: 1,
                },
            );
            assert_eq!(contender.grant, Some(124));
            m68000_to(&mut machine.sys, &Inputs::default(), 135, steps);
            let log = &machine.sys.bus.log;
            assert!(!machine.sys.bus.reset_pin());
            assert_eq!((log.pins[1].grant, log.pins[1].effect), (126, 128));
            assert_eq!((log.effects[0].grant, log.effects[0].end), (124, 130));
            assert_eq!(log.effects[1].grant, 130);
        }
    }

    #[test]
    fn reset_input_is_masked_from_pin_commit_to_pin_commit() {
        use top_m68000::{Inputs, M68000};

        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            for released in [false, true] {
                let case = reset_case();
                let (mut machine, mut scratch) =
                    build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
                m68000_to(&mut machine.sys, &Inputs::default(), 64, steps);
                restore_cut(&case, plan, Ratio::IDENTITY, &mut machine, &mut scratch, 64);
                let held = Inputs {
                    reset: top_bus::AsyncIn {
                        level: 1,
                        since: 64,
                        edge_id: 1,
                        released: None,
                    },
                    ..Inputs::default()
                };
                m68000_to(&mut machine.sys, &held, 127, steps);
                assert!(machine.sys.bus.reset_pin());
                let (inputs, until) = if released {
                    machine.sys.bus.drive_reset(0, 63, 1);
                    machine.sys.bus.drive_reset(0, 99, 0);
                    (
                        Inputs {
                            reset: top_bus::AsyncIn {
                                level: 0,
                                released: Some(100),
                                ..held.reset
                            },
                            ..held
                        },
                        133,
                    )
                } else {
                    (held, 129)
                };
                let stop = m68000_to(&mut machine.sys, &inputs, until, steps);
                assert_eq!(stop, if released { Stop::Bound } else { Stop::Dormant });
                assert!(!machine.sys.bus.reset_pin());
                assert_eq!(machine.sys.bus.log.pins[1].effect, 128);
                assert_eq!(machine.sys.bus.log.effects.len(), usize::from(released));
            }
        }
    }

    #[test]
    fn reset_before_pin_effect_cancels_the_assertion() {
        use top_m68000::{Inputs, M68000};

        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            let mut case = reset_case();
            case.inputs.push(crate::InputChange {
                at: 2,
                line: crate::RESET_LINE,
                level: 1,
            });
            let (mut machine, mut scratch) =
                build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
            m68000_to(&mut machine.sys, &Inputs::default(), 3, steps);
            restore_cut(&case, plan, Ratio::IDENTITY, &mut machine, &mut scratch, 3);
            let rig = &mut machine.sys;
            rig.bus.advance_inputs(3);
            let inputs = rig.core.vector_inputs(&rig.bus.inputs(3));
            assert_eq!(m68000_to(rig, &inputs, 5, steps), Stop::Dormant);
            assert_eq!(rig.core.now(), 3);
            assert!(rig.bus.log.pins.is_empty());
            assert!(!rig.bus.reset_pin());
        }
    }

    #[test]
    fn e_clock_origins_are_independent_and_restore_with_each_rig() {
        use top_m68000::{Inputs, M68000};

        let mut case = m68000_case(0x4e71, 0x4e71, 0x4e71);
        case.final_ram.extend([(0x7ffe, 0x10), (0x7fff, 0x02)]);
        let inputs = Inputs {
            ipl: Received {
                level: 4,
                ..Received::default()
            },
            ..Inputs::default()
        };
        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            let mut rigs = [0, 4].map(|origin| {
                let (mut machine, scratch) =
                    build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
                machine.sys.bus.stop_at_end = false;
                machine.sys.bus.set_e_clock_origin(origin);
                (machine, scratch)
            });
            for (machine, _) in &mut rigs {
                m68000_to(&mut machine.sys, &inputs, 14, steps);
            }
            assert_eq!(
                rigs[0].0.sys.core.registers(),
                rigs[1].0.sys.core.registers()
            );
            for ((machine, scratch), end) in rigs.iter_mut().zip([30, 24]) {
                restore_cut(&case, plan, Ratio::IDENTITY, machine, scratch, 14);
                machine.sys.bus.stop_at_end = false;
                m68000_to(&mut machine.sys, &inputs, end + 1, steps);
                let cycle = machine
                    .sys
                    .bus
                    .log
                    .effects
                    .iter()
                    .find(|cycle| cycle.req.kind == CycleKind::Iack)
                    .unwrap();
                assert_eq!((cycle.grant, cycle.end, cycle.data), (14, end, 28));
            }
        }
    }

    #[test]
    fn tas_routing_only_drops_write_back_at_configured_targets() {
        use top_m68000::{Inputs, M68000};

        let mut case = m68000_case(0x4ad0, 0x4e71, 0x4e71);
        case.ram.insert(0x3000, 1);
        for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
            for (route, expected) in [(0x3000, 1), (0x3001, 0x81)] {
                let (mut machine, _) =
                    build::<M68000>(&case, plan, NonZeroU64::MIN, Ratio::IDENTITY).unwrap();
                machine.sys.bus.drop_rmw_write_at(route);
                m68000_to(&mut machine.sys, &Inputs::default(), 5, steps);
                let mut contender = BusContender {
                    req: CycleReq {
                        master: 1,
                        seq: 99,
                        request: Time::md(5),
                        ..CycleReq::default()
                    },
                    grant: None,
                };
                machine.sys.bus.set_bound(6);
                assert_eq!(
                    contender.run(&mut machine.sys.bus, &(), Limit { until: 6, steps: 1 }),
                    Stop::Blocked
                );
                m68000_to(&mut machine.sys, &Inputs::default(), 15, steps);
                let [read, write, fetch] = machine.sys.bus.log.effects.as_slice() else {
                    panic!("expected both halves of the RMW followed by a fetch");
                };
                assert_eq!(
                    (read.req.kind, read.grant, read.end),
                    (CycleKind::RmwRead, 0, 4)
                );
                assert_eq!(
                    (write.req.kind, write.grant, write.end, write.data),
                    (CycleKind::RmwWrite, 6, 10, 0x81)
                );
                assert_eq!((fetch.req.kind, fetch.grant), (CycleKind::Fetch, 10));
                assert_eq!(machine.sys.bus.peek(0x3000), Some(expected));
            }
        }
    }

    fn fetch_case(opcode: u8, duration: usize, clocks: u64, script: crate::CycleScript) -> Vector {
        let quiet = Tstate {
            addr: Some(0),
            data: None,
            pins: 0,
        };
        let mut rows = vec![quiet; duration - 4];
        rows.extend([
            quiet,
            Tstate {
                pins: Tstate::RD | Tstate::MREQ,
                ..quiet
            },
            Tstate {
                data: Some(opcode),
                ..quiet
            },
        ]);
        rows.resize(clocks.try_into().unwrap(), quiet);
        let initial = crate::Z80Registers {
            c: 1,
            ..crate::Z80Registers::default()
        };
        let expected = crate::Z80Registers {
            c: if opcode == 0x03 { 2 } else { 1 },
            pc: 1,
            r: 1,
            ..initial.clone()
        };
        Vector {
            name: "Z80 data-timed opcode".into(),
            file: "synthetic".into(),
            corpus: Corpus::Z80,
            initial: Registers::Z80(initial),
            expected: Registers::Z80(expected),
            ram: [(0, opcode)].into(),
            final_ram: std::collections::BTreeMap::new(),
            trace: Trace::Z80 {
                rows,
                ports: Vec::new(),
            },
            clocks,
            inputs: Vec::new(),
            cycles: vec![script],
        }
    }

    #[test]
    fn early_finish_preserves_the_sample_mark_and_scripted_refusal() {
        use top_bus::{Access, Bus, Finish, SampleAt, Size};

        let mut case = fetch_case(
            0,
            4,
            4,
            crate::CycleScript {
                pending: 1,
                ..crate::CycleScript::default()
            },
        );
        case.ram.insert(0x1000, 0);
        let mut bus = TestBus::new(&case, SplitPlan::Straight);
        let req = CycleReq {
            master: 0,
            seq: 0,
            request: Time::md(0),
            kind: CycleKind::Write,
            addr: 0x1000,
            data: 0xa5,
            size: Size::Byte,
            fc: 0,
            refresh: None,
            extra_clocks: 0,
        };
        bus.set_bound(3);
        let Access::Granted(timing) = bus.cycle(&req) else {
            panic!("sample-first cycle must retain a result");
        };
        assert_eq!(timing.sample, SampleAt::At(2));
        assert_eq!(timing.effect, Some(3));

        let mut before = BusScalars::default();
        let mut after = BusScalars::default();
        bus.save_scalars(&mut before);
        assert_eq!(bus.finish(0, 0), Finish::Pending);
        bus.save_scalars(&mut after);
        assert_eq!(
            scalar_hash([0; 4], *b"TBUS", &before),
            scalar_hash([0; 4], *b"TBUS", &after)
        );
        assert_eq!(bus.peek(0x1000), Some(0));

        bus.set_bound(4);
        assert_eq!(
            bus.finish(0, 0),
            Finish::Pending,
            "the refusal is still due"
        );
        assert!(matches!(bus.finish(0, 0), Finish::Done(_)));
        assert_eq!(bus.peek(0x1000), Some(0xa5));
    }

    #[test]
    fn standalone_rig_delivers_the_t2_capture_while_the_target_waits() {
        let mut case = fetch_case(
            0,
            8,
            8,
            crate::CycleScript {
                wait: 4,
                open: true,
                ..crate::CycleScript::default()
            },
        );
        case.inputs = vec![
            crate::InputChange {
                at: 0,
                line: crate::RESET_LINE,
                level: 1,
            },
            crate::InputChange {
                at: 1,
                line: crate::RESET_LINE,
                level: 0,
            },
        ];
        for plan in PLANS {
            let result = execute::<top_z80::Z80>(&case, plan, Ratio::IDENTITY).unwrap();
            assert_eq!(result.decisions, [(0, 2, false)]);
            assert_eq!(result.offers, [(0, 1), (0, 2)]);
        }
    }

    fn check_split_fetch(case: &Vector, ratio: Ratio, effect: u64, end: u64, busack: bool) {
        use top_bus::InputKind;
        use top_z80::Z80;

        let straight = execute::<Z80>(case, SplitPlan::Straight, ratio).unwrap();
        for plan in PLANS {
            let actual = execute::<Z80>(case, plan, ratio).unwrap();
            compare_split(&straight, &actual).unwrap();
            let [cycle] = actual.effects.as_slice() else {
                panic!("expected exactly one bus effect");
            };
            assert_eq!(
                (cycle.effect, cycle.end, cycle.req.extra_clocks),
                (effect, end, 0)
            );
            assert_eq!(
                actual
                    .probes
                    .iter()
                    .filter(|event| matches!(event, ProbeEvent::Insn { .. }))
                    .count(),
                1
            );
            assert_eq!(
                actual
                    .probes
                    .iter()
                    .filter(|event| matches!(event, ProbeEvent::InsnEnd { .. }))
                    .count(),
                1
            );
            assert_eq!(
                actual.probes.iter().any(|probe| matches!(
                    probe,
                    ProbeEvent::Accept {
                        kind: InputKind::Dormant,
                        ..
                    }
                )),
                busack
            );
        }
    }

    #[test]
    fn data_timed_extension_survives_inline_pending_and_open_results() {
        for (script, moved_sample, effect, end) in [
            (crate::CycleScript::default(), 7, 3, 6),
            (
                crate::CycleScript {
                    pending: 3,
                    ..crate::CycleScript::default()
                },
                7,
                3,
                6,
            ),
            (
                crate::CycleScript {
                    wait: 2,
                    ..crate::CycleScript::default()
                },
                9,
                5,
                8,
            ),
            (
                crate::CycleScript {
                    wait: 2,
                    open: true,
                    ..crate::CycleScript::default()
                },
                9,
                5,
                8,
            ),
            (
                crate::CycleScript {
                    effect_after: Some(4),
                    ..crate::CycleScript::default()
                },
                7,
                4,
                6,
            ),
        ] {
            // INC BC has a 6 T M1. At 3/2 it occupies six clocks,
            // followed by three internal clocks. Only the moved sample
            // can see the one-clock BUSREQ pulse.
            let clocks = end + 3;
            let mut case = fetch_case(0x03, end.try_into().unwrap(), clocks, script);
            case.inputs = vec![
                crate::InputChange {
                    at: moved_sample - 1,
                    line: 1,
                    level: 1,
                },
                crate::InputChange {
                    at: moved_sample,
                    line: 1,
                    level: 0,
                },
            ];
            check_split_fetch(&case, Ratio::new(3, 2).unwrap(), effect, end, true);
        }
    }

    #[test]
    fn two_later_changes_cannot_alter_the_fetch_sample() {
        let mut case = fetch_case(0x00, 12, 12, crate::CycleScript::default());
        // Cost 3/1: effect at 6, sample at 9, occupancy through 12.
        case.inputs = vec![
            crate::InputChange {
                at: 10,
                line: 1,
                level: 1,
            },
            crate::InputChange {
                at: 11,
                line: 1,
                level: 0,
            },
        ];
        check_split_fetch(&case, Ratio::new(3, 1).unwrap(), 6, 12, false);
        // The complementary shape: asserted before the sample and released
        // before `end`. A sample taken at or after the release, the end
        // included, misses the request the edge-9 sample owes.
        case.inputs = vec![
            crate::InputChange {
                at: 8,
                line: 1,
                level: 1,
            },
            crate::InputChange {
                at: 10,
                line: 1,
                level: 0,
            },
        ];
        check_split_fetch(&case, Ratio::new(3, 1).unwrap(), 6, 12, true);
    }

    fn restore_cut<M: VectorMaster>(
        case: &Vector,
        plan: SplitPlan,
        ratio: Ratio,
        machine: &mut Synced<Rig<M>>,
        scratch: &mut Scratch<Rig<M>>,
        edge: u64,
    ) where
        M::Config: Clone,
    {
        machine.set_cut(Time::md(edge));
        let mut bytes = vec![0; size_bound(machine)];
        write_image(machine, &mut bytes, scratch, edge).unwrap();
        let (mut fresh, mut fresh_scratch) =
            build::<M>(case, plan, NonZeroU64::new(2).unwrap(), ratio).unwrap();
        decode(&mut fresh, Form::Positional, &bytes, &mut fresh_scratch).unwrap();
        fresh.sys.bus.log = core::mem::take(&mut machine.sys.bus.log);
        *machine = fresh;
        *scratch = fresh_scratch;
    }

    fn run_fetch_to(rig: &mut Rig<top_z80::Z80>, until: u64, steps: u32) {
        rig.bus.set_bound(until);
        while rig.core.now() < until {
            assert_eq!(
                rig.core.run(
                    &mut rig.bus,
                    &top_z80::Z80Inputs::default(),
                    Limit { until, steps },
                ),
                Stop::Bound
            );
        }
    }

    #[test]
    fn effect_crosses_a_cut_with_occupancy_and_sample_still_owed() {
        use top_z80::Z80;

        for (ratio, effect, sample, end) in [
            (Ratio::IDENTITY, 2, 3, 4),
            (Ratio::new(3, 2).unwrap(), 3, 4, 6),
        ] {
            let case = fetch_case(
                0,
                end.try_into().unwrap(),
                end,
                crate::CycleScript::default(),
            );
            for deferred in [false, true] {
                for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
                    let (mut machine, mut scratch) =
                        build::<Z80>(&case, plan, NonZeroU64::MIN, ratio).unwrap();
                    if deferred {
                        run_fetch_to(&mut machine.sys, effect, steps);
                        assert!(machine.sys.bus.log.effects.is_empty());
                    }
                    run_fetch_to(&mut machine.sys, sample, steps);
                    assert_eq!(machine.sys.core.now(), sample);
                    assert_eq!(machine.sys.core.state().regs.pc, 0);
                    assert_eq!(machine.sys.bus.log.effects[0].effect, effect);
                    assert_eq!(machine.sys.bus.log.effects[0].end, end);
                    assert!(matches!(
                        machine.sys.bus.log.probes.last(),
                        Some(ProbeEvent::After { at, .. } | ProbeEvent::AfterWithStatus { at, .. }) if *at == effect
                    ));
                    restore_cut(&case, plan, ratio, &mut machine, &mut scratch, sample);
                    run_fetch_to(&mut machine.sys, sample + 1, steps);
                    assert_eq!(machine.sys.core.now(), end);
                    assert_eq!(machine.sys.core.state().regs.pc, 1);
                    assert_eq!(machine.sys.bus.log.effects.len(), 1);
                    validate_end(&case, &machine.sys, end).unwrap();
                }
            }
        }
    }
    struct BusContender {
        req: CycleReq,
        grant: Option<u64>,
    }

    impl Master for BusContender {
        type Inputs = ();

        fn now(&self) -> u64 {
            self.req.request.edge
        }

        fn run<B: top_bus::Bus>(&mut self, bus: &mut B, (): &(), limit: Limit) -> Stop {
            use top_bus::Access;

            if limit.steps == 0 || self.now() >= limit.until.min(bus.until()) {
                return Stop::Bound;
            }
            self.grant = match bus.cycle(&self.req) {
                Access::Posted => return Stop::Blocked,
                Access::Granted(timing) => Some(timing.grant),
                Access::Done(cycle) => Some(cycle.grant),
            };
            Stop::Bound
        }

        fn skip_to(&mut self, _: u64) {}
    }

    #[test]
    fn second_master_gets_the_bus_before_the_z80_extension_ends() {
        use top_z80::Z80;

        let ratio = Ratio::new(3, 2).unwrap();
        let mut case = fetch_case(0x03, 6, 9, crate::CycleScript::default());
        case.cycles.push(crate::CycleScript {
            seq: 1,
            ..crate::CycleScript::default()
        });
        for request_edge in [5, 6] {
            for (plan, steps) in PLANS.into_iter().zip([u32::MAX, 1, 2]) {
                let (mut machine, mut scratch) =
                    build::<Z80>(&case, plan, NonZeroU64::MIN, ratio).unwrap();
                run_fetch_to(&mut machine.sys, 4, steps);
                assert_eq!(machine.sys.core.now(), 7);
                assert_eq!(machine.sys.bus.log.effects[0].end, 6);
                let mut contender = BusContender {
                    req: CycleReq {
                        master: 1,
                        seq: 1,
                        request: Time::md(request_edge),
                        ..CycleReq::default()
                    },
                    grant: None,
                };
                machine.sys.bus.set_bound(6);
                assert_eq!(
                    contender.run(&mut machine.sys.bus, &(), Limit { until: 6, steps: 1 }),
                    if request_edge < 6 {
                        Stop::Blocked
                    } else {
                        Stop::Bound
                    }
                );
                if matches!(plan, SplitPlan::EveryStopPoint(_)) {
                    restore_cut(&case, plan, ratio, &mut machine, &mut scratch, 6);
                }
                machine.sys.bus.set_bound(7);
                assert_eq!(
                    contender.run(&mut machine.sys.bus, &(), Limit { until: 7, steps: 1 }),
                    Stop::Bound
                );
                assert_eq!(contender.grant, Some(6));
                assert_eq!(machine.sys.core.state().regs.bc, 1);
                run_fetch_to(&mut machine.sys, 8, steps);
                assert_eq!(machine.sys.core.state().regs.bc, 2);
                assert_eq!(machine.sys.core.now(), 9);
            }
        }
    }

    #[test]
    fn terminal_read_commits_once_in_both_orders_and_through_an_open_grant_sample() {
        use top_z80::Z80;

        let ratio = Ratio::new(3, 2).unwrap();
        let cases = [
            (
                crate::CycleScript {
                    seq: 1,
                    wait: 2,
                    read_to_clear: true,
                    ..crate::CycleScript::default()
                },
                12,
            ),
            (
                crate::CycleScript {
                    seq: 1,
                    wait: 2,
                    effect_after: Some(4),
                    read_to_clear: true,
                    ..crate::CycleScript::default()
                },
                10,
            ),
            (
                crate::CycleScript {
                    seq: 1,
                    wait: 2,
                    open: true,
                    sample_from_grant: Some(1),
                    read_to_clear: true,
                    ..crate::CycleScript::default()
                },
                12,
            ),
        ];
        for (script, effect) in cases {
            // LD B,n. The terminal operand read clears the backing byte.
            // Its completion must use the one retained result.
            let mut case = fetch_case(0x06, 6, 6, crate::CycleScript::default());
            case.expected = Registers::Z80(crate::Z80Registers {
                b: 0x5a,
                c: 1,
                pc: 2,
                r: 1,
                ..crate::Z80Registers::default()
            });
            case.ram.insert(1, 0x5a);
            case.final_ram.insert(1, 0);
            let Trace::Z80 { rows, .. } = &mut case.trace else {
                unreachable!()
            };
            let quiet = Tstate {
                addr: Some(1),
                data: None,
                pins: 0,
            };
            rows.extend([
                quiet,
                quiet,
                quiet,
                quiet,
                Tstate {
                    pins: Tstate::RD | Tstate::MREQ,
                    ..quiet
                },
                Tstate {
                    data: Some(0x5a),
                    ..quiet
                },
            ]);
            case.clocks = 12;
            case.cycles.push(script);
            // Hold the bound below readiness after a grant-anchored sample.
            case.inputs.push(crate::InputChange {
                at: 8,
                line: 4,
                level: 1,
            });
            let straight = execute::<Z80>(&case, SplitPlan::Straight, ratio).unwrap();
            for plan in PLANS {
                let actual = execute::<Z80>(&case, plan, ratio).unwrap();
                compare_split(&straight, &actual).unwrap();
                assert_eq!(actual.effects.len(), 2);
                assert_eq!(actual.effects[1].effect, effect);
            }
        }
    }
}

#[cfg(test)]
#[path = "reset_tests.rs"]
mod reset_tests;
