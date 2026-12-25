// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use top_bus::{
    Access, Apply, AsyncIn, Bus, CycleKind, CycleReq, Event, Finish, Flow, Limit, Observer,
    ProbeEvent, Reservation, SampleAt, Size, Stop, Timing,
};
use top_state::{pod_enum, pod_struct};

use super::{
    decode::{Route, Target},
    scheduler::{DeviceEdges, DeviceView, Devices, InterruptLine, main_free},
    *,
};
use crate::{BusCounters, Composition, Inspect, MasterCounters, RunOutcome};

#[path = "sample_points.rs"]
mod sample_points;
#[path = "mod.rs"]
pub(super) mod support;
use support::{emit, header, sound_boot, write};

const NEVER: u64 = u64::MAX;
const DMA: u8 = 2;
const FLOAT_SOURCE: u32 = 0xb0_0000;
const PARTIAL_SOURCE: u32 = 0xb0_0010;
const THREE_FAST: ResourceTable = ResourceTable {
    touchers: &[7, 3, 3, 3, 3, 0],
    influencers: [6, 5, 3, 0, 0, 0, 0, 0],
    ..FAST
};
const THREE_AUDIT: ResourceTable = ResourceTable {
    global: true,
    audit: true,
    ..THREE_FAST
};
const THREE_EXACT: ResourceTable = ResourceTable {
    touchers: &[7; 6],
    influencers: [7; 8],
    ..EXACT
};
const _: () = assert!(THREE_FAST.closed(3) && THREE_AUDIT.closed(3) && THREE_EXACT.closed(3));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum DmaStep {
    AwaitHold,
    Start,
    Finish,
    Release,
    WaitReset,
    Sample,
    Reload,
    Sampled,
}
pod_enum!(DmaStep: u8 { AwaitHold = 0, Start = 1, Finish = 2, Release = 3, WaitReset = 4, Sample = 5, Reload = 6, Sampled = 7 });

#[derive(Clone, Copy)]
struct DmaState {
    step: DmaStep,
    next: u64,
    period: u64,
    seq: u32,
    decisions: u64,
    word: u32,
    fifo: bool,
    stale_deadline: Option<u64>,
    view_probe: u8,
    observed_view: [u64; 8],
}
pod_struct!(DmaState {
    1 => step: DmaStep, 2 => next: u64, 3 => period: u64, 4 => seq: u32,
    5 => decisions: u64, 6 => word: u32, 7 => fifo: bool, 8 => stale_deadline: Option<u64>,
    9 => view_probe: u8, 10 => observed_view: [u64; 8],

});

struct DmaStub<const BOARD_ONLY: bool = true> {
    state: DmaState,
    source: u32,
    interrupts: [InterruptLine; 2],
}

impl<const BOARD_ONLY: bool> core::ops::Deref for DmaStub<BOARD_ONLY> {
    type Target = DmaState;

    fn deref(&self) -> &DmaState {
        &self.state
    }
}

impl<const BOARD_ONLY: bool> core::ops::DerefMut for DmaStub<BOARD_ONLY> {
    fn deref_mut(&mut self) -> &mut DmaState {
        &mut self.state
    }
}

impl<const BOARD_ONLY: bool> MdExt for DmaStub<BOARD_ONLY> {}
impl<const BOARD_ONLY: bool> DmaStub<BOARD_ONLY> {
    fn fifo_ready(&self, wait: Option<super::scheduler::OpenWait>, master: u8) -> u64 {
        if self.fifo
            && let Some(wait) = wait
            && wait.route.target == Target::VdpData
        {
            let period = Self::RECEIVERS[usize::from(master)].clock.period.get();
            wait.grant + 5 * period + 1 + self.stale_deadline.unwrap_or(0)
        } else {
            NEVER
        }
    }

    fn observed_deadline(&self, view: DeviceView<'_, 3>) -> u64 {
        if self.view_probe == 4 {
            // M24: this query intentionally depends on a closed record.
            return view
                .closed_record(usize::from(MAIN))
                .pending_effect()
                .map_or(NEVER, |edge| edge + 1);
        }
        view.occupancy(Resource::Main)
            .and_then(|occupancy| occupancy.release)
            .map_or(NEVER, |edge| edge.saturating_add(1))
    }

    fn dma_change(&self, free: u64) -> u64 {
        match self.step {
            DmaStep::AwaitHold => self.next.max(free),
            DmaStep::Release => self.next,
            DmaStep::Reload => self.stale_deadline.unwrap_or(self.next),
            DmaStep::Sample => self.next.saturating_add(self.period),
            _ => NEVER,
        }
    }

    fn beat<B: Bus>(&mut self, bus: &mut B) -> Stop {
        let req = CycleReq {
            master: DMA,
            seq: self.seq,
            request: Time::md(self.next),
            kind: CycleKind::Read,
            addr: self.source + 2 * (self.seq % 2),
            data: 0,
            size: Size::Word,
            fc: 0,
            refresh: None,
            extra_clocks: 0,
        };
        match bus.cycle(&req) {
            Access::Granted(timing) => {
                self.next = timing.effect.unwrap();
                self.step = DmaStep::Finish;
                bus.step();
                Stop::Bound
            }
            Access::Posted => Stop::Blocked,
            Access::Done(_) => panic!("the stub's beats are deferred"),
        }
    }
}

impl<const BOARD_ONLY: bool> Devices<3> for DmaStub<BOARD_ONLY> {
    const OWN_MASTER: Option<u8> = Some(DMA);
    const RESET_SOURCE_IS_BOARD_ONLY: bool = BOARD_ONLY;
    const RECEIVERS: [Receiver; 3] = [
        RESETS[0],
        RESETS[1],
        Receiver {
            clock: clock(1),
            ..RESETS[0]
        },
    ];
    fn interrupts(&self) -> &[InterruptLine; 2] {
        &self.interrupts
    }
    fn now(&self, _: usize) -> u64 {
        self.next
    }
    fn skip(&mut self, _: usize, _: u64) {}

    fn run<B: Bus>(&mut self, _: usize, bus: &mut B, reset: AsyncIn, _: Limit) -> Stop {
        if reset.edge_id != self.decisions {
            self.decisions = reset.edge_id;
            if reset.level == 0 {
                bus.dismiss(DMA, self.next);
            } else {
                self.next = bus.abandon(DMA, self.next.max(reset.since));
                self.step = DmaStep::WaitReset;
                return Stop::Dormant;
            }
        }
        match self.step {
            DmaStep::AwaitHold
            | DmaStep::Release
            | DmaStep::Sample
            | DmaStep::Reload
            | DmaStep::Sampled => Stop::Dormant,
            DmaStep::Start => self.beat(bus),
            DmaStep::Finish => {
                let Finish::Done(cycle) = bus.finish(DMA, self.seq) else {
                    return Stop::Blocked;
                };
                self.seq += 1;
                self.word = cycle.data;
                self.next = cycle.end + 13;
                self.step = if self.seq % 2 == 0 {
                    DmaStep::Release
                } else {
                    DmaStep::Start
                };
                bus.step();
                Stop::Bound
            }
            DmaStep::WaitReset => {
                if reset.level == 0 {
                    self.next = self.next.max(reset.released.unwrap());
                    bus.exit_reset(DMA, self.next);
                    self.step = DmaStep::AwaitHold;
                }
                Stop::Dormant
            }
        }
    }

    fn storage_backdoor(&self, route: Route, req: &CycleReq) -> bool {
        self.view_probe == 9 && route.target == Target::WorkRam && req.kind.is_write()
    }

    fn next_change(&self, view: DeviceView<'_, 3>, _: u64, _: bool) -> u64 {
        self.dma_change(view.main_free())
            .min(self.fifo_ready(view.open_wait(usize::from(MAIN)), MAIN))
            .min(self.fifo_ready(view.open_wait(usize::from(SOUND)), SOUND))
            .min(if self.view_probe == 0 {
                NEVER
            } else {
                self.next
            })
    }

    fn semantic_deadline(&self, view: DeviceView<'_, 3>, _: u64) -> u64 {
        if self.view_probe == 15 {
            // Audit-only mutant: the loop still services the FIFO on
            // time, but the semantic declaration hides its ready edge.
            return NEVER;
        }
        let scripted = if self.view_probe != 0 {
            self.next
        } else if matches!(self.step, DmaStep::Sample | DmaStep::Reload) {
            self.dma_change(NEVER)
        } else {
            NEVER
        };
        scripted
            .min(self.fifo_ready(view.open_wait(usize::from(MAIN)), MAIN))
            .min(self.fifo_ready(view.open_wait(usize::from(SOUND)), SOUND))
    }

    fn change<H: top_core::profile::Hooks>(&mut self, _: H, edges: &mut DeviceEdges<'_, 3>) {
        let at = edges.at();
        if self.view_probe == 13 && at == self.next {
            assert!(edges.hold_main(DMA));
            self.next = self.period;
            self.step = DmaStep::Release;
            self.view_probe = 0;
            return;
        }
        if self.view_probe != 0 && at == self.next {
            let view = edges.view();
            for (i, bus) in Resource::MD_BUSES.into_iter().enumerate() {
                let occupancy = view.occupancy(bus).unwrap();
                self.observed_view[i * 2] = occupancy.release.unwrap_or(NEVER);
                self.observed_view[i * 2 + 1] = u64::from(occupancy.owner.unwrap_or(u8::MAX))
                    | u64::from(occupancy.tas_lock) << 8
                    | u64::from(occupancy.hold) << 9;
            }
            let master = if self.view_probe == 11 { SOUND } else { MAIN };
            self.observed_view[4] = view
                .open_wait(usize::from(master))
                .map_or(NEVER, |wait| wait.grant);
            self.observed_view[5] = self.observed_deadline(view);
            self.observed_view[6] = if matches!(self.view_probe, 2 | 3) {
                view.closed_record(usize::from(MAIN)).phase() as u64
            } else {
                0
            };
            let effect = (at + 1).div_ceil(MAIN_CLOCK.period.get()) * MAIN_CLOCK.period.get();
            self.observed_view[7] = u64::from(
                !matches!(self.view_probe, 10 | 11)
                    && edges.ready(MAIN, effect, effect, SampleAt::None, effect),
            );
            if self.view_probe == 5 {
                assert!(edges.foreign_work_word(0xff_0000, None).is_none());
            } else if self.view_probe == 6 {
                assert!(edges.foreign_work_word(0xff_0000, Some(1)).is_none());
            }
            self.view_probe = 0;
            self.next = NEVER;
            return;
        }
        for master in [MAIN, SOUND] {
            if at == self.fifo_ready(edges.open_request(usize::from(master)), master) {
                let period = Self::RECEIVERS[usize::from(master)].clock.period.get();
                let effect = (at + 1).div_ceil(period) * period;
                let (sample, end, main_end) = if master == MAIN {
                    (SampleAt::None, effect, effect)
                } else {
                    (
                        SampleAt::At(effect + period),
                        effect + 2 * period,
                        effect + u64::from(M68000_TICKS),
                    )
                };
                assert!(edges.ready(master, effect, end, sample, main_end));
                assert!(!edges.ready(master, effect, end, sample, main_end));
            }
        }
        if self.step == DmaStep::Reload
            && edges.busreq().changed_at.edge == at
            && edges.busreq().level != 0
        {
            self.next = self.next.min(at + 1);
        }
        if self.step == DmaStep::AwaitHold && at < edges.main_free() {
            // A request cannot take the pins from a beat in progress.
            assert!(!edges.hold_main(DMA));
        }
        if at == self.dma_change(edges.main_free()) {
            match self.step {
                DmaStep::AwaitHold => {
                    assert!(edges.hold_main(DMA));
                    self.next = at + 3;
                    self.step = DmaStep::Start;
                    edges.wake(DMA);
                }
                DmaStep::Release => {
                    assert!(edges.release_main(DMA));
                    self.next = at + self.period;
                    self.step = DmaStep::AwaitHold;
                }
                DmaStep::Sample | DmaStep::Reload => {
                    assert!(at >= self.next);
                    self.next = at;
                    if BOARD_ONLY {
                        self.word = u32::from(edges.busreq().sample(&TIMEBASE, &BUSREQ, at).level);
                    } else {
                        edges.drive_reset_for_test(MAIN);
                    }
                    self.step = DmaStep::Sampled;
                }
                _ => unreachable!(),
            }
        }
    }

