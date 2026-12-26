// SPDX-License-Identifier: MPL-2.0
//! Processor bus, run loop and composition of the `ColecoVision`.
//!
//! The order of events at one tick, the lengths of the bus cycles and the
//! two interrupt lines are notes 1 to 5 of the crate header.

use core::num::NonZeroU64;

use top_bus::{
    Access, Apply, Bus, Class, CycleKind, CycleReq, CycleStatus, EdgeRule, Event, Filter, Finish,
    Limit, Master, Observer, ProbeEvent, Receiver, Receiving, RecordPhase, Reservation, SampleAt,
    SourceId, Stop, Timing, Transaction, av::FrameSink, observe::StackBoundary,
};
use top_coleco::{
    io::{self, PortWrite},
    timing,
};
use top_core::{
    ArbiterId, Composition, Exec, Execution, MachineOwner, Resource, ResourceTable, Rewind,
    RunOutcome, System, TableKind,
};
use top_state::{Pod, Slot, StateError, Synced, xxh64};
use top_time::{ClockDef, DomainId, DomainTimebase, Epoch, Ratio, Time};
use top_z80::{Z80, Z80Inputs};

use crate::{
    Cartridge, Config, LaunchError,
    board::{Board, CPU, CPU_CONFIG, INT_PULSE_TICKS},
    machine::{Firmware, Machine},
    output::{Batches, BoardSink},
    reset::ResetLine,
    state::Scalars,
};

/// Clocks of an opcode fetch: the processor's four and the board's wait.
pub const FETCH_CLOCKS: u32 = 5;

/// Clocks a sound chip write holds the processor after the byte is taken
/// (U-4001).
pub const SOUND_HOLD_CLOCKS: u32 = 32;

/// Longest bus cycle of this board: a held sound write.
const MAX_CYCLE_CLOCKS: u32 = 4 + SOUND_HOLD_CLOCKS;

const CLOCK: u64 = timing::CPU_TICKS as u64;

/// Room kept after the last cut for every deadline the board can post.
pub(crate) const MAX_CUT: u64 = u64::MAX - 0x40_0000;

const BUS_RESOURCE: u16 = 0;
const NMI_RESOURCE: u16 = 4;
const INT_RESOURCE: u16 = 5;

/// What the data bus floats to when nothing drives it (note 4).
const UNDRIVEN: u8 = 0xff;

static TABLE: ResourceTable =
    ResourceTable::exact::<1, { Resource::Global as usize + 1 }>(|seed| {
        xxh64(seed, b"CLCO Z80A/TMS9928A/SN76489AN, tie revision 1")
    });

// Every time of this machine is in one domain, so the epoch that relates it
// to a compact disc never takes part.
pub(crate) const TIMEBASE: DomainTimebase = DomainTimebase::new(Epoch::NTSC_CD);

/// Both interrupt inputs of the processor.
const INTERRUPT: Receiver = Receiver {
    clock: ClockDef {
        domain: DomainId::Md,
        period: NonZeroU64::new(CLOCK).unwrap(),
        phase: 0,
        cost: Ratio::IDENTITY,
    },
    filter: Filter::Direct,
    edge_rule: EdgeRule::Into(1),
};

/// Which select a bus cycle strobes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
enum Target {
    Memory = 1,
    Port = 2,
    Acknowledge = 3,
}

impl Target {
    const fn of(kind: CycleKind) -> Self {
        match kind {
            CycleKind::IoRead | CycleKind::IoWrite => Self::Port,
            CycleKind::Iack => Self::Acknowledge,
            CycleKind::Read
            | CycleKind::Write
            | CycleKind::Fetch
            | CycleKind::RmwRead
            | CycleKind::RmwWrite
            | CycleKind::Pin => Self::Memory,
        }
    }
}

const fn port(req: &CycleReq) -> u8 {
    req.addr.to_le_bytes()[0]
}

const fn address(req: &CycleReq) -> u16 {
    let [low, high, ..] = req.addr.to_le_bytes();
    u16::from_le_bytes([low, high])
}

