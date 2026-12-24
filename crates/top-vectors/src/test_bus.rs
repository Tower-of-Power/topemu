// SPDX-License-Identifier: MPL-2.0
use std::collections::{BTreeMap, BTreeSet};

use top_bus::{
    Access, Bus, Cost, CycleKind, CycleReq, CycleStatus, EdgeRule, Filter, Finish, InputKind,
    MasterId, ProbeEvent, Receiver, Receiving, RecordPhase, SampleAt, Size, Timing, Transaction,
};
use top_state::{MemBlock, MemClass, MemId, StateError, Stateful, pod_struct};
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, Ratio, Time, Timebase};

use crate::{Corpus, Port, RigInputs, SplitPlan, Trace, Vector};

const MASTERS: usize = 2;
const BUSES: usize = 2;

pub const INPUT_LINES: usize = 8;
/// Nominal length of a 68000 read or write cycle.
pub(crate) const M68000_CYCLE_CLOCKS: u16 = 4;
/// The standalone rig's active-high asynchronous reset input.
pub const RESET_LINE: u8 = 0;
const CLOCK: ClockDef = ClockDef {
    domain: DomainId::Md,
    period: core::num::NonZeroU64::MIN,
    phase: 0,
    cost: Ratio::IDENTITY,
};
const TIMEBASE: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

#[derive(Clone, Copy, Debug)]
pub struct InputChange {
    pub at: u64,
    /// In a two-master fixture, line `INPUT_LINES` is master 1's reset.
    pub line: u8,
    pub level: u8,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CycleScript {
    pub seq: u32,
    pub posted: u8,
    pub pending: u8,
    pub open: bool,
    /// Target readiness offset in caller clocks for an open wait.
    pub ready_after: Option<u16>,
    pub wait: u16,
    /// Effect offset in caller clocks. Defaults to the kind's table offset.
    pub effect_after: Option<u16>,
    /// Optional sample anchored to the grant, in nominal clocks.
    pub sample_from_grant: Option<u16>,
    pub status: CycleStatus,
    pub read_to_clear: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub req: CycleReq,
    pub grant: u64,
    pub effect: u64,
    pub end: u64,
    pub data: u32,
    pub status: CycleStatus,
}

#[derive(Clone, Copy, Default)]
struct Slot {
    record: Transaction,
    occupancy: [u64; BUSES],
    posted: u8,
    pending: u8,
    reset: Receiving<1>,
    decided: u64,
    cost: Cost,
    reset_pin: bool,
    pin_return: Option<u64>,
    e_origin: u64,
}

pod_struct!(Slot {
    1 => record: Transaction, 2 => occupancy: [u64; BUSES], 3 => posted: u8,
    4 => pending: u8, 5 => reset: Receiving<1>, 6 => decided: u64, 7 => cost: Cost,
    8 => reset_pin: bool, 9 => pin_return: Option<u64>, 10 => e_origin: u64,
});

#[derive(Clone, Copy, Default)]
pub struct BusScalars {
    slots: [Slot; MASTERS],
    input_cursor: u32,
    port_reads: u32,
    receivers: [Receiving<2>; INPUT_LINES],
    rmw_owner: [Option<MasterId>; BUSES],
}

pod_struct!(BusScalars {
    1 => slots: [Slot; MASTERS], 2 => input_cursor: u32, 3 => port_reads: u32,
    4 => receivers: [Receiving<2>; INPUT_LINES], 5 => rmw_owner: [Option<MasterId>; BUSES],
});

#[derive(Clone)]
pub struct BusConfig {
    corpus: Corpus,
    cost_ratio: Ratio,
    second_corpus: Corpus,
    clocks: [ClockDef; MASTERS],
    secondary_script: Option<Vec<CycleScript>>,
    // Bit masks of physical buses used by specially routed addresses.
    routes: BTreeMap<u32, u8>,
    addresses: Vec<u32>,
    port_inputs: Vec<Port>,
    inputs: Vec<InputChange>,
    /// The byte a Z80 interrupt acknowledge reads. Open bus on the Mega
    /// Drive (crates/top-z80/src/lib.rs §15); fixtures set others to exercise IM 0 decode.
    acknowledge: u8,
    drop_rmw_write: BTreeSet<u32>,
    address_mask: u32,
}

#[derive(Default)]
pub(crate) struct Log {
    pub effects: Vec<Applied>,
    pub pins: Vec<Applied>,
    pub probes: Vec<ProbeEvent>,
    pub fault: Option<(u64, String)>,
    #[cfg(test)]
    pub decisions: Vec<(MasterId, u64, bool)>,
    #[cfg(test)]
    pub offers: Vec<(MasterId, u64)>,
    #[cfg(test)]
    cycle_calls: [u64; MASTERS],
    #[cfg(test)]
    grant_queries: [std::cell::Cell<u64>; MASTERS],
}

pub struct TestBus {
    pub(crate) state: BusScalars,
    config: BusConfig,
    values: MemBlock,
    present: MemBlock,
    script: Vec<CycleScript>,
    plan: SplitPlan,
    bound: u64,
    active: MasterId,
    scheduler_edge: Option<u64>,
    #[cfg(test)]
    pub(crate) stage_requests: bool,
    pub(crate) stopped: Option<u64>,
    pub(crate) stop_at_end: bool,
    #[cfg(test)]
    pub(crate) break_at_insn: Option<u64>,
    pub(crate) log: Log,
}

impl TestBus {
    #[must_use]
    pub fn new(vector: &Vector, plan: SplitPlan) -> Self {
        Self::with_cost_ratio(vector, plan, Ratio::IDENTITY)
    }