    fn response(
        &self,
        route: Route,
        req: &CycleReq,
        grant: u64,
    ) -> Option<(Timing, u32, Option<u64>)> {
        (self.fifo && route.target == Target::VdpData).then_some((
            Timing {
                grant,
                sample: if req.master == SOUND {
                    SampleAt::Open
                } else {
                    SampleAt::None
                },
                effect: None,
                end: None,
            },
            if req.master == SOUND { 6 } else { 4 },
            None,
        ))
    }

    fn sample(
        &mut self,
        _: impl top_core::profile::Hooks,
        _: Route,
        req: &CycleReq,
        _: u64,
    ) -> Option<(u16, u16)> {
        (req.master == DMA && self.source == PARTIAL_SOURCE).then_some((0x12ef, 0xff00))
    }

    fn extra_response(_: &CycleReq, grant: u64) -> Option<(Timing, u32, Option<u64>)> {
        let end = grant + 2;
        Some((
            Timing {
                grant,
                sample: SampleAt::None,
                effect: Some(end),
                end: Some(end),
            },
            2,
            Some(end),
        ))
    }
}

struct Fixture<const BOARD_ONLY: bool = true> {
    md: MdIsland<3>,
    dma: DmaStub<BOARD_ONLY>,
}

#[derive(Clone, Copy)]
struct Image {
    md: board::IslandScalars<3>,
    dma: DmaState,
}
pod_struct!(Image { 1 => md: board::IslandScalars<3>, 2 => dma: DmaState });

impl<const BOARD_ONLY: bool> Stateful for Fixture<BOARD_ONLY> {
    type Config = Board;
    type Scalars = Image;
    const CHUNK: [u8; 4] = *b"TEST";
    const VERSION: u16 = 1;
    fn config(&self) -> &Board {
        self.md.config()
    }
    fn save_scalars(&self, out: &mut Image) {
        self.md.save_scalars(&mut out.md);
        out.dma = self.dma.state;
    }
    fn load_scalars(&mut self, image: &Image) {
        self.md.load_scalars(&image.md);
        self.dma.state = image.dma;
    }
    fn validate(image: &Image, board: &Board) -> Result<(), StateError> {
        MdIsland::validate(&image.md, board)
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, f: F) {
        self.md.blocks(f);
    }
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, f: F) {
        self.md.blocks_mut(f);
    }
}

struct Three<const BOARD_ONLY: bool = true>;
fn seed<const N: usize>(m: &MdIsland<N>) -> board::IslandScalars<N> {
    board::IslandScalars {
        main: M68000::scalar_seed(initial_main(), 0),
        sound: *m.sound.state(),
        board: m.board.state,
    }
}

impl<const BOARD_ONLY: bool> Composition for Three<BOARD_ONLY> {
    type Machine = Fixture<BOARD_ONLY>;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;
    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast => &THREE_FAST,
            TableKind::Exact => &THREE_EXACT,
            TableKind::Audit => &THREE_AUDIT,
        }
    }
    fn scalar_seed(m: &Fixture<BOARD_ONLY>) -> Image {
        Image {
            md: seed(&m.md),
            dma: m.dma.state,
        }
    }
    fn run<X: crate::Exec>(m: &mut Fixture<BOARD_ONLY>, exec: &mut Execution<'_, X>, from: u64) {
        if m.dma.view_probe == 12 {
            let next = scheduler::Runtime::new(&mut m.md, &mut m.dma, exec, from)
                .inspected_sound_horizon();
            m.dma.next = next;
            return;
        }
        if m.dma.view_probe == 18 {
            let word = m.dma.word;
            scheduler::Runtime::new(&mut m.md, &mut m.dma, exec, from).inspect_start_promise(
                word & 1 != 0,
                word & 2 != 0,
                word & 4 != 0,
            );
            return;
        }
        m.md.run(&mut m.dma, exec, from);
    }
}

fn fixture_identity() -> MachineIdentity<'static> {
    MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 2,
        tables: 1,
        continuations: &[],
        host_event_capacity: board::HOST_CAPACITY,
    }
}

fn three(rom: &[u8], id: u64, reverse: bool, start: u64, period: u64, fifo: bool) -> System<Three> {
    three_with_device(rom, id, reverse, start, period, fifo)
}

fn three_with_device<const BOARD_ONLY: bool>(
    rom: &[u8],
    id: u64,
    reverse: bool,
    start: u64,
    period: u64,
    fifo: bool,
) -> System<Three<BOARD_ONLY>> {
    let board = Board {
        reverse_priority: reverse,
        ..Board::EARLY_NTSC
    };
    let mut md = MdIsland {
        scheduling: scheduler::Scheduling::default(),
        main: M68000::power_on(MAIN_CONFIG, initial_main(), 0),
        sound: Z80::power_on(SOUND_CONFIG, 0),
        board: BoardState::new(
            board,
            rom.into(),
            Box::new([]),
            &DmaStub::<BOARD_ONLY>::RECEIVERS,
        ),
    };
    md.board.state.mode[2] = scheduler::Mode::Dormant;
    let dma = DmaStub {
        state: DmaState {
            step: DmaStep::AwaitHold,
            next: start,
            period,
            seq: 0,
            decisions: 0,
            word: 0,
            fifo,
            stale_deadline: None,
            view_probe: 0,
            observed_view: [0; 8],
        },
        source: 0x24,
        interrupts: [InterruptLine::LOW; 2],
    };
    System::new(
        Synced::new(
            Fixture { md, dma },
            NonZeroU64::new(id).unwrap(),
            &fixture_identity(),
        )
        .unwrap(),
    )
}

#[derive(Debug, Default, Eq, PartialEq, Clone)]
struct Trace {
    events: [Vec<Event>; 3],
    apply: [Vec<Apply>; 6],
    bus: [Vec<Reservation>; 2],
    storage: Vec<(u16, Apply)>,
}

impl top_core::Rewind for Trace {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for Trace {
    type Reason = ();
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        self.events[usize::from(master)].push(*event);
    }
    fn apply(&mut self, resource: u16, event: &Apply) {
        if let Some(stream) = self.apply.get_mut(usize::from(resource)) {
            stream.push(*event);
        } else {
            self.storage.push((resource, *event));
        }
    }
    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        self.bus[usize::from(resource)].push(*reservation);
    }
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn inspected<C: Composition>(md: &mut System<C>, inspect: &mut Inspect<Trace>, at: u64) {
    assert_eq!(
        md.run_until(inspect, Time::md(at), &mut md.slot()),
        RunOutcome::Reached(Time::md(at))
    );
}

fn fetch_span(trace: &Trace, address: u32) -> (u64, u64, u64) {
    trace.events[0]
        .iter()
        .find_map(|event| match *event {
            Event::Cycle {
                addr,
                kind: CycleKind::Fetch,
                grant,
                effect,
                end,
                ..
            } if addr == address => Some((grant, effect, end)),
            _ => None,
        })
        .unwrap()
}

fn residue_fixture(rom: &[u8], id: u64, reverse: bool, start: u64, source: u32) -> System<Three> {
    let mut machine = three(rom, id, reverse, start, 97, false);
    machine.machine.sys.dma.source = source;
    machine
}

fn residue_rom() -> Vec<u8> {
    let mut rom = header();
    // MOVEQ #n,D0, with a different prefetched word each time, then loop.
    emit(&mut rom, &(0..32).map(|n| 0x7000 | n).collect::<Vec<_>>());
    emit(&mut rom, &[0x60be, 0x4e71]);
    rom
}

// ADR-0008 test 21a. The DMA source floats, so every beat exposes the
// preceding 68000 fetch's residue, including requests inside a fetch.
#[test]
fn shared_residue_dma_sweep() {
    let rom = residue_rom();
    let mut distinct = alloc::collections::BTreeSet::new();
    for reverse in [false, true] {
        let (grant, _, end) = {
            let mut md = residue_fixture(&rom, 1, reverse, NEVER, FLOAT_SOURCE);
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            inspected(&mut md, &mut trace, 2_000);
            fetch_span(&trace.obs, 0x100)
        };
        for start in grant..=end + 1 {
            let run = |table| {
                let mut md = residue_fixture(&rom, 1, reverse, start, FLOAT_SOURCE);
                let mut trace = Inspect::trace(Trace::default(), table);
                inspected(&mut md, &mut trace, 9_000);
                let (mut scratch, mut cache) = md.hash_tools();
                let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
                (trace, hash)
            };
            let (exact, hash) = run(TableKind::Exact);
            let (fast, fast_hash) = run(TableKind::Fast);
            let (audit, audit_hash) = run(TableKind::Audit);
            compare(&exact.obs, &fast.obs);
            compare(&exact.obs, &audit.obs);
            assert_eq!((fast_hash, audit_hash), (hash, hash));
            assert_dma_ownership(&fast.obs);
            assert!(fast.counters.masters[0].lookahead > 0);
            let non_fetches = fast.obs.events[0]
                .iter()
                .filter(
                    |event| matches!(event, Event::Cycle { kind, .. } if *kind != CycleKind::Fetch),
                )
                .count() as u64;
            assert!(fast.counters.masters[0].inline_completions > non_fetches);
            for beat in &fast.obs.events[2] {
                if let Event::Cycle {
                    data,
                    effect,
                    status,
                    ..
                } = *beat
                {
                    assert_eq!(status, top_bus::CycleStatus::OpenBus);
                    assert!(audit.obs.storage.iter().any(|(id, access)| *id
                        == crate::Storage::Residue as u16
                        && access.source == top_bus::SourceId::Master(DMA)
                        && access.class == top_bus::Class::Sample
                        && access.sampled == data
                        && access.at.edge == effect));
                    distinct.insert(data);
                }
            }
        }
    }
    assert!(distinct.len() > 8, "{distinct:?}");
}

#[test]
fn partial_dma_reads_audit_the_residue_even_when_the_lane_matches() {
    for (word, expected, missing) in [(0xa53c, 0x123c, false), (0xa5ef, 0x12ef, true)] {
        let mut rom = header();
        emit(&mut rom, &[0x303c, word, 0x60fe, 0x4e71]);
        let mut discovery = residue_fixture(&rom, 1, false, NEVER, PARTIAL_SOURCE);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut discovery, &mut trace, 2_000);
        let (grant, _, _) = fetch_span(&trace.obs, 0x102);
        let start = grant + 1;

        let mut reference = residue_fixture(&rom, 1, false, start, PARTIAL_SOURCE);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut reference, &mut trace, 2_000);
        let Event::Cycle {
            effect,
            data,
            status,
            ..
        } = trace.obs.events[2][0]
        else {
            panic!("expected a source beat");
        };
        assert_eq!((data, status), (expected, top_bus::CycleStatus::Ok));

        let mut md = residue_fixture(&rom, 1, false, start, PARTIAL_SOURCE);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        inspected(&mut md, &mut audit, effect);
        if missing {
            md.machine.sys.md.board.state.reservations[0] =
                scheduler::Arbiter::reserved_for_test(DMA, effect - 1);
            assert_eq!(
                md.run_until(&mut audit, Time::md(effect + 1), &mut md.slot()),
                RunOutcome::AuditError(crate::AuditError {
                    storage: crate::Storage::Residue.into(),
                    master: DMA,
                    at: Time::md(effect),
                    missing: crate::AuditDeclaration::Witness(Resource::Main as u8),
                }),
            );
        } else {
            inspected(&mut md, &mut audit, effect + 1);
            assert!(audit.obs.storage.iter().any(|(id, access)| *id
                == crate::Storage::Residue as u16
                && access.source == top_bus::SourceId::Master(DMA)
                && access.class == top_bus::Class::Sample
                && access.at.edge == effect
                && access.sampled == expected));
        }
    }
}