/// Edges and charged clocks of one bus cycle (ADR-0045 §4).
fn cycle_timing(req: &CycleReq) -> (Timing, u32) {
    let nominal = u32::from(req.extra_clocks)
        + match req.kind {
            CycleKind::Fetch => FETCH_CLOCKS,
            CycleKind::IoRead | CycleKind::IoWrite => 4,
            CycleKind::Iack => 6,
            _ => 3,
        };
    let held = req.kind == CycleKind::IoWrite && io::decode_write(port(req)) == PortWrite::Sound;
    let clocks = nominal + if held { SOUND_HOLD_CLOCKS } else { 0 };
    // A fetched byte arrives before the last-clock interrupt sample.
    let effect = if matches!(req.kind, CycleKind::Fetch | CycleKind::Iack) {
        nominal - 2
    } else {
        nominal
    };
    let at = |clock: u32| req.request.edge.saturating_add(u64::from(clock) * CLOCK);
    (
        Timing {
            grant: req.request.edge,
            sample: SampleAt::At(at(clocks - 1)),
            effect: Some(at(effect)),
            end: Some(at(clocks)),
        },
        clocks,
    )
}

/// The processor's outstanding cycle and its two interrupt inputs.
#[derive(Clone, Copy, Pod)]
pub(crate) struct Wires {
    #[id(1)]
    transaction: Transaction,
    #[id(2)]
    nmi: Receiving<0>,
    #[id(3)]
    int: Receiving<0>,
}

impl Wires {
    pub(crate) fn cold() -> Self {
        let released = Receiving::new(0, Time::md(0), Filter::Direct);
        Self {
            transaction: Transaction::default(),
            nmi: released,
            int: released,
        }
    }

    /// Whether these wires belong to a machine stopped at an exclusive cut.
    pub(crate) fn validate(
        &self,
        cpu: &top_z80::Z80State,
        reset: &ResetLine,
        cut: u64,
        nmi: bool,
        int: bool,
    ) -> Result<(), StateError> {
        reset.validate(cpu, cut)?;
        let now = Z80::validate_transaction(cpu, &self.transaction, reset.decided())?;
        let due = reset.processor_due(cpu, now);
        let record = &self.transaction;
        let line = |line: &Receiving<0>, level: bool| {
            line.direct_valid(&INTERRUPT, 1)
                && line.changed_at.domain == DomainId::Md
                && line.changed_at.edge <= cut
                && (line.level != 0) == level
        };
        let request = record.req();
        let granted = record.phase() == RecordPhase::Granted
            && record.pending_effect().is_some_and(|at| at >= cut)
            // A cycle the reset cut short still ends on the bus, and the
            // processor cannot leave reset before that.
            && (!record.is_abandoned() || cpu.in_reset() && record.timing().end == Some(now))
            && record.target() == Target::of(request.kind) as u16
            && cycle_timing(request) == (record.timing(), record.charged());
        let furthest = cut.saturating_add(u64::from(MAX_CYCLE_CLOCKS + 32) * CLOCK);
        if record.is_valid()
            && (record.phase() == RecordPhase::Idle || granted)
            && now <= furthest
            && due >= cut
            && line(&self.nmi, nmi)
            && line(&self.int, int)
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Put the present level of an interrupt source on its line.
    fn drive(line: &mut Receiving<0>, level: bool, at: u64) -> bool {
        let level = u8::from(level);
        if line.level == level {
            return false;
        }
        line.drive(&TIMEBASE, &INTERRUPT, level, Time::md(at));
        true
    }
}

struct CpuBus<'a, 'e, X: Exec, O: BoardSink> {
    board: &'a mut Board,
    output: &'a mut O,
    wires: &'a mut Wires,
    reset: &'a mut ResetLine,
    exec: &'a mut Execution<'e, X>,
    at: u64,
}

impl<X: Exec, O: BoardSink> CpuBus<'_, '_, X, O> {
    fn apply_effect(&mut self) {
        let req = *self.wires.transaction.req();
        let at = self.at;
        let [byte, ..] = req.data.to_le_bytes();
        // The run loop has taken the video chip to this tick, and `MAX_CUT`
        // keeps its deadlines representable.
        let ordered = "video chip driven in order";
        let driven = match (Target::of(req.kind), req.kind.is_write()) {
            (Target::Memory, false) => self.board.drive_memory(address(&req)),
            (Target::Memory, true) => {
                self.board.write_memory_at(at, address(&req), byte);
                Some(byte)
            }
            (Target::Port, false) => self
                .board
                .drive_port(at, port(&req), self.output)
                .expect(ordered),
            (Target::Port, true) => {
                self.board
                    .write_port(at, port(&req), byte, self.output)
                    .expect(ordered);
                Some(byte)
            }
            (Target::Acknowledge, _) => None,
        };
        let data = u32::from(driven.unwrap_or(UNDRIVEN));
        let status = if driven.is_some() {
            CycleStatus::Ok
        } else {
            CycleStatus::OpenBus
        };
        self.wires.transaction.mark_sample_taken();
        assert!(self.wires.transaction.apply_effect(data, status));
        if X::OBSERVED {
            self.exec.apply(
                Target::of(req.kind) as u16,
                &Apply {
                    source: SourceId::Master(CPU),
                    class: if req.kind.is_write() {
                        Class::Change
                    } else {
                        Class::Sample
                    },
                    at: Time::md(at),
                    order: CPU,
                    addr: req.addr,
                    written: req.data,
                    sampled: data,
                    status,
                },
            );
            if self.exec.stopping() {
                self.exec.probe(&ProbeEvent::After {
                    master: CPU,
                    addr: req.addr,
                    size: req.size,
                    pc: None,
                    kind: req.kind,
                    data,
                    at,
                });
            }
        }
    }