    pub(crate) fn with_cost_ratio(vector: &Vector, plan: SplitPlan, cost_ratio: Ratio) -> Self {
        let mut keys: BTreeMap<_, _> = vector.final_ram.keys().map(|&addr| (addr, None)).collect();
        keys.extend(vector.ram.iter().map(|(&addr, &value)| (addr, Some(value))));
        let (addresses, initial): (Vec<_>, Vec<_>) = keys.into_iter().unzip();
        let block = |key| {
            MemBlock::new(
                MemId {
                    path: [2, 0, 0, 0],
                    key,
                },
                MemClass::Volatile,
                addresses.len(),
            )
        };
        let mut values = block(1);
        let mut present = block(2);
        for (index, value) in initial.into_iter().enumerate() {
            if let Some(value) = value {
                let stored = values.set(index, value) && present.set(index, 1);
                debug_assert!(stored, "one slot per listed address");
            }
        }
        let port_inputs = match &vector.trace {
            Trace::Z80 { ports, .. } => ports.clone(),
            Trace::M68000(_) => Vec::new(),
        };
        Self {
            state: BusScalars::default(),
            values,
            present,
            script: vector.cycles.clone(),
            plan,
            config: BusConfig {
                corpus: vector.corpus,
                second_corpus: vector.corpus,
                clocks: [CLOCK; MASTERS],
                secondary_script: None,
                routes: BTreeMap::new(),
                cost_ratio,
                addresses,
                port_inputs,
                inputs: vector.inputs.clone(),
                acknowledge: 0xff,
                drop_rmw_write: BTreeSet::new(),
                address_mask: u32::MAX,
            },
            bound: u64::MAX,
            active: 0,
            scheduler_edge: None,
            #[cfg(test)]
            stage_requests: false,
            stopped: None,
            stop_at_end: true,
            #[cfg(test)]
            break_at_insn: None,
            log: Log::default(),
        }
    }

    /// Address bits that the board connects. The rest do not reach the memory.
    pub(crate) fn cut_addresses(&mut self, mask: u32) {
        self.config.address_mask = mask;
    }

    /// Routes a TAS write-back at this byte address to a target that drops it.
    /// The transaction still takes place and retains its full duration.
    pub fn drop_rmw_write_at(&mut self, addr: u32) {
        self.config.drop_rmw_write.insert(addr);
    }

    /// Sets the power-on E-clock origin of this rig's 68000, in clock edges.
    pub fn set_e_clock_origin(&mut self, edge: u64) {
        self.state.slots[0].e_origin = edge;
    }

    /// The routed RESET signal's current asserted state.
    #[must_use]
    pub fn reset_pin(&self) -> bool {
        self.state.slots[0].reset_pin
    }

    /// Sets the byte a Z80 interrupt acknowledge cycle reads.
    pub fn set_acknowledge(&mut self, byte: u8) {
        self.config.acknowledge = byte;
    }

    #[must_use]
    pub fn peek(&self, addr: u32) -> Option<u8> {
        let slot = self.config.addresses.binary_search(&addr).ok()?;
        if self.present.get(slot) == Some(1) {
            self.values.get(slot)
        } else {
            None
        }
    }

    fn store(&mut self, addr: u32, value: u8, at: u64) {
        let stored = self
            .config
            .addresses
            .binary_search(&addr)
            .is_ok_and(|slot| self.values.set(slot, value) && self.present.set(slot, 1));
        if !stored {
            self.fault(at, format!("write to unlisted RAM address {addr:#x}"));
        }
    }

    fn read(&mut self, addr: u32, at: u64) -> u8 {
        self.peek(addr).unwrap_or_else(|| {
            self.fault(at, format!("read from unlisted RAM address {addr:#x}"));
            0
        })
    }

    fn fault(&mut self, at: u64, reason: String) {
        if self.log.fault.is_none() {
            self.log.fault = Some((at, reason));
        }
    }

    pub(crate) fn set_bound(&mut self, bound: u64) {
        self.bound = bound;
    }