// ADR-0008 test 21b. Compare the canonical image at every fetch cut and
// replay the outstanding source beat from images written in both modes.
#[test]
fn shared_residue_fetch_images_and_restore() {
    let rom = residue_rom();
    for reverse in [false, true] {
        let mut reference = residue_fixture(&rom, 1, reverse, NEVER, FLOAT_SOURCE);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut reference, &mut trace, 2_000);
        let (grant, effect, end) = fetch_span(&trace.obs, 0x100);
        let create = |id| residue_fixture(&rom, id, reverse, grant + 1, FLOAT_SOURCE);
        let mut reference = create(1);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let target = end + 500;
        inspected(&mut reference, &mut trace, target);
        let Event::Cycle {
            effect: first_source,
            ..
        } = trace.obs.events[2][0]
        else {
            panic!("expected a source beat");
        };
        assert!(effect + 1 < first_source);
        let (mut scratch, mut cache) = reference.hash_tools();
        let final_hash = reference.state_hash(&mut scratch, &mut cache).unwrap();
        let mut bytes = alloc::vec![0; top_state::size_bound(&reference.machine)];
        let mut expected = bytes.clone();
        let mut slot = reference.slot();
        for cut in grant..=end.max(effect + 1) + 1 {
            let mut exact = create(2);
            inspected(
                &mut exact,
                &mut Inspect::trace(Trace::default(), TableKind::Exact),
                cut,
            );
            top_state::encode(
                &exact.machine,
                top_state::Form::Positional,
                &mut expected,
                &mut scratch,
            )
            .unwrap();
            let cut_hash = exact.state_hash(&mut scratch, &mut cache).unwrap();
            for steps in [1, u32::MAX] {
                let mut fast = create(3);
                let mut inspect = Inspect::trace(Trace::default(), TableKind::Fast);
                inspect.steps = core::num::NonZeroU32::new(steps).unwrap();
                inspected(&mut fast, &mut inspect, cut);
                if cut == effect + 1 && steps == u32::MAX {
                    assert!(inspect.counters.masters[0].lookahead > 0);
                }
                top_state::encode(
                    &fast.machine,
                    top_state::Form::Positional,
                    &mut bytes,
                    &mut scratch,
                )
                .unwrap();
                assert!(expected == bytes, "image at {cut} with step budget {steps}");
                assert_eq!(fast.state_hash(&mut scratch, &mut cache).unwrap(), cut_hash);

                for (writer, mode) in [(&mut exact, TableKind::Fast), (&mut fast, TableKind::Exact)]
                {
                    writer.save(&mut slot).unwrap();
                    let mut reader = create(4);
                    reader.load(&mut slot).unwrap();
                    let mut resumed = Inspect::trace(Trace::default(), mode);
                    inspected(&mut reader, &mut resumed, target);
                    assert_eq!(resumed.obs.events[2], trace.obs.events[2]);
                    assert_eq!(
                        reader.state_hash(&mut scratch, &mut cache).unwrap(),
                        final_hash
                    );
                }
            }
        }
    }
}

fn first_difference<'a, T: Eq>(
    a: &'a [T],
    b: &'a [T],
) -> Option<(usize, Option<&'a T>, Option<&'a T>)> {
    (0..a.len().max(b.len())).find_map(|i| {
        let (a, b) = (a.get(i), b.get(i));
        (a != b).then_some((i, a, b))
    })
}

fn compare(a: &Trace, b: &Trace) {
    for (id, (a, b)) in a.events.iter().zip(&b.events).enumerate() {
        assert!(
            a == b,
            "master {id}, first difference {:?}",
            first_difference(a, b)
        );
    }
    for (id, (a, b)) in a.apply.iter().zip(&b.apply).enumerate() {
        assert!(
            a == b,
            "resource {id}, first difference {:?}",
            first_difference(a, b)
        );
    }
    for (id, (a, b)) in a.bus.iter().zip(&b.bus).enumerate() {
        assert!(
            a == b,
            "bus {id}, first difference {:?}",
            first_difference(a, b)
        );
    }
}

#[derive(Default)]
struct PathPlay(core::cell::Cell<[u64; 11]>);

impl crate::Exec for PathPlay {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = crate::Silent;
    const STEPPED: bool = false;

    fn observer(&mut self) -> Option<&mut Self::Obs> {
        None
    }

    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }

    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }

    fn stopping(&self) -> bool {
        false
    }

    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }

    fn path_hit(&self, path: crate::exec::SchedulerPath) {
        let mut hits = self.0.get();
        let index = if matches!(path, crate::exec::SchedulerPath::EarlyEffect) {
            10
        } else {
            path as usize
        };
        hits[index] += 1;
        self.0.set(hits);
    }
}

#[test]
fn play_table_paths_match_exact_at_seeded_cuts() {
    extern crate std;
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    let mut rng = 0x32c5_a549_u32;
    let mut cuts: Vec<_> = (0..64)
        .map(|_| {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            1 + u64::from(rng) % 60_000
        })
        .collect();
    cuts.sort_unstable();
    cuts.dedup();

    for reverse in [false, true] {
        let fixture = |id| residue_fixture(&rom, id, reverse, 5_000, FLOAT_SOURCE);
        let mut play = fixture(1);
        let mut counted = fixture(2);
        let mut exact = fixture(3);
        let mut coverage = PathPlay::default();
        let mut exact_exec = Inspect::trace(crate::Silent, TableKind::Exact);
        let (mut scratch, mut cache) = play.hash_tools();

        for &at in &cuts {
            let cut = Time::md(at);
            assert_eq!(
                play.run_until(&mut crate::Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                counted.run_until(&mut coverage, cut, &mut counted.slot()),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_until(&mut exact_exec, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
            assert_eq!(
                play.state_hash(&mut scratch, &mut cache).unwrap(),
                expected,
                "Play at {at}"
            );
            assert_eq!(
                counted.state_hash(&mut scratch, &mut cache).unwrap(),
                expected,
                "instrumented Play at {at}"
            );
        }
        let [
            starts,
            inline,
            inactive,
            running,
            general,
            main,
            sound,
            device,
            settled,
            edge,
            early,
        ] = coverage.0.get();
        std::println!(
            "reverse rank {reverse}, start toucher checks {starts}, inline peer checks {inline}, inactive influence edges {inactive}, running sources {running}, general sources {general}, entries main {main} sound {sound} device {device}, interrupts settled {settled} general {edge}, early effects {early}"
        );
        assert!(starts > 0 && inline > 0 && inactive > 0 && early > 0);
        assert!(running > 0 && general > 0);
        assert!(main > 0 && sound > 0 && device > 0);
        assert!(settled > 0 && edge > 0);
        assert_eq!(main + sound + device, settled + edge);
    }
}

#[test]
fn foreign_drive_entries_sample_the_selected_interrupt_on_each_side() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x18, 0xfe]);
    emit(&mut rom, &[0x60fe]);
    let drive = Time {
        domain: DomainId::Cd,
        edge: 0,
    };
    let snapshot = |clock, old, new| {
        let receiver = Receiver {
            clock,
            filter: Filter::Direct,
            edge_rule: EdgeRule::Into(new),
        };
        let mut line = Receiving::new(old, drive, Filter::Direct);
        line.drive(&TIMEBASE, &receiver, new, drive);
        InterruptLine::from_receiver(&line, &receiver)
    };
    let fixture = |id| {
        let mut md = residue_fixture(&rom, id, false, 5_000, FLOAT_SOURCE);
        md.machine.sys.dma.interrupts = [snapshot(MAIN_CLOCK, 2, 4), snapshot(SOUND_CLOCK, 1, 0)];
        md
    };
    let (mut play, mut exact) = (fixture(1), fixture(2));
    let mut coverage = PathPlay::default();
    let mut reference = Inspect::trace(crate::Silent, TableKind::Exact);
    let (mut scratch, mut cache) = play.hash_tools();
    for cut in [1, 42, 30_000].map(Time::md) {
        assert_eq!(
            play.run_until(&mut coverage, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
    }
    let [_, _, _, _, _, main, sound, device, settled, general, _] = coverage.0.get();
    assert!(main > 0 && sound > 0 && device > 0);
    assert_eq!(settled, 0);
    assert_eq!(general, main + sound + device);
}

#[test]
fn change_deadlines_match_exact_across_host_cpu_and_device_edges() {
    extern crate std;
    let mut rom = header();
    rom[0x24..0x28].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    write(&mut rom, 0xc0_0000, 0xbeef, true);
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    for reverse in [false, true] {
        let make = |id| three(&rom, id, reverse, 2_500, 833, true);
        let mut play = make(1);
        let mut counted = make(2);
        let mut exact = make(3);
        let mut uninterrupted = make(4);
        let mut restored = make(5);
        for md in [&mut play, &mut counted, &mut exact, &mut uninterrupted] {
            let board = &mut md.machine.sys.md.board.state;
            board.queue_reset(9_073, true).unwrap();
            board.queue_reset(9_961, false).unwrap();
        }
        let end = Time::md(20_000);
        assert_eq!(
            uninterrupted.run_until(&mut crate::Play, end, &mut uninterrupted.slot()),
            RunOutcome::Reached(end)
        );
        let (mut scratch, mut cache) = play.hash_tools();
        let mut hash = |md: &mut System<Three>| md.state_hash(&mut scratch, &mut cache).unwrap();
        let end_hash = hash(&mut uninterrupted);
        let mut totals = [0; 4];
        let mut inspect = Inspect::trace(crate::Silent, TableKind::Exact);
        let mut slot = play.slot();
        for edge in [
            1, 21, 22, 44, 45, 46, 2_499, 2_500, 2_501, 9_073, 9_074, 9_961, 9_962, end.edge,
        ] {
            let cut = Time::md(edge);
            assert_eq!(
                play.run_until(&mut crate::Play, cut, &mut play.slot()),
                RunOutcome::Reached(cut)
            );
            let (outcome, hits) = scheduler::deadline_coverage::count(|| {
                counted.run_until(&mut crate::Play, cut, &mut counted.slot())
            });
            assert_eq!(outcome, RunOutcome::Reached(cut));
            for (total, count) in totals.iter_mut().zip(hits) {
                *total += count;
            }
            assert_eq!(
                exact.run_until(&mut inspect, cut, &mut exact.slot()),
                RunOutcome::Reached(cut)
            );
            let expected = hash(&mut exact);
            assert_eq!(hash(&mut play), expected, "Play at {edge}");
            assert_eq!(hash(&mut counted), expected, "instrumented Play at {edge}");
            play.save(&mut slot).unwrap();
            restored.load(&mut slot).unwrap();
            assert_eq!(hash(&mut restored), expected, "restored at {edge}");
            assert_eq!(
                restored.run_until(&mut crate::Play, end, &mut restored.slot()),
                RunOutcome::Reached(end)
            );
            assert_eq!(hash(&mut restored), end_hash, "continued from {edge}");
        }
        assert_eq!(hash(&mut play), end_hash);
        let [reset, main, sound, device] = totals;
        std::println!(
            "reverse rank {reverse}, deadline hits reset {reset}, 68000 {main}, Z80 {sound}, device {device}"
        );
        assert!(
            [reset, main, sound, device]
                .into_iter()
                .all(|hits| hits > 0)
        );
    }
}

#[test]
fn dma_and_fifo_at_every_cut() {
    let mut rom = header();
    rom[0x24..0x28].copy_from_slice(&[0x12, 0x34, 0x56, 0x78]);
    write(&mut rom, 0xc0_0000, 0xbeef, true);
    emit(&mut rom, &[0x60fe, 0x4e71]);
    for reverse in [false, true] {
        let bound = 2_000;
        let mut exact = three(&rom, 1, reverse, 180, 61, true);
        let mut fast = three(&rom, 2, reverse, 180, 61, true);
        let mut split = three(&rom, 3, reverse, 180, 61, true);
        let mut fresh = three(&rom, 4, reverse, 180, 61, true);
        let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
        let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut s = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut r = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut slot = split.slot();
        let (mut scratch, mut cache) = split.hash_tools();
        inspected(&mut exact, &mut e, bound);
        inspected(&mut fast, &mut f, bound);
        compare(&e.obs, &f.obs);
        let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(fast.state_hash(&mut scratch, &mut cache).unwrap(), expected);

        for cut in 1..=bound {
            split.save(&mut slot).unwrap();
            fresh.load(&mut slot).unwrap();
            inspected(&mut split, &mut s, cut);
            inspected(&mut fresh, &mut r, cut);
            assert_eq!(
                split.state_hash(&mut scratch, &mut cache).unwrap(),
                fresh.state_hash(&mut scratch, &mut cache).unwrap(),
                "cut {cut}"
            );
        }
        compare(&f.obs, &s.obs);
        compare(&s.obs, &r.obs);
        assert_eq!(
            split.state_hash(&mut scratch, &mut cache).unwrap(),
            expected
        );
        let guest_counts = |master: &MasterCounters| {
            (
                master.cycles,
                master.grants,
                master.posts,
                master.offers,
                master.internal_clocks,
            )
        };
        assert_eq!(
            f.counters.masters.each_ref().map(guest_counts),
            s.counters.masters.each_ref().map(guest_counts)
        );
        assert_eq!(
            f.counters.buses.map(|bus| bus.grants),
            s.counters.buses.map(|bus| bus.grants)
        );

        let dma = &f.obs.events[2];
        assert!(dma.len() >= 4);
        assert!(matches!(dma[0], Event::Cycle { data: 0x1234, .. }));
        assert!(matches!(dma[1], Event::Cycle { data: 0x5678, .. }));
        let fifo = f.obs.events[0]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    addr: 0xc0_0000,
                    grant,
                    effect,
                    ..
                } => Some((grant, effect)),
                _ => None,
            })
            .unwrap();
        assert!(fifo.1 - fifo.0 > 4 * u64::from(M68000_TICKS));
        let grants = &f.obs.bus[0];
        // Readying the wait closes its reservation: the 68000 fetches again.
        assert!(
            grants
                .iter()
                .any(|r| r.master == MAIN && r.grant.edge >= fifo.1)
        );
        for pair in grants
            .iter()
            .filter(|r| r.master == DMA)
            .collect::<Vec<_>>()
            .chunks_exact(2)
        {
            assert!(grants.iter().all(|r| r.master == DMA
                || r.grant.edge < pair[0].grant.edge
                || r.grant.edge >= pair[1].end.unwrap().edge + 13));
        }
    }
}