    fn trace_line(&mut self, resource: u16, level: bool) {
        if X::OBSERVED {
            self.exec.apply(
                resource,
                &Apply {
                    source: SourceId::Device(resource),
                    class: Class::Change,
                    at: Time::md(self.at),
                    order: 0,
                    addr: 0,
                    written: u32::from(level),
                    sampled: 0,
                    status: CycleStatus::Ok,
                },
            );
        }
    }

    fn settle_nmi(&mut self) {
        let level = self.board.nmi_asserted();
        if Wires::drive(&mut self.wires.nmi, level, self.at) {
            self.trace_line(NMI_RESOURCE, level);
        }
    }

    fn settle_int(&mut self) {
        let level = self.board.int_asserted(self.at);
        if Wires::drive(&mut self.wires.int, level, self.at) {
            self.trace_line(INT_RESOURCE, level);
        }
    }

    fn run_cpu(&mut self, cpu: &mut Z80) {
        let inputs = Z80Inputs {
            int: self.wires.int.sample(&TIMEBASE, &INTERRUPT, self.at),
            nmi: self.wires.nmi.sample(&TIMEBASE, &INTERRUPT, self.at),
            reset: self.reset.input(),
            ..Z80Inputs::default()
        };
        let limit = Limit {
            until: self.until(),
            steps: self.exec.steps(),
        };
        let stop = cpu.run(self, &inputs, limit);
        debug_assert!(stop == Stop::Bound || cpu.held_in_reset());
    }
}

impl<X: Exec, O: BoardSink> Bus for CpuBus<'_, '_, X, O> {
    const OBSERVED: bool = X::OBSERVED;
    const COUNT_STEPS: bool = X::COUNTED;
    const STACK_BOUNDARIES: bool = X::OBSERVED && X::Obs::STACK_BOUNDARIES;

    fn stack_boundary(&mut self, boundary: StackBoundary) {
        self.exec
            .observe(|observer| observer.md_stack(CPU, boundary, 0));
    }