    pub(crate) fn next_change(&self) -> Option<u64> {
        self.config
            .inputs
            .get(self.state.input_cursor as usize)
            .map(|change| change.at)
    }

    fn receiver(filter: Filter) -> Receiver {
        Receiver {
            clock: CLOCK,
            filter,
            edge_rule: EdgeRule::Into(1),
        }
    }

    fn reset_receiver(clock: ClockDef) -> Receiver {
        Receiver {
            clock,
            ..Self::receiver(Filter::Stages(1))
        }
    }

    pub(crate) fn align(&self, master: MasterId, edge: u64) -> u64 {
        TIMEBASE.align_up(&self.config.clocks[usize::from(master)], Time::md(edge))
    }

    fn period(&self, master: MasterId) -> u64 {
        self.config.clocks[usize::from(master)].period.get()
    }

    #[cfg(test)]
    pub(crate) fn set_period(&mut self, master: MasterId, period: core::num::NonZeroU32) {
        self.config.clocks[usize::from(master)].period = period.into();
    }

    fn corpus(&self, master: MasterId) -> Corpus {
        if master == 0 {
            self.config.corpus
        } else {
            self.config.second_corpus
        }
    }

    fn route(config: &BusConfig, req: CycleReq) -> impl Iterator<Item = usize> + use<> {
        let mask = if req.kind == CycleKind::Pin {
            0
        } else {
            config.routes.get(&req.addr).copied().unwrap_or(1)
        };
        (0..BUSES).filter(move |&bus| mask & (1 << bus) != 0)
    }

    /// Applies scripted source changes and clock captures through this edge.
    pub fn advance_inputs(&mut self, through: u64) {
        while let Some(change) = self
            .config
            .inputs
            .get(self.state.input_cursor as usize)
            .copied()
        {
            if change.at > through {
                break;
            }
            let line = usize::from(change.line);
            if line % INPUT_LINES == usize::from(RESET_LINE)
                && let Some(slot) = self.state.slots.get_mut(line / INPUT_LINES)
            {
                slot.reset.drive(
                    &TIMEBASE,
                    &Self::reset_receiver(self.config.clocks[line / INPUT_LINES]),
                    u8::from(change.level != 0),
                    Time::md(change.at),
                );
            } else if let Some(receiver) = self.state.receivers.get_mut(line) {
                receiver.drive(
                    &TIMEBASE,
                    &Self::receiver(Filter::Direct),
                    change.level,
                    Time::md(change.at),
                );
            } else {
                self.fault(
                    change.at,
                    format!("unconfigured input line {}", change.line),
                );
            }
            self.state.input_cursor += 1;
        }
        if !self.config.inputs.is_empty() {
            for (slot, clock) in self.state.slots.iter_mut().zip(self.config.clocks) {
                slot.reset
                    .advance(&TIMEBASE, &Self::reset_receiver(clock), Time::md(through));
            }
        }
    }

    pub(crate) fn inputs(&self, at: u64) -> RigInputs {
        self.inputs_for(self.active, at)
    }

    pub(crate) fn inputs_for(&self, master: MasterId, at: u64) -> RigInputs {
        RigInputs {
            lines: std::array::from_fn(|line| {
                self.state.receivers[line].sample(&TIMEBASE, &Self::receiver(Filter::Direct), at)
            }),
            reset: self.state.slots[usize::from(master)]
                .reset
                .async_input(&Self::reset_receiver(
                    self.config.clocks[usize::from(master)],
                )),
        }
    }

    #[cfg(test)]
    pub(crate) fn drive_reset(&mut self, master: MasterId, at: u64, level: u8) {
        let index = usize::from(master);
        let receiver = Self::reset_receiver(self.config.clocks[index]);
        let capture = TIMEBASE.align_after(&receiver.clock, Time::md(at));
        let line = &mut self.state.slots[index].reset;
        line.drive(&TIMEBASE, &receiver, level, Time::md(at));
        line.advance(&TIMEBASE, &receiver, Time::md(capture));
    }

    pub(crate) fn next_input(&self) -> Option<u64> {
        self.next_change()
            .map(|edge| edge.saturating_add(1))
            .into_iter()
            .chain(
                self.state
                    .slots
                    .iter()
                    .zip(self.config.clocks)
                    .filter_map(|(slot, clock)| {
                        slot.reset
                            .next_transition(&TIMEBASE, &Self::reset_receiver(clock))
                    }),
            )
            .min()
    }

    /// Direct samples still see the old value on the source's change edge.
    pub(crate) fn next_direct_sample(&self, after: u64) -> Option<u64> {
        self.state
            .receivers
            .iter()
            .filter(|line| line.prev != line.level)
            .map(|line| line.changed_at.edge.saturating_add(1))
            .filter(|&edge| edge > after)
            .min()
    }