fn assert_dma_ownership(trace: &Trace) {
    let beats: Vec<_> = trace.bus[0].iter().filter(|r| r.master == DMA).collect();
    let holds: Vec<_> = beats
        .chunks_exact(2)
        .map(|pair| {
            // The stub takes /BGACK three ticks before its first source slot
            // and releases it thirteen ticks after the second one.
            (pair[0].grant.edge - 3, pair[1].end.unwrap().edge + 13)
        })
        .collect();
    assert!(!holds.is_empty());
    let contenders = trace.bus[0]
        .iter()
        .filter(|r| r.master != DMA)
        .chain(trace.bus[1].iter().filter(|r| r.master == MAIN));
    for reservation in contenders {
        let end = reservation.end.unwrap().edge;
        let prior = holds.partition_point(|&(start, _)| start < end);
        assert!(
            prior == 0 || holds[prior - 1].1 <= reservation.grant.edge,
            "{reservation:?} overlaps DMA hold"
        );
    }
}

#[test]
fn sample_point_sweep_with_dma() {
    let rom = sample_points::sample_point_rom();
    for reverse in [false, true] {
        let mut fast = three(&rom, 1, reverse, 6587, 106, false);
        let mut exact = three(&rom, 2, reverse, 6587, 106, false);
        let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut fast, &mut f, 520_000);
        inspected(&mut exact, &mut e, 520_000);
        compare(&f.obs, &e.obs);
        let (mut scratch, mut cache) = fast.hash_tools();
        assert_eq!(
            fast.state_hash(&mut scratch, &mut cache).unwrap(),
            exact.state_hash(&mut scratch, &mut cache).unwrap()
        );
        assert!(f.obs.events[2].len() > 1_000);
        assert_dma_ownership(&f.obs);
        assert!(f.obs.bus[0].iter().any(|r| r.master == SOUND));
        let work = fast.machine.sys.md.board.work.bytes();
        let acknowledgements = (0..126).fold(0, |bits, i| bits | 1 << (work[4 * i] & 1));
        assert_eq!(acknowledgements, 3);

        // The same sweep below decode: no storage access of the three
        // masters contradicts the declared touch and influence sets.
        let mut audit = three(&rom, 3, reverse, 6587, 106, false);
        let mut a = Inspect::trace(Trace::default(), TableKind::Audit);
        inspected(&mut audit, &mut a, 520_000);
        assert!(
            a.obs
                .storage
                .iter()
                .any(|(_, access)| { access.source == top_bus::SourceId::Master(DMA) })
        );
    }
}

#[test]
fn bank_change_and_pending_effect_by_hand() {
    // Bank 2 maps $8000 to $010000. LD ($6000),A with A=0 shifts it
    // to bank 1, so the next window read must see $008000 instead.
    for reverse_priority in [false, true] {
        for (table, steps, nops) in [
            (TableKind::Exact, 1, 0),
            (TableKind::Fast, 2, 1),
            (TableKind::Fast, u32::MAX, 2),
        ] {
            let mut rom = header();
            for _ in 0..nops {
                emit(&mut rom, &[0x4e71]);
            }
            sound_boot(&mut rom, &[0x3e, 0, 0x32, 0, 0x60, 0x3a, 0, 0x80, 0x76]);
            emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
            rom.resize(0x10002, 0);
            rom[0x8000] = 0xa5;
            rom[0x10000] = 0x5a;
            let board = Board {
                reverse_priority,
                external_refresh: None,
                ..Board::EARLY_NTSC
            };
            let mut discovery = support::machine(board, &rom, 1);
            let mut inspect = Inspect::trace(Trace::default(), table);
            inspect.steps = core::num::NonZeroU32::new(steps).unwrap();
            inspected(&mut discovery, &mut inspect, 8_000);
            let start = inspect.obs.events[1]
                .iter()
                .find_map(|e| match e {
                    Event::Cycle {
                        addr: 0,
                        kind: CycleKind::Fetch,
                        grant,
                        ..
                    } => Some(*grant),
                    _ => None,
                })
                .unwrap();
            let mut md = support::machine(board, &rom, 2);
            md.machine.sys.island.board.state.seed_bank(2);
            let mut inspect = Inspect::trace(Trace::default(), table);
            inspect.steps = core::num::NonZeroU32::new(steps).unwrap();

            // M1+read for LD A,n (4+3 T); M1+two reads+write for LD
            // (nn),A (4+3+3+3 T). The last write is at T20.
            inspected(&mut md, &mut inspect, start + 900);
            assert_eq!(md.machine.sys.island.board.state.bank_value(), 2);
            inspected(&mut md, &mut inspect, start + 901);
            assert_eq!(
                md.machine.sys.island.board.state.bank_value(),
                1,
                "start {start}, trace {:?}",
                inspect.obs.events[1]
            );
            assert!(
                inspect.obs.events[1]
                    .iter()
                    .any(|e| matches!(e, Event::Cycle {
                addr: 0x6000, kind: CycleKind::Write, grant, effect, end, data: 0, ..
            } if (*grant, *effect, *end) == (start + 765, start + 900, start + 900)))
            );

            // LD A,(nn) reaches its bridged read at T30. Main overlap
            // is 168 ticks, the data effect is on T33, and end is T36.
            inspected(&mut md, &mut inspect, start + 1485);
            let pending = &md.machine.sys.island.board.state.transactions[1];
            assert_eq!(pending.pending_effect(), Some(start + 1485));
            assert!(
                !inspect.obs.events[1]
                    .iter()
                    .any(|e| matches!(e, Event::Cycle { addr: 0x8000, .. }))
            );
            inspected(&mut md, &mut inspect, start + 1621);
            assert!(
                inspect.obs.events[1]
                    .iter()
                    .any(|e| matches!(e, Event::Cycle {
                addr: 0x8000, kind: CycleKind::Read, data: 0xa5, grant, effect, end, ..
            } if (*grant, *effect, *end) == (start + 1350, start + 1485, start + 1620)))
            );
            assert_eq!(md.sound_registers().a, 0xa5);
        }
    }
}

struct AuditMd<const MUTANT: u8>;

impl<const MUTANT: u8> Composition for AuditMd<MUTANT> {
    type Machine = MdIsland;
    const REFERENCE_DOMAIN: top_time::DomainId = top_time::DomainId::Md;
    fn scalar_seed(m: &MdIsland) -> LegacyScalars {
        seed(m)
    }
    fn table(_: TableKind) -> &'static ResourceTable {
        match MUTANT {
            1 => &ResourceTable {
                touchers: &[1, 3, 3, 3, 3, 0],
                ..BARE_AUDIT
            },
            2 => &ResourceTable {
                influencers: [0, 1, 0, 0, 0, 0, 0, 0],
                ..BARE_AUDIT
            },
            3 => &ResourceTable {
                touchers: &[3, 3, 3, 3, 2, 0],
                ..BARE_AUDIT
            },
            _ => &BARE_AUDIT,
        }
    }
    fn run<X: crate::Exec>(m: &mut MdIsland, exec: &mut Execution<'_, X>, from: u64) {
        m.run(&mut (), exec, from);
    }
}

fn audit_case<const MUTANT: u8>(rom: &[u8]) -> (RunOutcome<()>, Trace) {
    let base = MdIsland::power_on(
        Board::EARLY_NTSC,
        rom.into(),
        Box::new([]),
        NonZeroU64::MIN,
        &RESETS,
    )
    .unwrap();
    let mut md: System<AuditMd<MUTANT>> = System::new(base);
    let mut exec = Inspect::trace(Trace::default(), TableKind::Audit);
    (
        md.run_until(&mut exec, Time::md(9_000), &mut md.slot()),
        exec.obs,
    )
}