    fn cycle(&mut self, req: &CycleReq) -> Access {
        debug_assert_eq!(req.request, Time::md(self.at));
        debug_assert_eq!(self.wires.transaction.phase(), RecordPhase::Idle);
        let (timing, clocks) = cycle_timing(req);
        let mut record = Transaction::posted(*req);
        assert!(record.grant(Target::of(req.kind) as u16, timing, clocks));
        self.wires.transaction = record;
        self.exec.reserve(
            BUS_RESOURCE,
            &Reservation {
                master: CPU,
                seq: req.seq,
                grant: Time::md(timing.grant),
                end: timing.end.map(Time::md),
            },
        );
        self.exec.count(|counters| {
            counters.masters[usize::from(CPU)].cycles += 1;
            counters.masters[usize::from(CPU)].grants += 1;
            counters.buses[ArbiterId::Main as usize].grants += 1;
        });
        Access::Granted(timing)
    }

    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        let record = &mut self.wires.transaction;
        if !record.granted(master, seq) {
            return Finish::Pending;
        }
        let req = *record.req();
        let target = record.target();
        let Some(cycle) = record.retire() else {
            return Finish::Pending;
        };
        if X::OBSERVED {
            self.exec.event(
                CPU,
                &Event::Cycle {
                    seq,
                    target,
                    kind: req.kind,
                    addr: req.addr,
                    data: cycle.data,
                    status: cycle.status,
                    request: req.request.edge,
                    grant: cycle.grant,
                    effect: cycle.effect,
                    end: cycle.end,
                },
            );
        }
        Finish::Done(cycle)
    }

    fn abandon(&mut self, _: u8, at: u64) -> u64 {
        self.reset.accept();
        self.wires.transaction.abandon().unwrap_or(at).max(at)
    }

    fn dismiss(&mut self, _: u8, _: u64) {
        self.reset.accept();
    }

    fn granted(&self, master: u8, seq: u32) -> bool {
        self.wires.transaction.granted(master, seq)
    }

    fn charge(&mut self, nominal: u16) -> u32 {
        u32::from(nominal.max(1))
    }

    fn until(&self) -> u64 {
        self.at + 1
    }

    fn step(&mut self) {
        self.exec
            .count(|counters| counters.masters[usize::from(CPU)].steps += 1);
    }

    fn interrupt_at(&mut self, accepted: Option<u64>) {
        self.exec.set_interrupt_acceptance(CPU, accepted);
    }

    fn committed(&mut self, at: u64) {
        self.exec.note_commit(CPU, at);
    }

    fn boundary_horizon(&self) -> u64 {
        self.exec.target()
    }

    fn retain_boundary(&mut self, _: u8, at: u64, handler_pc: Option<u32>) {
        self.exec.announce_boundary(CPU, at, handler_pc);
    }

    fn probe(&mut self, event: &ProbeEvent) {
        // `apply_effect` reports accesses itself when a rule can stop.
        if X::OBSERVED
            && (!self.exec.stopping()
                || !matches!(
                    event,
                    ProbeEvent::After { .. } | ProbeEvent::AfterWithStatus { .. }
                ))
        {
            self.exec.probe(event);
        }
    }

    fn probe_boundary(&mut self, event: &ProbeEvent, commit: u64) {
        self.exec.probe_committed(event, Some(commit));
    }
}

impl Machine {
    /// Run from the published cut to the exclusive target of the pass.
    /// A stop of the observer brings that target forward on the way.
    pub(crate) fn advance<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        output: &mut impl BoardSink,
    ) {
        let mut bus = CpuBus {
            board: &mut self.board,
            output,
            wires: &mut self.wires,
            reset: &mut self.reset,
            exec,
            at: 0,
        };
        loop {
            let effect = bus.wires.transaction.pending_effect();
            let release = bus.board.int_release().filter(|_| bus.wires.int.level != 0);
            let due = bus.reset.processor_due(self.cpu.state(), self.cpu.now());
            let next = due
                .min(effect.unwrap_or(u64::MAX))
                .min(release.unwrap_or(u64::MAX))
                .min(bus.reset.next())
                .min(self.inputs.next());
            // Video events up to and at the next event, which they precede.
            loop {
                let at = bus.board.video().next_event();
                if at > next || at >= bus.exec.target() {
                    break;
                }
                bus.at = at;
                bus.board
                    .advance_video(at, bus.output)
                    .expect("video chip driven in order");
                bus.settle_nmi();
            }
            if next >= bus.exec.target() {
                break;
            }
            bus.at = next;
            if self.inputs.next() == next {
                self.inputs.apply(bus.board, next);
            }
            if bus.reset.next() == next && bus.reset.apply(next) {
                bus.board.reset_module(next, bus.output);
            }
            if effect == Some(next) {
                bus.apply_effect();
                bus.settle_nmi();
            }
            bus.settle_int();
            if due == next {
                bus.run_cpu(&mut self.cpu);
            }
        }
        // A programming completion at the exclusive cut is still pending.
        if let Some(chip) = &mut bus.board.eeprom {
            chip.advance(bus.exec.target().saturating_sub(1));
        }
        bus.board.advance_sound(bus.exec.target(), bus.output);
    }

    /// The one static table of this board.
    #[must_use]
    pub const fn resource_table() -> &'static ResourceTable {
        &TABLE
    }
}