    pub(crate) fn reset_decided(&self, master: MasterId) -> u64 {
        self.state.slots[usize::from(master)].decided
    }

    pub(crate) fn schedule(&mut self, master: MasterId, edge: u64, bound: u64) {
        self.active = master;
        self.scheduler_edge = Some(edge);
        self.set_bound(bound);
    }

    fn script_for(&self, req: CycleReq) -> CycleScript {
        if req.kind == CycleKind::Pin {
            return CycleScript::default();
        }
        let secondary = self
            .config
            .secondary_script
            .as_deref()
            .filter(|_| req.master != 0);
        let scripts = secondary.unwrap_or(&self.script);
        if let Some(script) = scripts.iter().find(|script| script.seq == req.seq) {
            return *script;
        }
        if secondary.is_some() {
            return CycleScript::default();
        }
        if let SplitPlan::EveryStopPoint(seed) = self.plan {
            let roll = crate::rig::mix(seed ^ u64::from(req.seq));
            return CycleScript {
                seq: req.seq,
                posted: (roll & 3) as u8,
                pending: ((roll >> 2) & 3) as u8,
                open: roll & 16 != 0,
                ..CycleScript::default()
            };
        }
        CycleScript::default()
    }

    /// The cycle-kind table of this minimal composition: the nominal
    /// length of each kind, in clocks.
    pub(crate) fn base_clocks(corpus: Corpus, kind: CycleKind) -> u16 {
        match corpus {
            _ if kind == CycleKind::Pin => 0,
            Corpus::M68000 => M68000_CYCLE_CLOCKS,
            Corpus::Z80 => match kind {
                CycleKind::Fetch | CycleKind::IoRead | CycleKind::IoWrite => 4,
                CycleKind::Iack => 6,
                _ => 3,
            },
        }
    }

    #[allow(clippy::cast_possible_truncation)] // E phase is modulo ten.
    fn nominal(&self, req: CycleReq, grant: u64) -> u16 {
        let base = if self.corpus(req.master) == Corpus::M68000 && req.kind == CycleKind::Iack {
            // crates/top-m68000/src/engine.rs §3.1 and §9: free-running divide-by-ten, 9–18 clocks.
            // `placeholder` (U-0085, U-0059): the end is on the first E
            // falling edge at least nine clocks after grant.
            let phase =
                (grant % 10 + 10 - self.state.slots[usize::from(req.master)].e_origin % 10) % 10;
            9 + ((11 - phase) % 10) as u16
        } else {
            Self::base_clocks(self.corpus(req.master), req.kind)
        };
        base.saturating_add(req.extra_clocks)
    }

    fn timing(&self, grant: u64, duration: u32, req: CycleReq, script: CycleScript) -> Timing {
        let nominal = u64::from(self.nominal(req, grant));
        let scale = |offset: u64| (offset * u64::from(duration) / nominal).max(1);
        let wait = u64::from(script.wait);
        let period = self.period(req.master);
        let edge = |clocks: u64| grant.saturating_add(clocks.saturating_mul(period));
        let end = edge(u64::from(duration) + wait);
        if req.kind == CycleKind::Pin {
            // ADR-0007 §2 placeholder: the pin effect is at the end.
            return Timing {
                grant,
                effect: Some(end),
                end: Some(end),
                sample: SampleAt::None,
            };
        }
        let effect_offset = script.effect_after.map_or_else(
            || {
                // `placeholder` (ADR-0007 §3, §16): a data-timed effect two
                // nominal clocks before the unextended end. That is T3 rising
                // of an unstretched 4 T M1, not a measured edge, and it is
                // not established for the 6 T acknowledge.
                let offset = if self.data_timed(req) {
                    nominal - 2
                } else {
                    nominal
                };
                scale(offset) + wait
            },
            u64::from,
        );
        let sample = if let Some(offset) = script.sample_from_grant {
            SampleAt::At(edge(scale(u64::from(offset))))
        } else if self.corpus(req.master) == Corpus::Z80 {
            SampleAt::At(edge(scale(nominal - 1) + wait))
        } else {
            SampleAt::None
        };
        Timing {
            grant,
            effect: Some(edge(effect_offset)),
            end: Some(end),
            sample,
        }
    }

    fn data_timed(&self, req: CycleReq) -> bool {
        self.corpus(req.master) == Corpus::Z80
            && matches!(req.kind, CycleKind::Fetch | CycleKind::Iack)
    }

    fn closed_timing(&self, record: Transaction) -> Timing {
        self.timing(
            record.timing().grant,
            record.charged(),
            *record.req(),
            self.script_for(*record.req()),
        )
    }