#[test]
fn audit_detects_table_mutants_at_the_storage_access() {
    use crate::{AuditDeclaration, AuditError, Storage};
    let mut rom = header();
    write(&mut rom, 0xc0_0000, 0xbeef, true);
    sound_boot(&mut rom, &[0x3a, 0x00, 0x80, 0x76]);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);

    let (ok, trace) = audit_case::<0>(&rom);
    assert_eq!(ok, RunOutcome::Reached(Time::md(9_000)));
    for (result, storage, master, missing) in [
        (
            audit_case::<1>(&rom).0,
            Storage::Cartridge,
            SOUND,
            AuditDeclaration::Toucher,
        ),
        (
            audit_case::<2>(&rom).0,
            Storage::Cartridge,
            MAIN,
            AuditDeclaration::Influencer(SOUND),
        ),
        (
            audit_case::<3>(&rom).0,
            Storage::VdpPort,
            MAIN,
            AuditDeclaration::Toucher,
        ),
    ] {
        let (_, first) = trace
            .storage
            .iter()
            .find(|(id, access)| {
                *id == storage as u16 && access.source == top_bus::SourceId::Master(master)
            })
            .unwrap();
        assert_eq!(
            result,
            RunOutcome::AuditError(AuditError {
                at: first.at,
                storage: storage.into(),
                master,
                missing
            })
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // Paired traces and register checks at the same cut edges.
fn stopped_z80_skips_the_same_halt_grid_and_freezes_r_on_busack() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x76, 0x00]);
    for _ in 0..64 {
        emit(&mut rom, &[0x4e71]);
    }
    write(&mut rom, 0xa1_1100, 0x100, true);
    for _ in 0..64 {
        emit(&mut rom, &[0x4e71]);
    }
    write(&mut rom, 0xa1_1100, 0, true);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);

    let run = |step_halt, table| {
        let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
        if step_halt {
            md.machine.sys.island.sound = Z80::power_on(
                Z80Config {
                    private_ram_halt: false,
                    ..SOUND_CONFIG
                },
                0,
            );
        }
        let mut exec = Inspect::trace(Trace::default(), table);
        inspected(&mut md, &mut exec, 20_000);
        exec.obs
    };
    let skipped = run(false, TableKind::Fast);
    let stepped = run(true, TableKind::Exact);
    let transitions = |trace: &Trace| {
        trace.events[1]
            .iter()
            .filter_map(|e| {
                if let Event::Input { kind, at } = e {
                    Some((*kind, *at))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(transitions(&skipped), transitions(&stepped));
    let transitions = transitions(&stepped);
    let halt = transitions
        .iter()
        .find(|(kind, _)| *kind == top_bus::InputKind::Halted)
        .unwrap()
        .1;
    let resumed_at = transitions.last().unwrap().1;
    let busreq_at = stepped.events[0]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle {
                kind: CycleKind::Write,
                addr: 0xa1_1100,
                data: 0x100,
                effect,
                ..
            } => Some(*effect),
            _ => None,
        })
        .nth(1)
        .unwrap();
    let t = u64::from(Z80_TICKS);
    let first_sample = halt + 3 * t;
    let stopped_at = first_sample + (busreq_at + 1 - first_sample).div_ceil(4 * t) * 4 * t + t;
    assert!(
        resumed_at > stopped_at + 4 * u64::from(Z80_TICKS),
        "{transitions:?}, assert write {busreq_at}, stop expected {stopped_at}"
    );
    assert!(stepped.bus[1].len() > skipped.bus[1].len());

    let mut skip = support::machine(Board::EARLY_NTSC, &rom, 2);
    let mut step = support::machine(Board::EARLY_NTSC, &rom, 3);
    step.machine.sys.island.sound = Z80::power_on(
        Z80Config {
            private_ram_halt: false,
            ..SOUND_CONFIG
        },
        0,
    );
    let mut s = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut r = None;
    for cut in [stopped_at + 1, stopped_at + 900, resumed_at] {
        assert_eq!(
            skip.run_until(&mut s, Time::md(cut), &mut skip.slot()),
            RunOutcome::Reached(Time::md(cut))
        );
        assert_eq!(
            step.run_until(&mut e, Time::md(cut), &mut step.slot()),
            RunOutcome::Reached(Time::md(cut))
        );
        assert_eq!(skip.sound_registers().r, step.sound_registers().r);
        assert_eq!(
            top_bus::Master::now(&skip.machine.sys.island.sound),
            top_bus::Master::now(&step.machine.sys.island.sound),
            "at {cut}, stopped {stopped_at}, resumed {resumed_at}"
        );
        assert!(skip.machine.sys.island.sound.busack());
        assert_eq!(
            *r.get_or_insert(skip.sound_registers().r),
            skip.sound_registers().r
        );
    }
    skip.run_until(&mut s, Time::md(resumed_at + 1), &mut skip.slot());
    step.run_until(&mut e, Time::md(resumed_at + 1), &mut step.slot());
    assert!(!skip.machine.sys.island.sound.busack());
    assert!(!step.machine.sys.island.sound.busack());
}

fn posted_effect(machine: &mut Fixture, master: u8, addr: u32, data: u32, timing: Timing) {
    let state = &mut machine.md.board.state;
    let req = CycleReq {
        master,
        seq: 0,
        request: Time::md(timing.grant),
        kind: CycleKind::Write,
        addr,
        data,
        size: Size::Word,
        fc: 0,
        refresh: None,
        extra_clocks: 0,
    };
    let i = usize::from(master);
    let route = Route {
        target: if addr == 0xa1_1100 {
            Target::BusRequest
        } else {
            Target::WorkRam
        },
        address: addr,
        buses: Resource::Main.bit(),
    };
    // This fixture installs a grant without going through Port::cycle.
    // Invalidate that source just as a real out-of-runtime mutation must.
    machine.md.board.schedule_dirty |= 1 << master;
    machine.md.board.grant_classes[i] = None;
    state.set_route(i, route);
    state.transactions[i] = top_bus::Transaction::posted(req);
    assert!(state.transactions[i].grant(u16::from(route.target as u8), timing, 1));
}

const fn timed(grant: u64, effect: u64, end: u64) -> Timing {
    Timing {
        grant,
        sample: SampleAt::None,
        effect: Some(effect),
        end: Some(end),
    }
}

fn scripted(reverse: bool, sample_at: u64, late: u64, follows_reload: bool) -> System<Three> {
    let mut md = three(&header(), 1, reverse, sample_at, late, false);
    let m = &mut md.machine.sys;
    m.md.board.state.mode.fill(scheduler::Mode::Dormant);
    m.dma.step = if follows_reload {
        DmaStep::Reload
    } else {
        DmaStep::Sample
    };
    m.dma.stale_deadline = (follows_reload && late != 0).then_some(sample_at);
    md
}

#[test]
fn sweep_every_sample_edge_across_a_writer_beat() {
    for effect in [43, 84, 126] {
        for sample in 42..=126 {
            for reverse in [false, true] {
                for table in [TableKind::Fast, TableKind::Exact] {
                    let mut md = scripted(reverse, sample, 0, false);
                    posted_effect(
                        &mut md.machine.sys,
                        MAIN,
                        0xa1_1100,
                        0x100,
                        timed(42, effect, 126),
                    );
                    let mut trace = Inspect::trace(Trace::default(), table);
                    inspected(&mut md, &mut trace, 127);
                    // The independent receiver samples the old line at equality.
                    assert_eq!(
                        md.machine.sys.dma.word,
                        u32::from(sample > effect),
                        "sample {sample}, effect {effect}"
                    );
                    assert!(trace.obs.bus.iter().all(Vec::is_empty));
                    assert_eq!(md.machine.sys.dma.next, sample);
                }
            }
        }
    }
}

#[test]
fn injected_errors_name_the_first_divergent_edge() {
    let execute = |reverse, effect, end, late, reschedule| {
        let mut md = scripted(reverse, 84, late, reschedule);
        posted_effect(
            &mut md.machine.sys,
            MAIN,
            0xa1_1100,
            0x100,
            timed(42, effect, end),
        );
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        inspected(&mut md, &mut trace, 200);
        (
            trace.obs,
            (md.machine.sys.dma.next, md.machine.sys.dma.word),
        )
    };
    let (base, sample) = execute(false, 84, 126, 0, false);
    let (moved_end, _) = execute(false, 84, 147, 0, false);
    let (moved_effect, _) = execute(false, 85, 126, 0, false);
    assert!(matches!(
        first_difference(&base.events[0], &moved_end.events[0]),
        Some((
            0,
            Some(Event::Cycle {
                effect: 84,
                end: 126,
                ..
            }),
            Some(Event::Cycle {
                effect: 84,
                end: 147,
                ..
            })
        ))
    ));
    assert!(matches!(
        first_difference(&base.apply[Resource::Board as usize], &moved_effect.apply[Resource::Board as usize]),
        Some((0, Some(Apply { at: a, .. }), Some(Apply { at: b, .. }))) if a.edge == 84 && b.edge == 85
    ));
    let (_, late) = execute(false, 84, 126, 1, false);
    assert_eq!((sample, late), ((84, 0), (85, 1)));

    // Reload at 84 advances a timer originally published at 110.
    // A faulty clock publication ignores that earlier deadline.
    for (fault, expected) in [(0, 85), (1, 110)] {
        let mut md = scripted(false, 110, fault, true);
        posted_effect(
            &mut md.machine.sys,
            MAIN,
            0xa1_1100,
            0x100,
            timed(42, 84, 126),
        );
        inspected(
            &mut md,
            &mut Inspect::trace(Trace::default(), TableKind::Exact),
            127,
        );
        assert_eq!(md.machine.sys.dma.next, expected);
        assert_eq!(md.machine.sys.dma.word, 1);
    }

    // Script two effect receipts for a dual-port test cell, then clear the
    // cell separately. Both individual cycle streams and the final bytes
    // match after injecting the opposite effect order.
    let dual_port = |reverse| {
        let mut md = scripted(reverse, NEVER, 0, false);
        for (master, value) in [(MAIN, 0x1234), (DMA, 0xabcd)] {
            posted_effect(
                &mut md.machine.sys,
                master,
                0xff_0000,
                value,
                timed(42, 84, 126),
            );
        }
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut md, &mut trace, 127);
        let interim: [u8; 2] = md.machine.sys.md.board.work.bytes()[..2]
            .try_into()
            .unwrap();
        posted_effect(
            &mut md.machine.sys,
            MAIN,
            0xff_0000,
            0,
            timed(147, 168, 168),
        );
        inspected(&mut md, &mut trace, 169);
        assert_eq!(&md.machine.sys.md.board.work.bytes()[..2], &[0, 0]);
        (trace.obs, interim)
    };
    let (ascending, a) = dual_port(false);
    let (descending, b) = dual_port(true);
    assert_eq!(a, [0xab, 0xcd]);
    assert_eq!(b, [0x12, 0x34]);
    assert_eq!(ascending.events, descending.events);
    let index = Resource::Main as usize;
    assert!(matches!(
        first_difference(&ascending.apply[index], &descending.apply[index]),
        Some((0, Some(Apply { at: a, source: top_bus::SourceId::Master(MAIN), .. }),
                 Some(Apply { at: b, source: top_bus::SourceId::Master(DMA), .. })))
            if a.edge == 84 && b.edge == 84
    ));
}