/// Run to an exclusive target and deliver the output of the interval.
pub(crate) fn run_with_output<X: Exec>(
    system: &mut System<Coleco>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
    output: &mut impl FrameSink,
) -> RunOutcome<<X::Obs as Observer>::Reason>
where
    X::Obs: Rewind,
{
    let from = system.cut();
    if Coleco::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if exec.stopping() {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| recovery.check(system.state()))
    {
        return RunOutcome::StateError(error);
    }
    if from == target {
        return RunOutcome::Reached(from);
    }
    let mut access = system.access(&owner::KEY);
    let mut pass = access.begin_pass();
    let mut run = Execution::new_reference(exec, target, &TABLE);
    let mut batches = Batches::new(output);
    pass.machine_mut().advance(&mut run, &mut batches);
    batches.finish();
    let cut = Time::md(run.stop_at());
    pass.commit(cut);
    RunOutcome::Reached(cut)
}

/// The static `ColecoVision` composition.
pub struct Coleco;

/// Construction failed before the machine reached its first edge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerOnError {
    Launch(LaunchError),
    State(StateError),
}

impl Coleco {
    /// Power a resolved console on at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a missing or wrong-sized firmware image, or a state layout
    /// the kernel cannot represent.
    pub fn power_on(
        config: Config,
        firmware: Option<Firmware>,
        cartridge: Cartridge,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        Self::power_on_with_save(config, firmware, cartridge, None, instance)
    }

    /// Power on with the programmed bytes of the cartridge's serial memory.
    ///
    /// # Errors
    /// As for [`Self::power_on`], also refusing a mismatched save.
    pub fn power_on_with_save(
        config: Config,
        firmware: Option<Firmware>,
        cartridge: Cartridge,
        saved: Option<&[u8]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, PowerOnError> {
        let mut machine =
            Machine::new(config, firmware, cartridge).map_err(PowerOnError::Launch)?;
        if let Some(bytes) = saved {
            machine
                .board
                .import_eeprom(bytes)
                .map_err(|error| PowerOnError::Launch(LaunchError::Cartridge(error)))?;
        }
        let identity = machine.identity();
        let mut synced = Synced::new(machine, instance, &identity).map_err(PowerOnError::State)?;
        synced.set_cut(Time::md(0));
        Ok(System::from_synced(synced))
    }
}

impl Composition for Coleco {
    type Machine = Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Md;

    fn table(_: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(machine: &Machine) -> Scalars {
        machine.scalars()
    }

    fn reference_bounds(_: &Machine, from: Time, target: Time) -> Option<(u64, u64)> {
        (from.domain == DomainId::Md
            && target.domain == DomainId::Md
            && (from.edge..=MAX_CUT).contains(&target.edge))
        .then_some((from.edge, target.edge))
    }

    fn run<X: Exec>(machine: &mut Machine, exec: &mut Execution<'_, X>, _: u64) {
        machine.advance(exec, &mut ());
    }
}

pub(crate) mod owner {
    pub struct Key(());
    pub(crate) const KEY: Key = Key(());
}

impl MachineOwner for Coleco {
    type Key = owner::Key;
}

/// Whether a cut leaves room for every deadline of the board.
pub(crate) const fn valid_cut(cut: Time) -> bool {
    matches!(cut.domain, DomainId::Md) && cut.edge <= MAX_CUT
}

const _: () = {
    assert!(CPU_CONFIG.period.get() == timing::CPU_TICKS);
    // The interrupt pulse outlasts the longest instruction without a held
    // write (23 clocks and four waits), so a level sample always sees it.
    assert!(INT_PULSE_TICKS > 27 * CLOCK);
};