    pub(crate) fn ready_edge(&self, master: MasterId) -> Option<u64> {
        let record = self.state.slots[usize::from(master)].record;
        if record.phase() == RecordPhase::Granted && record.timing().end.is_none() {
            let script = self.script_for(*record.req());
            let period = self.period(master);
            if let Some(offset) = script.ready_after {
                Some(
                    record
                        .timing()
                        .grant
                        .saturating_add(u64::from(offset) * period),
                )
            } else {
                self.closed_timing(record)
                    .effect
                    .map(|effect| effect.saturating_sub(period))
            }
        } else {
            None
        }
    }

    pub(crate) fn ready_through(&mut self, master: MasterId, through: u64) {
        if self.ready_edge(master).is_none_or(|edge| edge > through) {
            return;
        }
        let index = usize::from(master);
        let record = self.state.slots[index].record;
        let req = *record.req();
        let timing = self.closed_timing(record);
        if let (Some(effect), Some(end)) = (timing.effect, timing.end) {
            if (!self.data_timed(req) || timing.result_first())
                && self.state.slots[index]
                    .record
                    .resolve_open(effect, end, timing.sample)
            {
                self.set_occupancy(req, end);
            } else {
                self.fault(timing.grant, "invalid open-wait timing".into());
            }
        }
    }

    fn set_occupancy(&mut self, req: CycleReq, end: u64) {
        for bus in Self::route(&self.config, req) {
            self.state.slots[usize::from(req.master)].occupancy[bus] = end;
        }
    }

    fn apply_effect(&mut self, master: usize, at: u64, end: u64) {
        let tx = self.state.slots[master].record;
        let req = *tx.req();
        let script = self.script_for(req);
        let status = script.status;
        let data = if status == CycleStatus::Ok {
            self.access(req, at, script.read_to_clear)
        } else {
            req.data
        };
        if !self.state.slots[master].record.apply_effect(data, status) {
            self.fault(at, "effect applied to a record that was not granted".into());
            return;
        }
        if req.kind == CycleKind::RmwRead && status != CycleStatus::Ok {
            self.release_holds(req.master);
        }
        let applied = Applied {
            req,
            grant: tx.timing().grant,
            effect: at,
            end,
            data,
            status,
        };
        if req.kind == CycleKind::Pin {
            self.log.pins.push(applied);
        } else {
            self.log.effects.push(applied);
        }
    }

    pub(crate) fn apply_before(&mut self, until: u64) {
        let mut effects = std::array::from_fn::<_, MASTERS, _>(|master| {
            let slot = self.state.slots[master];
            let tx = slot.record;
            let timing = tx.timing();
            if tx.phase() == RecordPhase::Granted
                && (tx.is_abandoned() || (timing.result_first() && slot.pending == 0))
                && let (Some(at), Some(end)) = (timing.effect, timing.end)
                && at < until
            {
                (at, master, end)
            } else {
                (u64::MAX, master, 0)
            }
        });
        effects.sort_unstable();
        for (at, master, end) in effects {
            if at != u64::MAX {
                self.apply_effect(master, at, end);
            }
        }
        for (index, slot) in self.state.slots.iter_mut().enumerate() {
            if let Some(at) = slot.pin_return.filter(|&at| at < until) {
                slot.pin_return = None;
                slot.reset_pin = false;
                self.log.pins.push(Applied {
                    req: CycleReq {
                        master: u8::try_from(index).expect("master slot fits in a byte"),
                        kind: CycleKind::Pin,
                        addr: top_m68000::RESET_PIN,
                        request: Time::md(at),
                        ..CycleReq::default()
                    },
                    grant: at,
                    effect: at,
                    end: at,
                    data: 0,
                    status: CycleStatus::Ok,
                });
            }
        }
    }