#[test]
fn main_reset_wait_clears_at_the_exit_phase() {
    let mut rom = header();
    emit(&mut rom, &[0x3039, 0x00a1, 0x0008, 0x4e71, 0x60f6]);
    // The core accepts the captured assertion at 2100. Exercise a release
    // captured before that edge, on it, and while the CPU is held in reset.
    for (release, exit) in [(2060, 2100), (2080, 2100), (2206, 2226)] {
        let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
        md.submit_reset(Time::md(2016), true).unwrap();
        md.submit_reset(Time::md(release), false).unwrap();
        let cut = Time::md(exit);
        assert_eq!(
            md.run_until(&mut crate::Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        let state = &md.machine.sys.island.board.state;
        assert_eq!(state.awaiting_release[usize::from(MAIN)], exit > 2100);
        let cut = Time::md(exit + 1);
        assert_eq!(
            md.run_until(&mut crate::Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        let state = &md.machine.sys.island.board.state;
        assert!(!state.awaiting_release[usize::from(MAIN)]);
        assert!(state.awaiting_release[usize::from(SOUND)]);
        assert!(!md.machine.sys.island.main.held_in_reset());

        let mut md = support::machine(Board::EARLY_NTSC, &rom, 2);
        md.submit_reset(Time::md(2016), true).unwrap();
        md.submit_reset(Time::md(release), false).unwrap();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        assert_eq!(
            md.run_until(&mut exact, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        assert!(exact.obs.events[usize::from(MAIN)].contains(&Event::Input {
            kind: top_bus::InputKind::Wake,
            at: exit,
        }));
        assert!(!md.machine.sys.island.board.state.awaiting_release[usize::from(MAIN)]);
    }
}

#[test]
fn restored_legacy_reset_wait_is_cleared_on_resume() {
    let mut rom = header();
    emit(&mut rom, &[0x3039, 0x00a1, 0x0008, 0x4e71, 0x60f6]);
    let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
    md.submit_reset(Time::md(2016), true).unwrap();
    md.submit_reset(Time::md(2080), false).unwrap();
    let cut = Time::md(2101);
    assert_eq!(
        md.run_until(&mut crate::Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    let mut legacy = md.slot();
    md.machine.sys.island.board.state.awaiting_release[usize::from(MAIN)] = true;
    md.save(&mut legacy).unwrap();
    md.load(&mut legacy).unwrap();
    assert!(md.machine.sys.island.board.state.awaiting_release[usize::from(MAIN)]);
    let cut = Time::md(2102);
    assert_eq!(
        md.run_until(&mut crate::Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    assert!(!md.machine.sys.island.board.state.awaiting_release[usize::from(MAIN)]);
}

#[test]
fn sound_reset_wait_clears_on_exit_with_bus_requested() {
    let mut rom = header();
    write(&mut rom, 0x00a1_1100, 0x100, true);
    write(&mut rom, 0x00a1_1200, 0x100, true);
    emit(&mut rom, &[0x4e72, 0x2700]);
    let mut md = support::machine(Board::EARLY_NTSC, &rom, 1);
    let cut = Time::md(5000);
    assert_eq!(
        md.run_until(&mut crate::Play, cut, &mut md.slot()),
        RunOutcome::Reached(cut)
    );
    assert!(md.machine.sys.island.sound.busack());
    assert!(!md.machine.sys.island.board.state.awaiting_release[usize::from(SOUND)]);
}

#[test]
fn reset_offer_releases_a_dma_hold() {
    let mut rom = header();
    emit(&mut rom, &[0x60fe, 0x4e71]);
    let run = |table| {
        let mut md = three(&rom, 1, false, 180, 61, false);
        md.machine
            .sys
            .md
            .board
            .state
            .queue_reset(190, true)
            .unwrap();
        md.machine
            .sys
            .md
            .board
            .state
            .queue_reset(225, false)
            .unwrap();
        let mut exec = Inspect::trace(Trace::default(), table);
        inspected(&mut md, &mut exec, 220);
        assert_eq!(exec.counters.masters[2].offers, 1);
        assert_ne!(main_free(&md.machine.sys.md.board), NEVER);
        inspected(&mut md, &mut exec, 600);
        assert!(exec.obs.events[2].len() > 1);
        exec.obs
    };
    compare(&run(TableKind::Fast), &run(TableKind::Exact));
}

#[test]
fn a_dormant_third_master_is_offered_its_reset() {
    let mut rom = header();
    emit(&mut rom, &[0x60fe, 0x4e71]);
    let run = |table| {
        // The engine is idle with nothing scheduled, so only an offer can
        // deliver the capture (ADR-0007 §5). It leaves reset at the edge
        // that captures the release and takes the bus after it.
        let mut md = three(&rom, 1, false, 0, 61, false);
        md.machine.sys.dma.step = DmaStep::Sampled;
        let state = &mut md.machine.sys.md.board.state;
        state.queue_reset(100, true).unwrap();
        state.queue_reset(300, false).unwrap();
        let mut exec = Inspect::trace(Trace::default(), table);
        inspected(&mut md, &mut exec, 100);
        assert_eq!(md.machine.sys.dma.step, DmaStep::Sampled);
        assert_eq!(exec.counters.masters[2].offers, 0);
        inspected(&mut md, &mut exec, 200);
        assert_eq!(md.machine.sys.dma.step, DmaStep::WaitReset);
        assert_eq!(exec.counters.masters[2].offers, 1);
        inspected(&mut md, &mut exec, 300);
        assert_eq!(md.machine.sys.dma.step, DmaStep::WaitReset);
        inspected(&mut md, &mut exec, 800);
        assert_eq!(exec.counters.masters[2].offers, 1);
        assert!(!md.machine.sys.md.board.state.awaiting_release[usize::from(DMA)]);
        let beats: Vec<_> = exec.obs.bus[0].iter().filter(|r| r.master == DMA).collect();
        assert!(beats.len() > 1);
        assert!(beats.iter().all(|r| r.grant.edge > 300));
        exec.obs
    };
    compare(&run(TableKind::Fast), &run(TableKind::Exact));
}

#[test]
fn dormant_device_reset_offer_tracks_a_changed_clock() {
    for table in [TableKind::Fast, TableKind::Exact] {
        let mut md = scripted(false, 110, 1, true);
        let m = &mut md.machine.sys;
        m.md.board.state.queue_reset(50, true).unwrap();
        posted_effect(m, MAIN, 0xa1_1100, 0x100, timed(42, 84, 126));

        // The device's hook moves its clock from 110 to 85 without waking it.
        // The outstanding reset capture must be offered at 85.
        let mut exec = Inspect::trace(Trace::default(), table);
        inspected(&mut md, &mut exec, 86);
        assert_eq!(md.machine.sys.dma.next, 85);
        assert_eq!(md.machine.sys.dma.step, DmaStep::WaitReset);
        assert_eq!(exec.counters.masters[2].offers, 1);
    }
}

#[test]
fn inspect_counters_follow_a_pinned_md_schedule() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    let mut md = benchmark::MdCpuOnly::machine(&rom, NonZeroU64::MIN);
    let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
    for at in [6_000, 8_000, 12_345] {
        inspected(&mut md, &mut exec, at);
    }
    let actual = &exec.counters;
    for (id, master) in actual.masters.iter().take(2).enumerate() {
        assert_eq!(master.scheduler_entries, master.stops.iter().sum::<u64>());
        assert_eq!(
            master.cycles,
            exec.obs.events[id]
                .iter()
                .filter(|event| matches!(event, Event::Cycle { .. }))
                .count() as u64
        );
    }
    for (id, bus) in actual.buses.iter().take(2).enumerate() {
        assert_eq!(bus.grants, exec.obs.bus[id].len() as u64);
    }
    let fingerprint = benchmark::MdCpuOnly::table(TableKind::Fast).fingerprint();
    // ADR-0009 adds input dependencies, their leads and the handoff policy.
    assert_eq!(fingerprint, 0xba8e_ae4c_30f0_daad);
    let expected = [
        MasterCounters {
            steps: 358,
            cycles: 133,
            grants: 134,
            refusals: 3,
            posts: 3,
            offers: 0,
            inline_completions: 121,
            lookahead: 54,
            scheduler_entries: 76,
            internal_clocks: 44,
            stops: [3, 60, 0, 3, 10, 0, 0, 0],
        },
        MasterCounters {
            steps: 155,
            cycles: 34,
            grants: 35,
            refusals: 1,
            posts: 1,
            offers: 0,
            inline_completions: 31,
            lookahead: 30,
            scheduler_entries: 75,
            internal_clocks: 30,
            stops: [3, 67, 0, 1, 2, 0, 2, 0],
        },
    ];
    assert_eq!(&actual.masters[..2], &expected);
    assert_eq!(
        actual.buses,
        [
            BusCounters {
                grants: 128,
                waits: 0
            },
            BusCounters {
                grants: 41,
                waits: 0
            },
            BusCounters::default(),
            BusCounters::default(),
            BusCounters::default(),
            BusCounters::default(),
        ]
    );
}

#[test]
fn bridged_fifo_response_preserves_the_z80_sample() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x3a, 0x00, 0x7f, 0x32, 0x00, 0x10, 0x76]);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    let run = |table| {
        let mut md = three(&rom, 1, false, NEVER, 61, true);
        let mut exec = Inspect::trace(Trace::default(), table);
        inspected(&mut md, &mut exec, 10_000);
        assert_eq!(md.machine.sys.md.board.sound.bytes()[0x1000], 0);
        let (grant, effect, end) = exec.obs.events[1]
            .iter()
            .find_map(|event| match event {
                Event::Cycle {
                    kind: CycleKind::Read,
                    addr: 0x7f00,
                    data: 0,
                    grant,
                    effect,
                    end,
                    ..
                } => Some((*grant, *effect, *end)),
                _ => None,
            })
            .unwrap();
        let p = u64::from(Z80_TICKS);
        assert_eq!((effect, end), (grant + 6 * p, grant + 8 * p));
        for bus in &exec.obs.bus {
            let reservation = bus
                .iter()
                .find(|r| r.master == SOUND && r.grant.edge == grant)
                .unwrap();
            assert_eq!(reservation.end, None);
        }
        // Readying closes each bus at its own end: the next fetch is
        // granted on the sound-bus end, and the main bus was free one
        // 68000 clock after the effect.
        assert!(
            exec.obs.bus[1]
                .iter()
                .any(|r| r.master == SOUND && r.grant.edge == end)
        );
        assert_eq!(
            main_free(&md.machine.sys.md.board),
            effect + u64::from(M68000_TICKS)
        );
        assert!(exec.obs.events[1].iter().any(|event| matches!(
            event,
            Event::Cycle { kind: CycleKind::Write, addr: 0x1000, grant, .. } if *grant > end
        )));

        let mut split = three(&rom, 2, false, NEVER, 61, true);
        let mut trace = Inspect::trace(Trace::default(), table);
        for cut in [grant + 1, effect, effect + 1, effect + p, end, 10_000] {
            inspected(&mut split, &mut trace, cut);
            if cut <= effect {
                assert!(
                    !trace.obs.events[1]
                        .iter()
                        .any(|e| matches!(e, Event::Cycle { addr: 0x7f00, .. }))
                );
            }
        }
        compare(&exec.obs, &trace.obs);
        exec.obs
    };
    compare(&run(TableKind::Fast), &run(TableKind::Exact));
}

// ADR-0008 test 20. Schedule the hook inside a real 68000 work-RAM read.
#[test]
fn closed_result_is_invisible_through_device_view() {
    let mut rom = header();
    // MOVE.W $FF0000,D0 / STOP #$2700
    emit(&mut rom, &[0x3039, 0x00ff, 0, 0x4e72, 0x2700, 0x4e71]);
    check_closed_result_view(&rom, CycleKind::Read, 0xff_0000);
}

#[test]
fn shared_residue_fetch_is_invisible_through_device_view() {
    check_closed_result_view(&residue_rom(), CycleKind::Fetch, 0x100);
}

fn check_closed_result_view(rom: &[u8], kind: CycleKind, address: u32) {
    let scenario = |id, reverse| {
        let mut md = three(rom, id, reverse, NEVER, 0, false);
        md.machine.sys.dma.step = DmaStep::Sampled;
        md
    };
    for reverse in [false, true] {
        let mut fast = scenario(1, reverse);
        let mut exact = scenario(2, reverse);
        let mut initial = exact.slot();
        exact.save(&mut initial).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut exact, &mut trace, 2_000);
        let (grant, effect, end) = trace.obs.events[0]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    addr,
                    kind: actual,
                    grant,
                    effect,
                    end,
                    ..
                } if addr == address && actual == kind => Some((grant, effect, end)),
                _ => None,
            })
            .unwrap();
        let (mut scratch, mut cache) = exact.hash_tools();
        let mut run = |edge, probe, mode, md: &mut System<Three>| {
            md.load(&mut initial).unwrap();
            md.machine.sys.dma.view_probe = probe;
            md.machine.sys.dma.next = edge;
            let mut inspect = Inspect::trace(Trace::default(), mode);
            inspected(md, &mut inspect, end + 2);
            (
                md.machine.sys.dma.observed_view,
                md.state_hash(&mut scratch, &mut cache).unwrap(),
                inspect.counters.masters[0].lookahead,
            )
        };
        for edge in grant..=end + 1 {
            let f = run(edge, 1, TableKind::Fast, &mut fast);
            let e = run(edge, 1, TableKind::Exact, &mut exact);
            assert_eq!((f.0, f.1), (e.0, e.1), "hook at {edge}");
            assert_eq!(f.0[7], 0, "ready refuses a closed result");
            if (grant + 1..effect).contains(&edge) {
                assert!(f.2 > 0, "hook at {edge}: the read must look ahead");
                assert_eq!(
                    f.0[0], end,
                    "the reservation is committed before the effect"
                );
                assert_eq!(f.0[1], u64::from(MAIN));
            }
        }
        for (edge, probe) in [(grant + 42, 2), (effect, 3), (grant + 42, 4)] {
            let f = run(edge, probe, TableKind::Fast, &mut fast);
            let e = run(edge, probe, TableKind::Exact, &mut exact);
            assert_ne!(f.0, e.0, "back door at {edge} (mutant {probe})");
            assert_ne!(f.1, e.1);
        }
    }
}

#[test]
fn undeclared_device_storage_access_is_refused_even_for_equal_values() {
    for probe in [5, 6] {
        for mode in [TableKind::Fast, TableKind::Audit] {
            let mut md = three(&header(), 1, false, NEVER, 0, false);
            md.machine.sys.dma.step = DmaStep::Sampled;
            md.machine.sys.dma.view_probe = probe;
            md.machine.sys.dma.next = 60;
            let mut inspect = Inspect::trace(Trace::default(), mode);
            let result = md.run_until(&mut inspect, Time::md(61), &mut md.slot());
            if mode == TableKind::Audit {
                assert_eq!(
                    result,
                    RunOutcome::AuditError(crate::AuditError {
                        at: Time::md(60),
                        storage: crate::Storage::WorkRam.into(),
                        master: DMA,
                        missing: crate::AuditDeclaration::ForeignAccess,
                    })
                );
            } else {
                assert_eq!(result, RunOutcome::Reached(Time::md(61)));
            }
            assert_eq!(&md.machine.sys.md.board.work.bytes()[..2], &[0, 0]);
        }
    }
}

// Record every exact cut before K2 changes when finish is called. Counts
// are deliberately omitted from the image and compared in their own gate.
#[test]
fn canonical_images_across_result_edges() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x3039, 0x00ff, 0, 0x60f8]);
    let create = |id, reverse| {
        let mut md = three(&rom, id, reverse, NEVER, 0, false);
        md.machine.sys.dma.step = DmaStep::Sampled;
        md
    };
    let mut pin = 0;
    for reverse in [false, true] {
        let mut exact = create(1, reverse);
        let mut fast_one = create(2, reverse);
        let mut fast_many = create(3, reverse);
        let mut initial = exact.slot();
        exact.save(&mut initial).unwrap();
        let (mut scratch, mut cache) = exact.hash_tools();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        let final_edge = 12_345;
        inspected(&mut exact, &mut trace, final_edge);
        let final_hash = exact.state_hash(&mut scratch, &mut cache).unwrap();
        let spans = [
            (MAIN, CycleKind::Read, 0xff_0000),
            (SOUND, CycleKind::Fetch, 0),
            (SOUND, CycleKind::Write, 0x1000),
        ]
        .map(|(master, kind, addr)| {
            trace.obs.events[usize::from(master)]
                .iter()
                .find_map(|event| match *event {
                    Event::Cycle {
                        kind: k,
                        addr: a,
                        grant,
                        end,
                        ..
                    } if k == kind && a == addr => Some(grant..=end + 1),
                    _ => None,
                })
                .unwrap()
        });
        let mut slot = exact.slot();
        let mut exact_bytes = alloc::vec![0; top_state::size_bound(&exact.machine)];
        let mut fast_bytes = exact_bytes.clone();
        for cut in spans.into_iter().flatten() {
            let mut hash = |md: &mut System<Three>, table, steps| {
                md.load(&mut initial).unwrap();
                let mut inspect = Inspect::trace(Trace::default(), table);
                inspect.steps = core::num::NonZeroU32::new(steps).unwrap();
                inspected(md, &mut inspect, cut);
                md.state_hash(&mut scratch, &mut cache).unwrap()
            };
            let expected = hash(&mut exact, TableKind::Exact, 1);
            assert_eq!(
                hash(&mut fast_one, TableKind::Fast, 1),
                expected,
                "cut {cut}"
            );
            assert_eq!(
                hash(&mut fast_many, TableKind::Fast, u32::MAX),
                expected,
                "cut {cut}"
            );
            pin = xxh64(pin, &expected.to_le_bytes());
            top_state::encode(
                &exact.machine,
                top_state::Form::Positional,
                &mut exact_bytes,
                &mut scratch,
            )
            .unwrap();
            for fast in [&fast_one, &fast_many] {
                top_state::encode(
                    &fast.machine,
                    top_state::Form::Positional,
                    &mut fast_bytes,
                    &mut scratch,
                )
                .unwrap();
                assert!(exact_bytes == fast_bytes, "positional image at cut {cut}");
            }

            let mut resume = |writer: &mut System<Three>, reader: &mut System<Three>, mode| {
                writer.save(&mut slot).unwrap();
                reader.load(&mut slot).unwrap();
                inspected(
                    reader,
                    &mut Inspect::trace(Trace::default(), mode),
                    final_edge,
                );
                assert_eq!(
                    reader.state_hash(&mut scratch, &mut cache).unwrap(),
                    final_hash,
                    "restore at {cut}"
                );
            };
            resume(&mut exact, &mut fast_one, TableKind::Fast);
            resume(&mut fast_many, &mut exact, TableKind::Exact);
        }
    }
    // Board File v4 retains the exceptional bank-access resume edge.
    assert_eq!(pin, 0x5da2_475b_a3ab_c349);
}

#[test]
fn host_reset_edges_clip_lookahead() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x3039, 0x00ff, 0, 0x60f8]);
    for reverse in [false, true] {
        let new = |id| {
            let mut machine = three(&rom, id, reverse, NEVER, 0, false);
            machine.machine.sys.dma.step = DmaStep::Sampled;
            machine
        };
        let mut exact = new(1);
        let mut fast = new(2);
        let mut initial = exact.slot();
        exact.save(&mut initial).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut exact, &mut trace, 10_000);
        let (mut scratch, mut cache) = exact.hash_tools();
        for (master, kind, addr) in [
            (MAIN, CycleKind::Read, 0xff_0000),
            (MAIN, CycleKind::Fetch, 0x100),
            (SOUND, CycleKind::Fetch, 0),
        ] {
            let (grant, end) = trace.obs.events[usize::from(master)]
                .iter()
                .find_map(|event| match *event {
                    Event::Cycle {
                        kind: k,
                        addr: a,
                        grant,
                        end,
                        ..
                    } if k == kind && a == addr => Some((grant, end)),
                    _ => None,
                })
                .unwrap();
            for reset in grant.saturating_sub(1)..=end + 1 {
                let run = |machine: &mut System<Three>, table| {
                    machine.load(&mut initial).unwrap();
                    machine
                        .machine
                        .sys
                        .md
                        .board
                        .state
                        .queue_reset(reset, true)
                        .unwrap();
                    machine
                        .machine
                        .sys
                        .md
                        .board
                        .state
                        .queue_reset(end + 200, false)
                        .unwrap();
                    let mut inspect = Inspect::trace(Trace::default(), table);
                    inspected(machine, &mut inspect, end + 500);
                    (
                        inspect.obs,
                        machine.state_hash(&mut scratch, &mut cache).unwrap(),
                    )
                };
                let mut run = run;
                let (f, fh) = run(&mut fast, TableKind::Fast);
                let (e, eh) = run(&mut exact, TableKind::Exact);
                compare(&f, &e);
                assert_eq!(fh, eh, "reset at {reset} for master {master}");
            }
        }
    }
}

// ADR-0008 tests 2 and 17 on a ROM fetch beside a hold engine. The
// third master's own deadline can drive reset, and a drive just before
// the effect also puts its capture on the result edge.
#[test]
fn device_reset_fences_a_shared_residue_fetch() {
    let rom = residue_rom();
    for reverse in [false, true] {
        let create = |id, reset| {
            let mut md = three_with_device::<false>(&rom, id, reverse, reset, 0, false);
            md.machine.sys.dma.step = DmaStep::Sample;
            md
        };
        let mut reference = create(1, NEVER);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut reference, &mut trace, 2_000);
        let (grant, effect, end) = fetch_span(&trace.obs, 0x100);
        for reset in (grant + 1)..=end + 1 {
            let mut exact = create(1, reset);
            let mut fast = create(2, reset);
            let cut = effect + 1;
            let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
            let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
            inspected(&mut exact, &mut e, cut);
            inspected(&mut fast, &mut f, cut);
            if reset <= effect {
                assert_eq!(f.counters.masters[0].lookahead, 0, "reset at {reset}");
            }
            let (mut scratch, mut cache) = fast.hash_tools();
            assert_eq!(
                fast.state_hash(&mut scratch, &mut cache).unwrap(),
                exact.state_hash(&mut scratch, &mut cache).unwrap()
            );
            inspected(&mut exact, &mut e, end + 100);
            inspected(&mut fast, &mut f, end + 100);
            compare(&f.obs, &e.obs);
            assert_eq!(
                fast.state_hash(&mut scratch, &mut cache).unwrap(),
                exact.state_hash(&mut scratch, &mut cache).unwrap()
            );
        }
    }
}

#[test]
fn pending_and_undecided_reset_captures_fence_the_result() {
    for reverse in [false, true] {
        for (captured, floor) in [(false, 135), (true, 0)] {
            let mut md = three(&header(), 1, reverse, NEVER, 0, false);
            let m = &mut md.machine.sys;
            m.dma.view_probe = 12;
            // Keep the 68000 dormant to isolate the receiving-stage clip
            // from the ungranted writer's lead.
            m.md.board.state.mode[0] = scheduler::Mode::Dormant;
            let receiver = &RESETS[1];
            let reset = &mut m.md.board.state.reset[1];
            *reset = Receiving::new(0, Time::md(0), receiver.filter);
            reset.drive(&TIMEBASE, receiver, 1, Time::md(105));
            if captured {
                reset.advance(&TIMEBASE, receiver, Time::md(135));
            }
            let mut exec = Inspect::trace(Trace::default(), TableKind::Fast);
            inspected(&mut md, &mut exec, 1_000);
            assert_eq!(md.machine.sys.dma.next, floor);
            assert!(135 >= floor, "the tied result stays pending");
        }
    }
}

#[test]
fn abandoned_storage_effect_waits_for_its_own_edge() {
    // A later wake edge makes the sleeper active at construction. Its
    // retained effect must still bound the first pass.
    for (reverse, wake) in [(false, None), (true, None), (false, Some(200))] {
        for mode in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
            let mut md = scripted(reverse, 42, 0, false);
            let m = &mut md.machine.sys;
            m.md.board.state.main_wake = wake;
            posted_effect(m, MAIN, 0xff_0000, 0xa55a, timed(0, 84, 84));
            m.md.board.state.reservations[0] = scheduler::Arbiter::reserved_for_test(MAIN, 84);
            assert_eq!(m.md.board.state.transactions[0].abandon(), Some(84));
            let mut inspect = Inspect::trace(Trace::default(), mode);
            inspected(&mut md, &mut inspect, 84);
            assert_eq!(&md.machine.sys.md.board.work.bytes()[..2], &[0, 0]);
            assert!(inspect.obs.events[0].is_empty());
            inspected(&mut md, &mut inspect, 85);
            assert_eq!(&md.machine.sys.md.board.work.bytes()[..2], &[0xa5, 0x5a]);
            assert!(matches!(
                inspect.obs.events[0].as_slice(),
                [Event::Cycle { effect: 84, .. }],
            ));
            assert_eq!(inspect.counters.masters[0].lookahead, 0);
        }
    }
}

#[test]
fn audit_rejects_a_storage_effect_that_drives_a_line() {
    use crate::{AuditDeclaration, AuditError, Storage};

    // Start a write under a valid main-bus reservation and sample the
    // driven line later. The audit fails when the write drives it,
    // independently of what the later sampler reads.
    let mut md = scripted(false, 135, 0, false);
    let m = &mut md.machine.sys;
    m.dma.view_probe = 9;
    posted_effect(m, MAIN, 0xff_0000, 0, timed(0, 84, 84));
    m.md.board.state.reservations[0] = scheduler::Arbiter::reserved_for_test(MAIN, 84);
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Audit);
    assert_eq!(
        md.run_until(&mut inspect, Time::md(136), &mut md.slot()),
        RunOutcome::AuditError(AuditError {
            at: Time::md(84),
            storage: Storage::BusControl.into(),
            master: MAIN,
            missing: AuditDeclaration::Drive,
        })
    );
}

#[test]
fn device_view_preserves_open_fifo_wait_during_z80_lookahead() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    write(&mut rom, 0xc0_0000, 0xbeef, true);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    for reverse in [false, true] {
        let new = || {
            let mut md = three(&rom, 1, reverse, NEVER, 0, true);
            md.machine.sys.dma.step = DmaStep::Sampled;
            md.machine.sys.dma.stale_deadline = Some(1_000);
            md
        };
        let mut reference = new();
        let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut reference, &mut exact, 10_000);
        let (grant, effect) = exact.obs.events[0]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    addr: 0xc0_0000,
                    grant,
                    effect,
                    ..
                } => Some((grant, effect)),
                _ => None,
            })
            .unwrap();
        let probe_edge = exact.obs.events[1]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    kind: CycleKind::Fetch,
                    grant: start,
                    effect: result,
                    ..
                } if grant + 1 < start
                    && result < effect
                    && result % u64::from(M68000_TICKS) != 0 =>
                {
                    Some(start.midpoint(result))
                }
                _ => None,
            })
            .unwrap();
        let mut views = Vec::new();
        let mut traces = Vec::new();
        for table in [TableKind::Fast, TableKind::Exact] {
            let mut md = new();
            md.machine.sys.dma.view_probe = 10;
            md.machine.sys.dma.next = probe_edge;
            let mut inspect = Inspect::trace(Trace::default(), table);
            inspected(&mut md, &mut inspect, grant + 1);
            let before = inspect.counters.masters[1].lookahead;
            inspected(&mut md, &mut inspect, effect);
            assert_eq!(md.machine.sys.dma.observed_view[4], grant);
            if table == TableKind::Fast {
                assert!(inspect.counters.masters[1].lookahead > before);
            }
            assert!(
                inspect.obs.bus[1]
                    .iter()
                    .filter(|r| r.master == SOUND)
                    .all(|r| r.end.is_some())
            );
            inspected(&mut md, &mut inspect, effect + 1);
            views.push(md.machine.sys.dma.observed_view);
            traces.push(inspect.obs);
        }
        assert_eq!(views[0], views[1]);
        compare(&traces[0], &traces[1]);
    }
}

#[test]
fn finish_lookahead_keeps_busreq_sample_before_the_result() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    for reverse in [false, true] {
        let make = |id| {
            let mut md = three(&rom, id, reverse, NEVER, 0, false);
            md.machine.sys.dma.step = DmaStep::Sampled;
            md
        };
        let mut ref_md = make(1);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut ref_md, &mut trace, 12_000);
        let (grant, effect) = trace.obs.events[1]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    kind: CycleKind::Write,
                    addr: 0x1000,
                    grant,
                    effect,
                    ..
                } if grant > 8_000 => Some((grant, effect)),
                _ => None,
            })
            .unwrap();
        let sample = effect - u64::from(Z80_TICKS);
        for line_change in [sample - 1, sample, sample + 1] {
            let exercise = |table| {
                let mut md = make(2);
                let mut inspect = Inspect::trace(Trace::default(), table);
                inspected(&mut md, &mut inspect, grant);
                let machine = &mut md.machine.sys;
                assert_eq!(machine.md.board.state.mode[0], scheduler::Mode::Dormant);
                posted_effect(
                    machine,
                    MAIN,
                    0xa1_1100,
                    0x0100,
                    timed(grant, line_change, line_change),
                );
                // Force an ordinary scheduler bound between sample and
                // result without changing any of the CPU's sampled inputs.
                machine.dma.step = DmaStep::Sample;
                machine.dma.next = sample + 2;
                let mut cycle = Inspect::trace(Trace::default(), table);
                inspected(&mut md, &mut cycle, effect + 1);
                (
                    md.machine.sys.md.sound.busack(),
                    cycle.counters.masters[1].lookahead,
                    cycle.obs,
                )
            };
            let fast = exercise(TableKind::Fast);
            let exact = exercise(TableKind::Exact);
            assert_eq!(
                fast.0,
                line_change < sample,
                "BUSREQ change at {line_change}"
            );
            assert_eq!(fast.0, exact.0);
            assert_eq!(fast.1, 1, "the result was delivered by early finish");
            compare(&fast.2, &exact.2);
        }
    }
}