    fn release_holds(&mut self, master: MasterId) {
        for owner in &mut self.state.rmw_owner {
            if *owner == Some(master) {
                *owner = None;
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn arbitration_edge(&self, master: MasterId) -> Option<u64> {
        let record = self.state.slots[usize::from(master)].record;
        (record.phase() == RecordPhase::Posted)
            .then(|| self.earliest(*record.req()))
            .flatten()
    }

    fn earliest(&self, req: CycleReq) -> Option<u64> {
        let mut grant = req.request.edge;
        for bus in Self::route(&self.config, req) {
            if self.state.rmw_owner[bus].is_some_and(|owner| owner != req.master) {
                return None;
            }
            for slot in &self.state.slots {
                grant = grant.max(slot.occupancy[bus]);
            }
        }
        (grant != u64::MAX).then(|| self.align(req.master, grant))
    }

    fn grant(&mut self, req: &CycleReq, grant: u64) -> Option<Timing> {
        let index = usize::from(req.master);
        let script = self.script_for(*req);
        let mut cost = self.state.slots[index].cost;
        let charged = cost.charge(self.config.cost_ratio, self.nominal(*req, grant));
        let closed = self.timing(grant, charged, *req, script);
        let open = script.open
            && closed
                .effect
                .is_some_and(|effect| effect > grant.saturating_add(self.period(req.master)));
        if open
            && script.ready_after.is_some_and(|offset| {
                offset == 0
                    || closed.effect.is_some_and(|effect| {
                        grant.saturating_add(u64::from(offset) * self.period(req.master)) >= effect
                    })
            })
        {
            self.fault(grant, "open-wait readiness must precede the effect".into());
            return None;
        }
        if self.data_timed(*req)
            && (!closed.result_first() || (open && script.sample_from_grant.is_some()))
        {
            self.fault(
                grant,
                "data-timed effect must be at or before its sample".into(),
            );
            return None;
        }
        let timing = if open {
            Timing {
                grant,
                effect: None,
                end: None,
                sample: if script.sample_from_grant.is_some() || closed.sample == SampleAt::None {
                    closed.sample
                } else {
                    SampleAt::Open
                },
            }
        } else {
            closed
        };
        if !self.state.slots[index].record.grant(0, timing, charged) {
            self.fault(grant, "invalid grant, effect or end edge".into());
            return None;
        }
        self.state.slots[index].cost = cost;
        self.set_occupancy(*req, timing.end.unwrap_or(u64::MAX));
        for bus in Self::route(&self.config, *req) {
            match req.kind {
                CycleKind::RmwRead => self.state.rmw_owner[bus] = Some(req.master),
                CycleKind::RmwWrite => self.state.rmw_owner[bus] = None,
                _ => {}
            }
        }
        Some(timing)
    }

    #[cfg(test)]
    pub(crate) fn arbitrate(&mut self, master: MasterId, at: u64) -> bool {
        let slot = self.state.slots[usize::from(master)];
        if slot.posted != 0
            || self.align(master, at) != at
            || self.arbitration_edge(master).is_none_or(|edge| edge > at)
        {
            return false;
        }
        self.grant(slot.record.req(), at).is_some()
    }

    #[cfg(test)]
    pub(crate) fn clear_call_log(&mut self) {
        self.log.cycle_calls = [0; MASTERS];
        for count in &self.log.grant_queries {
            count.set(0);
        }
    }

    #[cfg(test)]
    pub(crate) fn query_count(&self, master: MasterId) -> u64 {
        self.log.grant_queries[usize::from(master)].get()
    }

    #[cfg(test)]
    pub(crate) fn cycle_count(&self, master: MasterId) -> u64 {
        self.log.cycle_calls[usize::from(master)]
    }

    #[cfg(test)]
    pub(crate) fn record_phase(&self, master: MasterId) -> RecordPhase {
        self.state.slots[usize::from(master)].record.phase()
    }

    #[cfg(test)]
    pub(crate) fn receipt_due(&self, master: MasterId, at: u64) -> bool {
        let slot = self.state.slots[usize::from(master)];
        let record = slot.record;
        let timing = record.timing();
        match record.phase() {
            RecordPhase::Idle => false,
            RecordPhase::Posted => slot.posted != 0,
            RecordPhase::Granted | RecordPhase::Effected => {
                !record.is_abandoned()
                    && (timing.effect.is_some_and(|edge| edge <= at)
                        || matches!(timing.sample, SampleAt::At(edge) if edge <= at))
            }
        }
    }

    pub(crate) fn revocable_pin(&self, master: MasterId, at: u64) -> bool {
        let slot = self.state.slots[usize::from(master)];
        let record = slot.record;
        record.phase() == RecordPhase::Granted
            && record.req().kind == CycleKind::Pin
            && record.req().data != 0
            && slot.decided != slot.reset.edge_id
            && record.timing().effect.is_some_and(|effect| at < effect)
    }

    #[cfg(test)]
    pub(crate) fn script_second_master(&mut self, script: Vec<CycleScript>) {
        self.config.secondary_script = Some(script);
    }

    #[cfg(test)]
    pub(crate) fn second_master(&mut self, corpus: Corpus) {
        self.config.second_corpus = corpus;
        self.config.secondary_script = Some(Vec::new());
    }

    #[cfg(test)]
    pub(crate) fn route_address(&mut self, addr: u32, mask: u8) {
        self.config.routes.insert(addr, mask);
    }

    /// Samples and changes the target. Data is in the contract's form: the
    /// value in the low `size` bytes.
    fn access(&mut self, req: CycleReq, at: u64, clear: bool) -> u32 {
        match req.kind {
            CycleKind::IoRead => {
                let input = self
                    .config
                    .port_inputs
                    .iter()
                    .filter(|port| !port.write)
                    .nth(self.state.port_reads as usize);
                if let Some(input) = input.filter(|port| u32::from(port.addr) == req.addr) {
                    self.state.port_reads += 1;
                    return u32::from(input.value);
                }
                self.fault(at, format!("read from unlisted port {:#x}", req.addr));
                return 0;
            }
            CycleKind::Iack if self.corpus(req.master) == Corpus::Z80 => {
                return u32::from(self.config.acknowledge);
            }
            CycleKind::Iack => return 24 + ((req.addr >> 1) & 7),
            CycleKind::Pin if req.addr == top_m68000::RESET_PIN => {
                self.state.slots[usize::from(req.master)].reset_pin = req.data != 0;
                return req.data;
            }
            CycleKind::Pin => {
                self.fault(at, format!("unrouted pin {}", req.addr));
                return req.data;
            }
            CycleKind::RmwWrite if self.config.drop_rmw_write.contains(&req.addr) => {
                return req.data;
            }
            CycleKind::IoWrite => return req.data,
            CycleKind::Read
            | CycleKind::Write
            | CycleKind::Fetch
            | CycleKind::RmwRead
            | CycleKind::RmwWrite => {}
        }
        let bytes = match (self.corpus(req.master), req.size) {
            (_, Size::Byte) => 1,
            (Corpus::M68000, Size::Word) => 2,
            _ => {
                self.fault(at, format!("unsupported access size {:?}", req.size));
                return 0;
            }
        };
        let mut value = 0;
        for index in 0..bytes {
            let addr = req.addr.wrapping_add(index);
            let shift = 8 * (bytes - 1 - index);
            if req.kind.is_write() {
                self.store(addr, (req.data >> shift).to_le_bytes()[0], at);
            } else {
                value |= u32::from(self.read(addr, at)) << shift;
                if clear {
                    self.store(addr, 0, at);
                }
            }
        }
        if req.kind.is_write() { req.data } else { value }
    }
}

impl Bus for TestBus {
    const OBSERVED: bool = true;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let req = &CycleReq {
            addr: req.addr & self.config.address_mask,
            ..*req
        };
        let at = req.request.edge;
        let index = usize::from(req.master);
        let Some(slot) = self.state.slots.get(index).copied() else {
            self.fault(at, format!("unconfigured master {}", req.master));
            return Access::Posted;
        };
        #[cfg(test)]
        {
            self.log.cycle_calls[index] += 1;
        }
        if slot.record.phase() == RecordPhase::Idle {
            if at >= self.bound || self.stopped.is_some() {
                return Access::Posted;
            }
            if self.corpus(req.master) == Corpus::M68000
                && req.size != Size::Byte
                && req.addr & 1 != 0
            {
                self.fault(at, "CPU-local address error called the bus".into());
                return Access::Posted;
            }
            let script = self.script_for(*req);
            self.state.slots[index].record = Transaction::posted(*req);
            self.state.slots[index].posted = script.posted;
            self.state.slots[index].pending = script.pending;
        } else if slot.record.req() != req {
            self.fault(
                at,
                "cycle reissue changed the request or retry token".into(),
            );
            return Access::Posted;
        }
        if self.state.slots[index].record.phase() != RecordPhase::Posted {
            if self.scheduler_edge.is_none() {
                self.ready_through(req.master, self.bound.saturating_sub(1));
            }
            return Access::Granted(self.state.slots[index].record.timing());
        }
        if self.state.slots[index].posted != 0 {
            self.state.slots[index].posted -= 1;
            return Access::Posted;
        }
        #[cfg(test)]
        if self.stage_requests && req.kind != CycleKind::Pin {
            return Access::Posted;
        }
        let Some(grant) = self
            .earliest(*req)
            .map(|edge| self.align(req.master, edge.max(self.scheduler_edge.unwrap_or(0))))
        else {
            return Access::Posted;
        };
        if grant >= self.bound {
            return Access::Posted;
        }
        let Some(timing) = self.grant(req, grant) else {
            return Access::Posted;
        };
        if self.state.slots[index].pending != 0
            || !timing.result_first()
            || timing.effect.is_none_or(|effect| effect >= self.bound)
        {
            return Access::Granted(timing);
        }
        self.apply_before(self.bound);
        self.state.slots[index]
            .record
            .retire()
            .map_or(Access::Granted(timing), Access::Done)
    }

    fn finish(&mut self, master: MasterId, seq: u32) -> Finish {
        let index = usize::from(master);
        if !self
            .state
            .slots
            .get(index)
            .is_some_and(|slot| !slot.record.is_abandoned() && slot.record.granted(master, seq))
        {
            self.fault(
                self.scheduler_edge.unwrap_or(0),
                "finish without matching grant".into(),
            );
            return Finish::Pending;
        }
        let record = self.state.slots[index].record;
        if record
            .timing()
            .effect
            .is_some_and(|effect| effect >= self.bound)
        {
            return Finish::Pending;
        }
        self.state.slots[index].record.mark_sample_taken();
        if record.timing().end.is_none() {
            if record.timing().sample == SampleAt::Open {
                self.fault(
                    record.timing().grant,
                    "finish before open sample resolved".into(),
                );
            }
            if self.scheduler_edge.is_none() {
                self.ready_through(master, self.bound.saturating_sub(1));
            }
            return Finish::Pending;
        }
        if self.state.slots[index].pending != 0 {
            self.state.slots[index].pending -= 1;
            return Finish::Pending;
        }
        self.apply_before(self.bound);
        self.state.slots[index]
            .record
            .retire()
            .map_or(Finish::Pending, Finish::Done)
    }

    fn abandon(&mut self, master: MasterId, at: u64) -> u64 {
        let index = usize::from(master);
        let record = self.state.slots[index].record;
        if record.phase() == RecordPhase::Granted && record.timing().end.is_none() {
            self.set_occupancy(*record.req(), at);
        }
        let period = self.period(master);
        let slot = &mut self.state.slots[index];
        slot.record.abandon();
        slot.posted = 0;
        slot.pending = 0;
        slot.decided = slot.reset.edge_id;
        let free = at.max(slot.occupancy.into_iter().max().unwrap_or(0));
        if slot.reset_pin {
            slot.pin_return = Some(free.saturating_add(period));
        }
        for (bus, owner) in self.state.rmw_owner.iter_mut().enumerate() {
            if *owner == Some(master) {
                *owner = None;
                slot.occupancy[bus] = free;
            }
        }
        #[cfg(test)]
        self.log.decisions.push((master, at, true));
        free
    }

    fn dismiss(&mut self, master: MasterId, at: u64) {
        let index = usize::from(master);
        let slot = &mut self.state.slots[index];
        let input = slot
            .reset
            .async_input(&Self::reset_receiver(self.config.clocks[index]));
        debug_assert!(input.released.is_some_and(|edge| edge <= at));
        slot.decided = input.edge_id;
        #[cfg(test)]
        self.log.decisions.push((master, at, false));
    }

    fn granted(&self, master: MasterId, seq: u32) -> bool {
        #[cfg(test)]
        if let Some(count) = self.log.grant_queries.get(usize::from(master)) {
            count.set(count.get() + 1);
        }
        self.state
            .slots
            .get(usize::from(master))
            .is_some_and(|slot| slot.record.granted(master, seq))
    }

    fn until(&self) -> u64 {
        self.bound
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        self.state.slots[usize::from(self.active)]
            .cost
            .charge(self.config.cost_ratio, nominal)
    }

    fn probe(&mut self, event: &ProbeEvent) {
        self.log.probes.push(*event);
        let terminal = match *event {
            #[cfg(test)]
            ProbeEvent::Insn { at, .. } if self.break_at_insn == Some(at) => Some(at),
            ProbeEvent::InsnEnd { at, .. }
            | ProbeEvent::Accept {
                at,
                kind: InputKind::Halted,
                ..
            } if self.stop_at_end => Some(at),
            ProbeEvent::AddressError { attempted, .. }
                if attempted.size == Size::Byte
                    || attempted.addr & 1 == 0
                    || !matches!(
                        attempted.kind,
                        CycleKind::Read | CycleKind::Write | CycleKind::Fetch
                    ) =>
            {
                self.fault(
                    attempted.request.edge,
                    "address-error probe for an access that cannot fault".into(),
                );
                None
            }
            _ => None,
        };
        if let Some(at) = terminal {
            self.stopped.get_or_insert(at);
            self.bound = self.bound.min(at);
        }
    }
}

impl Stateful for TestBus {
    type Scalars = BusScalars;
    type Config = BusConfig;
    const CHUNK: [u8; 4] = *b"TBUS";
    const VERSION: u16 = 3;

    fn config(&self) -> &Self::Config {
        &self.config
    }
    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.state = *src;
    }

    fn validate(s: &Self::Scalars, config: &Self::Config) -> Result<(), StateError> {
        for (index, slot) in s.slots.iter().enumerate() {
            let record = slot.record;
            if !record.is_valid()
                || !slot.cost.is_valid(config.cost_ratio)
                || slot.decided > slot.reset.edge_id
                || (slot.pin_return.is_some() && !slot.reset_pin)
                || (record.phase() != RecordPhase::Idle
                    && usize::from(record.req().master) != index)
                || (matches!(record.phase(), RecordPhase::Granted | RecordPhase::Effected)
                    && Self::route(config, *record.req())
                        .any(|bus| slot.occupancy[bus] != record.timing().end.unwrap_or(u64::MAX)))
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if s.input_cursor as usize > config.inputs.len()
            || s.port_reads as usize > config.port_inputs.iter().filter(|port| !port.write).count()
            || s.rmw_owner
                .iter()
                .flatten()
                .any(|&master| usize::from(master) >= MASTERS)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.values);
        f(&self.present);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.values);
        f(&mut self.present);
    }
}