#[test]
fn device_view_does_not_see_z80_write_finish_early() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
    for reverse in [false, true] {
        let make = |id| {
            let mut md = three(&rom, id, reverse, NEVER, 0, false);
            md.machine.sys.dma.step = DmaStep::Sampled;
            md
        };
        let mut exact = make(1);
        let mut fast = make(2);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        inspected(&mut exact, &mut trace, 12_000);
        let (grant, effect, end) = trace.obs.events[1]
            .iter()
            .find_map(|event| match *event {
                Event::Cycle {
                    kind: CycleKind::Write,
                    addr: 0x1000,
                    grant,
                    effect,
                    end,
                    ..
                } if grant > 8_000 => Some((grant, effect, end)),
                _ => None,
            })
            .unwrap();
        inspected(
            &mut fast,
            &mut Inspect::trace(Trace::default(), TableKind::Exact),
            grant,
        );
        let mut initial = fast.slot();
        fast.save(&mut initial).unwrap();
        let (mut scratch, mut cache) = fast.hash_tools();
        let sample = effect - u64::from(Z80_TICKS);
        for probe in grant..=end + 1 {
            let mut run = |md: &mut System<Three>, table| {
                md.load(&mut initial).unwrap();
                md.machine.sys.dma.view_probe = 11;
                md.machine.sys.dma.next = probe;
                let mut inspect = Inspect::trace(Trace::default(), table);
                inspected(md, &mut inspect, end + 2);
                assert_eq!(md.machine.sys.dma.observed_view[4], NEVER);
                (
                    md.machine.sys.dma.observed_view,
                    md.state_hash(&mut scratch, &mut cache).unwrap(),
                    inspect.counters.masters[1].lookahead,
                )
            };
            let f = run(&mut fast, TableKind::Fast);
            let e = run(&mut exact, TableKind::Exact);
            assert_eq!((f.0, f.1), (e.0, e.1), "device edge {probe}");
            if (sample + 1..effect).contains(&probe) {
                assert_eq!(f.2, 1, "write must finish early");
            }
        }
    }
}

#[test]
fn reset_register_alignment_keeps_z80_work_ram_cycles_in_lockstep() {
    let mut lookahead = 0;
    let mut effect_wait = 0;
    for reverse in [false, true] {
        // A four-clock 68000 NOP advances through all 15 legal 68000
        // edges of the 315-tick common period relative to the Z80 grid.
        for nops in 0..15 {
            let mut rom = header();
            sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
            for _ in 0..nops {
                emit(&mut rom, &[0x4e71]);
            }
            write(&mut rom, 0xa1_1200, 0, true);
            emit(&mut rom, &[0x4e71, 0x4e71, 0x4e71]);
            write(&mut rom, 0xa1_1200, 0x0100, true);
            emit(&mut rom, &[0x4e72, 0x2700, 0x4e71]);
            let mut f = three(&rom, 1, reverse, NEVER, 0, false);
            let mut e = three(&rom, 2, reverse, NEVER, 0, false);
            let mut fast = Inspect::trace(Trace::default(), TableKind::Fast);
            let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
            inspected(&mut f, &mut fast, 9_500);
            inspected(&mut e, &mut exact, 9_500);
            compare(&fast.obs, &exact.obs);
            let (mut scratch, mut cache) = f.hash_tools();
            assert_eq!(
                f.state_hash(&mut scratch, &mut cache).unwrap(),
                e.state_hash(&mut scratch, &mut cache).unwrap(),
                "reset alignment {nops}, reverse rank {reverse}"
            );
            let sound = fast.counters.masters[1];
            lookahead += sound.lookahead;
            effect_wait += sound.stops_for(crate::StopCause::EffectWait);
        }
    }
    assert!(lookahead > 0 && effect_wait > 0);
}

// ADR-0009 test 18, MS34. The write exists as a Posted request behind
// the DMA hold. Its current grant source is NEVER even though it can
// change reset soon after the hold releases.
#[test]
fn posted_reset_writer_behind_dma_has_a_finite_floor() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x21, 0x00, 0x10, 0x34, 0x18, 0xfd]);
    write(&mut rom, 0xa1_1200, 0, true);
    emit(&mut rom, &[0x60fe]);
    for reverse in [false, true] {
        let start = {
            let mut md = three(&rom, 1, reverse, NEVER, 0, false);
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            inspected(&mut md, &mut trace, 6_000);
            trace.obs.events[0]
                .iter()
                .filter_map(|event| match event {
                    Event::Cycle {
                        addr: 0xa1_1200,
                        kind: CycleKind::Write,
                        data: 0,
                        grant,
                        ..
                    } => Some(*grant),
                    _ => None,
                })
                .next_back()
                .unwrap()
        };
        let held = |release| {
            let mut md = three(&rom, 1, reverse, NEVER, 0, false);
            md.run_until(&mut crate::Play, Time::md(start), &mut md.slot());
            let m = &mut md.machine.sys;
            m.dma.next = start;
            m.dma.period = release;
            m.dma.view_probe = 13;
            md
        };
        let mut probe = held(start + 180);
        probe.run_until(&mut crate::Play, Time::md(start + 1), &mut probe.slot());
        assert_eq!(
            probe.machine.sys.md.board.state.transactions[0].phase(),
            top_bus::RecordPhase::Posted
        );
        probe.machine.sys.dma.view_probe = 12;
        probe.run_until(&mut crate::Play, Time::md(start + 1_000), &mut probe.slot());
        assert_eq!(probe.machine.sys.dma.next, start + 1 + 84);

        for delay in 1..=180 {
            let run = |table| {
                let mut md = held(start + delay);
                let mut trace = Inspect::trace(Trace::default(), table);
                inspected(&mut md, &mut trace, start + 1_000);
                let (mut scratch, mut cache) = md.hash_tools();
                (trace.obs, md.state_hash(&mut scratch, &mut cache).unwrap())
            };
            let (exact, hash) = run(TableKind::Exact);
            for table in [TableKind::Fast, TableKind::Audit] {
                let (trace, actual) = run(table);
                compare(&trace, &exact);
                assert_eq!(actual, hash, "hold released after {delay} ticks");
            }
        }
    }
}

#[test]
fn pending_pin_does_not_promise_occupancy_until_its_effect() {
    let mut rom = header();
    emit(&mut rom, &[0x4e70, 0x60fe]); // RESET / BRA.S to itself.
    let mut exact = three(&rom, 1, false, NEVER, 0, false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    inspected(&mut exact, &mut trace, 6_000);
    let (grant, effect) = trace.obs.events[0]
        .iter()
        .find_map(|event| match event {
            Event::Cycle {
                kind: CycleKind::Pin,
                grant,
                effect,
                ..
            } => Some((*grant, *effect)),
            _ => None,
        })
        .unwrap();
    let cut = grant + 1;
    assert!(cut < effect);
    let mut md = three(&rom, 2, false, NEVER, 0, false);
    md.run_until(&mut crate::Play, Time::md(cut), &mut md.slot());
    assert_eq!(
        md.machine.sys.md.board.state.transactions[0].phase(),
        top_bus::RecordPhase::Granted
    );
    md.machine.sys.dma.view_probe = 12;
    md.run_until(&mut crate::Play, Time::md(effect + 500), &mut md.slot());
    assert_eq!(md.machine.sys.dma.next, cut + 84);

    let mut reset = three(&rom, 3, false, NEVER, 0, false);
    reset.run_until(&mut crate::Play, Time::md(cut), &mut reset.slot());
    let board = &mut reset.machine.sys.md.board.state;
    assert_eq!(board.transactions[0].pending_effect(), Some(effect));
    board.queue_reset(cut, true).unwrap();
    reset.run_until(&mut crate::Play, Time::md(effect), &mut reset.slot());
    let board = &reset.machine.sys.md.board.state;
    assert_eq!(board.transactions[0].pending_effect(), None);
    assert!(!board.pin);
}

#[test]
fn audit_detects_a_semantic_deadline_that_hides_a_wait_transition() {
    let mut rom = header();
    write(&mut rom, 0xc0_0000, 0x1234, true);
    emit(&mut rom, &[0x60fe]);
    for reverse in [false, true] {
        let run = |mutant| {
            let mut md = three(&rom, 1, reverse, NEVER, 0, true);
            md.machine.sys.dma.step = DmaStep::Sampled;
            if mutant {
                md.machine.sys.dma.view_probe = 15;
            }
            md.run_until(
                &mut Inspect::trace(Trace::default(), TableKind::Audit),
                Time::md(5_000),
                &mut md.slot(),
            )
        };
        assert_eq!(run(false), RunOutcome::Reached(Time::md(5_000)));
        assert!(matches!(
            run(true),
            RunOutcome::AuditError(crate::AuditError {
                missing: crate::AuditDeclaration::SemanticDeadline { pass, floor },
                at,
                ..
            }) if pass <= at.edge && at.edge < floor
        ));
    }
}

// Test 19, MS36. A tester can inject an overoptimistic floor into the
// audit without having to make a hardware-visible stream diverge first.
#[test]
fn audit_start_promises_belong_to_one_epoch_and_new_requests() {
    for case in 0..=4 {
        let mut md = three(&header(), 1, false, NEVER, 0, false);
        md.machine.sys.dma.view_probe = 18;
        md.machine.sys.dma.word = case;
        let target = Time::md(500);
        let outcome = md.run_until(
            &mut Inspect::trace(Trace::default(), TableKind::Audit),
            target,
            &mut md.slot(),
        );
        if matches!(case, 0 | 4) {
            assert!(matches!(
                outcome,
                RunOutcome::AuditError(crate::AuditError {
                    at, master: MAIN,
                    missing: crate::AuditDeclaration::StartFrontier { pass: 10, floor: 100 },
                    ..
                }) if at == Time::md(40)
            ));
        } else {
            assert_eq!(outcome, RunOutcome::Reached(target));
        }
    }
}

#[test]
fn pending_bank_byte_pays_dma_wait_then_one_bridge_charge() {
    let mut rom = header();
    sound_boot(&mut rom, &[0x3a, 0, 0x80, 0x18, 0xfb]);
    emit(&mut rom, &[0x60fe]);
    let mut baseline = three(&rom, 1, false, NEVER, 0, false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    inspected(&mut baseline, &mut trace, 20_000);
    let request = trace.obs.events[1]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle {
                addr: 0x8000,
                request,
                ..
            } => Some(*request),
            _ => None,
        })
        .nth(4)
        .unwrap();
    let mut blocked = three(&rom, 2, false, request - 10, 211, false);
    let mut actual = Inspect::trace(Trace::default(), TableKind::Exact);
    inspected(&mut blocked, &mut actual, 20_000);
    let releases: Vec<_> = actual.obs.events[2]
        .iter()
        .filter_map(|e| match e {
            Event::Cycle { seq, end, .. } if seq % 2 == 1 => Some(end + 13),
            _ => None,
        })
        .collect();
    let mut delayed = 0;
    for e in &actual.obs.events[1] {
        if let Event::Cycle {
            addr: 0x8000,
            request,
            grant,
            end,
            ..
        } = *e
        {
            if end - request > 6 * 45 {
                let ready = releases
                    .iter()
                    .copied()
                    .rfind(|&edge| request < edge && edge <= grant)
                    .unwrap();
                assert_eq!(end - ready.div_ceil(45) * 45, 6 * 45);
                delayed += 1;
            } else {
                assert_eq!(end - request, 6 * 45);
            }
        }
    }
    assert!(delayed > 0);
}
