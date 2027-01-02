// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{vec, vec::Vec};
use core::{cell::RefCell, convert::Infallible, num::NonZeroU32};

use top_bus::{Apply, CycleKind, Event, Flow, Observer, ProbeEvent, Reservation, Size};
use top_time::Time;

use super::*;
use crate::md::MdPass;
use crate::{Inspect, Play, RunOutcome, Silent, Storage, exec::SchedulerPath};

#[path = "bounded.rs"]
mod bounded;
#[path = "x32_guest.rs"]
mod guest;
#[path = "x32_qualification.rs"]
mod qualification;
#[path = "x32_stretch.rs"]
mod stretch;

pub(super) fn machine(reverse: bool, id: u64) -> System<S32x> {
    machine_profile::<false>(reverse, id)
}

pub(super) fn machine_profile<const LINK: bool>(
    reverse: bool,
    id: u64,
) -> System<S32xProfile<LINK>> {
    serial_machine::<LINK, false>(reverse, id)
}

pub(super) fn serial_machine<const LINK: bool, const PEER: bool>(
    reverse: bool,
    id: u64,
) -> System<S32xProfile<LINK, true, PEER>> {
    let board = Board {
        reverse_priority: reverse,
        ..Board::EARLY_NTSC
    };
    let mut rom = vec![0; 0x200];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
    let mut system = System::power_on_serial_profile(
        board,
        rom.into_boxed_slice(),
        Box::new([]),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap();
    system.machine.sys.slot.harness.fixture_endpoints = true;
    system
}

fn queue(md: &mut System<S32x>, master: u8, at: u64, addr: u32, write: Option<u32>) {
    md.machine.sys.slot.harness.fixture_endpoints = true;
    let req = CycleReq {
        master,
        addr,
        seq: 100 + u32::from(master),
        size: Size::Word,
        kind: if write.is_some() {
            CycleKind::Write
        } else {
            CycleKind::Read
        },
        data: write.unwrap_or(0),
        request: Time::md(at),
        ..CycleReq::default()
    };
    let i = usize::from(master);
    if i < M_MASTERS {
        md.machine.sys.slot.harness.port.queued[i] = Some(req);
    } else {
        md.machine.sys.slot.island.port.queued[i - M_MASTERS] = Some(req);
    }
}

pub(super) fn run<const LINK: bool, const GRID: bool, const PEER: bool, X: Exec>(
    machine: &mut System<S32xProfile<LINK, GRID, PEER>>,
    exec: &mut X,
    at: u64,
) where
    X::Obs: crate::Rewind,
{
    let cut = Time::md(at);
    assert!(
        matches!(machine.run_until(exec, cut, &mut machine.slot()), RunOutcome::Reached(time) if time == cut)
    );
}

fn follow_up(md: &mut System<S32x>, master: u8, data: u32) {
    let i = usize::from(master);
    let sys = &mut md.machine.sys;
    let (queued, follow_up) = if i < M_MASTERS {
        (
            sys.slot.harness.port.queued[i],
            &mut sys.slot.harness.port.follow_up[i],
        )
    } else {
        let i = i - M_MASTERS;
        (
            sys.slot.island.port.queued[i],
            &mut sys.slot.island.port.follow_up[i],
        )
    };
    *follow_up = Some(CycleReq {
        seq: 200 + u32::from(master),
        request: Time::md(0),
        kind: CycleKind::Write,
        data,
        ..queued.unwrap()
    });
}

pub(super) fn hash<const LINK: bool, const GRID: bool, const PEER: bool>(
    machine: &mut System<S32xProfile<LINK, GRID, PEER>>,
) -> crate::StateHash {
    let (mut scratch, mut cache) = machine.hash_tools();
    machine.state_hash(&mut scratch, &mut cache).unwrap()
}

#[derive(Default, Debug, PartialEq, Eq, Clone)]
struct Trace {
    sh_seen: [bool; 2],
    bank_cycles: Vec<Event>,
    all_grants: bool,
    applies: Vec<(u16, Apply)>,
    reserves: Vec<(u16, Reservation)>,
    cycles: Vec<(u8, Event)>,
    strict_adapter: Vec<(u8, top_bus::AdapterObservation, u32, u64)>,
    adapter: Vec<(u8, top_bus::AdapterObservation, u32, u64)>,
    pulses: Vec<(u64, [Option<u16>; 2])>,
    cart_holds: Vec<Reservation>,
    main_holds: Vec<Reservation>,
    tied_order: Vec<&'static str>,
}

impl Trace {
    // Boundary deliveries can drive the current FIFO level more than once.
    // These fixtures assert actual transitions on one SH input, not drive calls.
    fn dreq_transitions(
        &self,
        receiver: MasterSlot,
        selected: top_bus::DreqChannel,
    ) -> Vec<(u64, bool)> {
        self.adapter
            .iter()
            .filter_map(|&(master, ob, _, at)| match ob {
                top_bus::AdapterObservation::DreqPin { channel, level }
                    if master == receiver as u8 && channel == selected =>
                {
                    Some((at, level))
                }
                _ => None,
            })
            .fold(Vec::new(), |mut edges, pin| {
                let previous = edges.last().is_some_and(|&(_, level)| level);
                if previous != pin.1 {
                    edges.push(pin);
                }
                edges
            })
    }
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
    const ENABLED: bool = true;
    type Reason = Infallible;

    fn event(&mut self, master: u8, event: &Event) {
        if master == 1
            && matches!(
                event,
                Event::Cycle {
                    addr: 0x8000..=0xffff,
                    ..
                }
            )
        {
            self.bank_cycles.push(*event);
        }
        if let Event::PwmPulse { widths, at } = *event {
            self.pulses.push((at, widths));
        }
        if let Event::Adapter {
            strict,
            observation,
            addr,
            at,
        } = *event
        {
            self.adapter.push((master, observation, addr, at));
            if strict {
                self.strict_adapter.push((master, observation, addr, at));
            }
        }
        if matches!(
            event,
            Event::Cycle {
                addr: 0x2000_4027,
                effect: 1512,
                ..
            }
        ) {
            self.tied_order.push("slave checksum");
        }
        if matches!(event, Event::Cycle { target, addr, .. } if *target >= Storage::X32Cartridge as u16 || self.all_grants && video::selects(*addr, false))
        {
            self.cycles.push((master, *event));
        }
    }

    fn apply(&mut self, storage: u16, apply: &Apply) {
        if storage == Storage::Cartridge as u16 || storage >= Storage::X32Cartridge as u16 {
            self.applies.push((storage, *apply));
        }
    }

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        if resource == crate::Resource::Cartridge as u16 && reservation.end.is_some() {
            self.cart_holds.push(*reservation);
        }
        if resource == crate::Resource::Main as u16 && reservation.end.is_some() {
            self.main_holds.push(*reservation);
        }
        if resource == crate::Resource::Main as u16
            && reservation.master == 0
            && reservation.seq == 17
            && reservation.grant.edge == 1512
        {
            self.tied_order.push("68000 start");
        }
        if self.all_grants
            || (100..107).contains(&reservation.seq)
            || (200..207).contains(&reservation.seq)
            || (resource == crate::Resource::PairBus as u16 && reservation.grant.edge == 1470)
        {
            self.reserves.push((resource, *reservation));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Infallible> {
        if let ProbeEvent::Insn {
            master: master @ (3 | 4),
            ..
        } = *event
        {
            self.sh_seen[usize::from(master - 3)] = true;
        }
        Flow::Continue
    }
}

#[test]
fn crossings_apply_and_resume_once_at_exclusive_cuts() {
    let mut md = machine(false, 1);
    // M writes X's COMM at 11 and resumes at 12. X reads the M latch at
    // 12 and resumes at 13. Changing M's latch after the post must change
    // the read; changing it after the effect must leave the reply intact.
    queue(&mut md, 0, 10, decode::COMM, Some(0x71));
    queue(&mut md, 3, 11, decode::CART, None);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 10);
    assert_eq!(md.machine.sys.slot.harness.port.blocked[0], None);
    assert!(audit.obs.applies.is_empty());
    run(&mut md, &mut audit, 11);
    assert_eq!(md.machine.sys.slot.harness.port.blocked[0], Some(100));
    assert_eq!(md.machine.sys.slot.island.port.latch, 0);
    run(&mut md, &mut audit, 12);
    assert_eq!(md.machine.sys.slot.island.port.latch, 0x71);
    assert_eq!(md.machine.sys.slot.island.port.blocked[0], Some(103));
    assert!(audit.obs.cycles.is_empty());

    md.machine.sys.slot.harness.port.latch = 0x83;
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    run(&mut md, &mut audit, 13);
    assert_eq!(md.machine.sys.slot.harness.port.result[0], Some(0x71));
    assert_eq!(md.machine.sys.slot.island.port.result[0], None);
    assert_eq!(
        audit
            .obs
            .applies
            .iter()
            .map(|(storage, a)| (*storage, a.at.edge, a.sampled))
            .collect::<Vec<_>>(),
        [
            (Storage::X32Comm as u16, 11, 0x71),
            (Storage::X32Cartridge as u16, 12, 0x83),
        ]
    );

    md.machine.sys.slot.harness.port.latch = 0x97;
    run(&mut md, &mut audit, 20);
    assert_eq!(md.machine.sys.slot.island.port.result[0], Some(0x83));
    assert_eq!(md.machine.sys.slot.island.port.blocked[0], None);
    assert_eq!(audit.obs.applies.len(), 2);
    assert_eq!(audit.obs.cycles.len(), 2);

    md.load(&mut slot).unwrap();
    let mut replay = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut replay, 13);
    md.machine.sys.slot.harness.port.latch = 0x97;
    run(&mut md, &mut replay, 20);
    assert_eq!(replay.obs.applies, audit.obs.applies[1..]);
    assert_eq!(replay.obs.cycles, audit.obs.cycles);
    assert_eq!(md.machine.sys.slot.island.port.result[0], Some(0x83));
}

#[test]
fn x_is_the_only_peer_start_bound_and_wins_same_edge_cart_select() {
    #[derive(Default)]
    struct Post(Option<CycleReq>);
    impl MdExt for Post {
        fn post_crossing(&mut self, req: CycleReq) -> Option<Access> {
            self.0 = Some(req);
            Some(Access::Posted)
        }
    }
    for reverse in [false, true] {
        let limits = driver::outward_limits::<M_MASTERS>(
            0,
            &[u64::MAX, 19, u64::MAX, u64::MAX],
            M_MASTERS,
            &FAST,
            40,
        );
        assert_eq!(limits[0], 19);

        let mut bound_fixture = machine(reverse, 1);
        queue(&mut bound_fixture, 0, 20, decode::CART, None);
        let mut post = Post::default();
        bound_fixture
            .machine
            .sys
            .slot
            .harness
            .port
            .run(limits, reverse, &mut post, || {});
        assert!(post.0.is_none(), "X prevents an M start at 20");
        let no_x =
            driver::outward_limits::<M_MASTERS>(0, &[u64::MAX; X_MASTERS], M_MASTERS, &FAST, 40);
        bound_fixture
            .machine
            .sys
            .slot
            .harness
            .port
            .run(no_x, reverse, &mut post, || {});
        assert_eq!(post.0.unwrap().request.edge, 20);

        let mut md = machine(reverse, 1);
        queue(&mut md, 0, 20, decode::CART, None);
        queue(&mut md, 4, 20, decode::CART, Some(0x4d));
        queue(&mut md, 2, 21, decode::COMM, Some(0x30));
        let mut trace = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut trace, 21);
        assert_eq!(
            md.machine.sys.slot.harness.transfers.records[0].phase(),
            RecordPhase::Granted
        );
        assert_eq!(
            md.machine.sys.slot.harness.transfers.records[0]
                .timing()
                .end,
            None
        );
        assert_eq!(
            md.machine.sys.slot.harness.transfers.records[4]
                .timing()
                .end,
            Some(22)
        );
        run(&mut md, &mut trace, 30);
        assert_eq!(md.machine.sys.slot.harness.port.result[0], Some(0x4d));
        let cart: Vec<_> = trace
            .obs
            .reserves
            .iter()
            .filter(|(resource, _)| *resource == Resource::Cartridge as u16)
            .map(|(_, r)| (r.master, r.grant.edge, r.end.unwrap().edge))
            .collect();
        assert_eq!(cart, [(4, 20, 22), (0, 22, 24)]);
        assert!(trace.obs.cycles.contains(&(
            2,
            Event::Cycle {
                seq: 102,
                target: Storage::X32Comm as u16,
                kind: CycleKind::Write,
                addr: decode::COMM,
                data: 0x30,
                status: top_bus::CycleStatus::Ok,
                request: 21,
                grant: 24,
                effect: 25,
                end: 26,
            }
        )));
    }
}

const PATHS: usize = 17;

#[derive(Default)]
pub(super) struct CountPlay(pub(super) RefCell<Vec<SchedulerPath>>);

impl CountPlay {
    fn hits(&self) -> [u32; PATHS] {
        let mut hits = [0; PATHS];
        for path in self.0.borrow().iter() {
            let i = match path {
                SchedulerPath::X32MWindow => 0,
                SchedulerPath::X32XWindow => 1,
                SchedulerPath::X32PeerBound => 2,
                SchedulerPath::X32MPost => 3,
                SchedulerPath::X32XPost => 4,
                SchedulerPath::X32InitiatorBlocked => 5,
                SchedulerPath::X32CartWait => 6,
                SchedulerPath::X32CartGrant => 7,
                SchedulerPath::X32MEffect => 8,
                SchedulerPath::X32XEffect => 9,
                SchedulerPath::X32MResume => 10,
                SchedulerPath::X32XResume => 11,
                SchedulerPath::X32BoardAdvance => 12,
                SchedulerPath::X32LocalGrant => 13,
                SchedulerPath::X32CartOpen => 14,
                SchedulerPath::X32Equality => 15,
                SchedulerPath::X32TargetCut => 16,
                _ => continue,
            };
            hits[i] += 1;
        }
        hits
    }
}

impl Exec for CountPlay {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = false;

    fn path_hit(&self, path: SchedulerPath) {
        self.0.borrow_mut().push(path);
    }

    fn observer(&mut self) -> Option<&mut Silent> {
        None
    }
    fn table_kind(&self) -> TableKind {
        Play.table_kind()
    }
    fn steps(&self) -> NonZeroU32 {
        Play.steps()
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

fn populate(md: &mut System<S32x>) {
    queue(md, 0, 21, decode::CART, None);
    follow_up(md, 0, 0x10);
    queue(md, 1, 23, decode::COMM, Some(0x19));
    queue(md, 2, 21, decode::COMM, Some(0x29));
    queue(md, 3, 21, decode::CART, Some(0x39));
    queue(md, 4, 21, decode::SDRAM, Some(0x49));
    queue(md, 5, 20, decode::COMM, None);
    follow_up(md, 5, 0x50);
    queue(md, 6, 40, decode::SDRAM, None);
}

#[test]
fn seeded_cuts_match_play_exact_audit_and_instrumented_play() {
    for reverse in [false, true] {
        let mut systems: Vec<_> = (1..=6).map(|id| machine(reverse, id)).collect();
        for system in &mut systems {
            populate(system);
        }
        let [play, exact, audit, counted, continuous, fast] = systems.as_mut_slice() else {
            unreachable!("six fixture systems");
        };
        let mut exact_exec = Inspect::trace(Trace::default(), TableKind::Exact);
        exact_exec.steps = NonZeroU32::MIN;
        let mut audit_exec = Inspect::trace(Trace::default(), TableKind::Audit);
        let mut fast_exec = Inspect::trace(Trace::default(), TableKind::Fast);
        let mut counted_exec = CountPlay::default();
        let mut cuts: Vec<_> = (19..=43).collect();
        let mut seed = 0x321f_e05c_u32;
        for _ in 0..64 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            cuts.push(44 + u64::from(seed % 8000));
        }
        cuts.sort_unstable();
        let last = *cuts.last().unwrap();
        run(continuous, &mut Play, last);
        for at in cuts {
            run(play, &mut Play, at);
            run(exact, &mut exact_exec, at);
            run(audit, &mut audit_exec, at);
            run(fast, &mut fast_exec, at);
            run(counted, &mut counted_exec, at);
            let expected = hash(exact);
            for (name, machine) in [
                ("Play", &mut *play),
                ("Audit", &mut *audit),
                ("observed Fast", &mut *fast),
                ("counted Play", &mut *counted),
            ] {
                assert_eq!(expected, hash(machine), "{name} at {at}, reverse={reverse}");
            }
            if at == 22 {
                let mut slot = play.slot();
                play.save(&mut slot).unwrap();
                play.load(&mut slot).unwrap();
            }
        }
        assert_eq!(hash(continuous), hash(play));
        assert_eq!(fast_exec.obs, exact_exec.obs);
        assert_eq!(audit_exec.obs, exact_exec.obs);
        assert_eq!(exact_exec.obs.cycles.len(), 9);
        let hits = counted_exec.hits();
        std::println!("reverse={reverse}: {hits:?}");
        assert!(hits.into_iter().all(|count| count > 0));
    }
}

#[test]
fn resource_rows_cover_cart_and_initiator_buses_independently() {
    check_resource_row_omissions::<false>();
    check_resource_row_omissions::<true>();
}

fn check_resource_row_omissions<const LINK: bool>() {
    let required = md::route_requirements().unwrap();
    let [fast, exact, audit] =
        [TableKind::Fast, TableKind::Exact, TableKind::Audit].map(S32xProfile::<LINK>::table);
    let omissions = [
        (Resource::Cartridge, 4),
        (Resource::CartridgeSave, 0),
        (Resource::PairBus, 5),
        (Resource::Comm, 1),
        (Resource::MasterSh2Private, MasterSlot::MasterDmac as u8),
        (Resource::SlaveSh2Private, MasterSlot::SlaveDmac as u8),
        (Resource::Sound, 1),
        (Resource::Main, 2),
        (Resource::Vdp, 0),
    ];
    let wired = [
        (Resource::MasterSh2Private, MasterSlot::SlaveSh2 as u8),
        (Resource::SlaveSh2Private, MasterSlot::MasterSh2 as u8),
    ];
    for (resource, omitted) in omissions
        .into_iter()
        .chain(wired.into_iter().filter(|_| LINK))
    {
        let mut rows: [u8; Resource::COUNT] = fast.touchers.try_into().unwrap();
        rows[resource as usize] &= !(1 << omitted);
        let rows = Box::leak(Box::new(rows));
        let bad = ResourceTable {
            touchers: rows,
            ..*fast
        };
        assert!(bad.closed(MASTERS));
        assert_eq!(
            decode::validate::<LINK>([&bad, exact, audit], required, decode::NEVER_REACH),
            Err(StateError::InvalidScalar),
            "{resource:?} lost master {omitted}"
        );
    }
}

#[test]
fn same_edge_samples_precede_ranked_writes() {
    let mut md = machine(false, 1);
    md.machine.sys.slot.island.port.latch = 7;
    queue(&mut md, 0, 20, decode::COMM, Some(9));
    queue(&mut md, 3, 20, decode::COMM, None);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 23);
    assert_eq!(md.machine.sys.slot.island.port.result[0], Some(7));
    assert_eq!(md.machine.sys.slot.island.port.latch, 9);
    assert_eq!(
        audit
            .obs
            .applies
            .iter()
            .map(|(_, event)| (event.class, event.sampled))
            .collect::<Vec<_>>(),
        [(top_bus::Class::Sample, 7), (top_bus::Class::Change, 9)]
    );
}

#[test]
fn md_cart_routes_share_the_composite_audit_streams() {
    let mut rom = vec![0; 0x400];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    rom[0x1b0..0x1bc].copy_from_slice(&[b'R', b'A', 0xf8, 0x20, 0, 0x20, 0, 1, 0, 0x20, 0, 0x3f]);
    let program = [
        0x13fc_u16, 1, 0x00a1, 0x30f1, // Enable SRAM
        0x13fc, 0x71, 0x0020, 1, // Write odd save lane
        0x1039, 0x0020, 1, // Read save lane
        0x3039, 0x00ff, 0, // Read work RAM
        0x60fe,
    ];
    for (out, word) in rom[0x200..].chunks_exact_mut(2).zip(program) {
        out.copy_from_slice(&word.to_be_bytes());
    }
    let mut md = System::power_on_serial(
        Board::EARLY_NTSC,
        rom.into_boxed_slice(),
        Box::new([]),
        NonZeroU64::MIN,
    )
    .unwrap();
    queue(&mut md, 3, 10, decode::CART, None);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 3_000);
    assert!(
        !audit
            .obs
            .applies
            .iter()
            .any(|(id, _)| *id == Storage::Cartridge as u16)
    );
    let cart = audit
        .obs
        .applies
        .iter()
        .filter(|(id, _)| *id == Storage::X32Cartridge as u16);
    for master in [0, 3] {
        assert!(
            cart.clone()
                .any(|(_, event)| event.source == top_bus::SourceId::Master(master))
        );
    }
    // The work RAM read after the save lane stays out of the stream.
    assert!(cart.clone().all(|(_, event)| event.addr != 0xff_0000));
    let save: Vec<_> = audit
        .obs
        .applies
        .iter()
        .filter(|(id, _)| *id == Storage::X32CartridgeSave as u16)
        .map(|(_, event)| (event.class, event.addr, event.sampled))
        .collect();
    assert_eq!(
        save,
        [
            (top_bus::Class::Change, 0x20_0001, 0x71),
            (top_bus::Class::Sample, 0x20_0001, 0x71),
        ]
    );
}

#[test]
fn an_older_cart_waiter_precedes_a_later_x_select() {
    let mut md = machine(true, 1);
    queue(&mut md, 3, 20, decode::CART, Some(0x30));
    queue(&mut md, 0, 21, decode::CART, Some(0x10));
    queue(&mut md, 4, 21, decode::CART, None);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 27);
    let cart: Vec<_> = audit
        .obs
        .reserves
        .iter()
        .filter(|(resource, _)| *resource == Resource::Cartridge as u16)
        .map(|(_, reservation)| (reservation.master, reservation.grant.edge))
        .collect();
    assert_eq!(cart, [(3, 20), (0, 22), (4, 24)]);
    assert_eq!(md.machine.sys.slot.island.port.result[1], Some(0x10));
}

fn reserved(trace: &Trace, resource: Resource) -> Vec<(u8, u64, Option<u64>)> {
    trace
        .reserves
        .iter()
        .filter(|(id, _)| *id == resource as u16)
        .map(|(_, r)| (r.master, r.grant.edge, r.end.map(|end| end.edge)))
        .collect()
}

fn applied(trace: &Trace) -> Vec<(u64, u8, top_bus::Class, u32)> {
    trace
        .applies
        .iter()
        .map(|(_, a)| (a.at.edge, a.order, a.class, a.sampled))
        .collect()
}

#[test]
fn a_resumed_sh_select_contends_with_the_68000_at_cycle_end() {
    for reverse in [false, true] {
        let mut md = machine(reverse, 1);
        queue(&mut md, 4, 20, decode::CART, Some(0x20));
        follow_up(&mut md, 4, 0x22);
        queue(&mut md, 0, 22, decode::CART, None);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 22);
        assert_eq!(
            reserved(&audit.obs, Resource::Cartridge),
            [(4, 20, Some(22))]
        );
        let mut slot = md.slot();
        md.save(&mut slot).unwrap();
        md.load(&mut slot).unwrap();
        run(&mut md, &mut audit, 27);
        assert_eq!(
            reserved(&audit.obs, Resource::Cartridge),
            [(4, 20, Some(22)), (4, 22, Some(24)), (0, 24, Some(26))],
            "reverse={reverse}",
        );
        assert_eq!(md.machine.sys.slot.harness.port.result[0], Some(0x22));
    }
}

#[test]
fn a_resumed_68000_start_contends_with_waiting_vdp_dma_at_cycle_end() {
    for reverse in [false, true] {
        let build = || {
            let mut md = machine(reverse, 1);
            queue(&mut md, 0, 20, decode::COMM, Some(0x20));
            follow_up(&mut md, 0, 0x22);
            queue(&mut md, 2, 21, decode::COMM, Some(0x21));
            md
        };
        let mut play = build();
        run(&mut play, &mut Play, 22);
        let mut paths = CountPlay::default();
        run(&mut play, &mut paths, 23);
        let post_and_grant: Vec<_> = paths
            .0
            .borrow()
            .iter()
            .filter_map(|path| match path {
                SchedulerPath::X32MPost => Some("post"),
                SchedulerPath::X32LocalGrant => Some("grant"),
                _ => None,
            })
            .collect();
        // Even when DMA wins by rank, the 68000 has to post before the grant.
        assert_eq!(post_and_grant, ["post", "grant"], "reverse={reverse}");

        let mut md = build();
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 27);
        let (first, second) = if reverse { (2, 0) } else { (0, 2) };
        assert_eq!(
            reserved(&audit.obs, Resource::Main),
            [
                (0, 20, Some(22)),
                (first, 22, Some(24)),
                (second, 24, Some(26))
            ],
            "reverse={reverse}",
        );
    }
}

#[test]
fn a_resumed_start_outranks_a_waiter_on_its_own_initiator_bus() {
    // The first cycle runs 20..22 and its master starts again at 22. The
    // other master has waited since 21. Each rank order below is the one
    // in which the resumed master wins, so a late start shows as a swap.
    for (resource, resumed, waiting, reverse) in [
        (Resource::Main, 2, 0, true),
        (Resource::PairBus, 3, 4, false),
        (Resource::PairBus, 4, 3, true),
    ] {
        let object = if resource == Resource::Main {
            decode::COMM
        } else {
            decode::SDRAM
        };
        let mut md = machine(reverse, 1);
        queue(&mut md, resumed, 20, object, Some(0x20));
        follow_up(&mut md, resumed, 0x22);
        queue(&mut md, waiting, 21, object, Some(0x21));
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 27);
        assert_eq!(
            reserved(&audit.obs, resource),
            [
                (resumed, 20, Some(22)),
                (resumed, 22, Some(24)),
                (waiting, 24, Some(26))
            ],
            "{resource:?}, reverse={reverse}",
        );
    }
}

#[test]
fn same_edge_changes_and_initiator_ties_follow_the_configured_rank() {
    use top_bus::Class::Change;
    for reverse in [false, true] {
        // Two initiator buses carry both writes to the edge 21. The later
        // change in tie order is the value that stands.
        let mut md = machine(reverse, 1);
        queue(&mut md, 0, 20, decode::COMM, Some(0x11));
        queue(&mut md, 3, 20, decode::COMM, Some(0x33));
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 23);
        let (expected, stands) = if reverse {
            ([(21, 3, Change, 0x33), (21, 0, Change, 0x11)], 0x11)
        } else {
            ([(21, 0, Change, 0x11), (21, 3, Change, 0x33)], 0x33)
        };
        assert_eq!(applied(&audit.obs), expected, "reverse={reverse}");
        assert_eq!(md.machine.sys.slot.island.port.latch, stands);

        // The 68000 and the VDP DMA request main at one edge. Rank names
        // the first holder. The bank bridge then takes main and sound.
        let mut md = machine(reverse, 1);
        queue(&mut md, 0, 30, decode::COMM, Some(0x10));
        queue(&mut md, 2, 30, decode::COMM, Some(0x20));
        queue(&mut md, 1, 34, decode::COMM, None);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 40);
        let (first, second, read) = if reverse { (2, 0, 0x10) } else { (0, 2, 0x20) };
        assert_eq!(
            reserved(&audit.obs, Resource::Main),
            [
                (first, 30, Some(32)),
                (second, 32, Some(34)),
                (1, 34, Some(36))
            ],
            "reverse={reverse}"
        );
        assert_eq!(reserved(&audit.obs, Resource::Sound), [(1, 34, Some(36))]);
        assert!(reserved(&audit.obs, Resource::PairBus).is_empty());
        assert_eq!(md.machine.sys.slot.harness.port.result[1], Some(read));
    }
}

fn staggered_comm(id: u64) -> System<S32x> {
    let mut md = machine(false, id);
    md.machine.sys.slot.island.port.latch = 0x07;
    // The slow write is granted at 10. Its change is due at 13, where it
    // meets a one-tick read granted at 12.
    queue(&mut md, 0, 10, decode::SLOW | decode::COMM, Some(0x51));
    queue(&mut md, 3, 12, decode::COMM, None);
    queue(&mut md, 4, 13, decode::COMM, None);
    queue(&mut md, 2, 11, decode::COMM, Some(0x62));
    md
}

#[test]
fn staggered_multi_tick_cycles_keep_their_own_effect_and_end_edges() {
    use top_bus::Class::{Change, Sample};
    let mut md = staggered_comm(1);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    // The effect at 13 stays pending across the events at 11 and 12.
    run(&mut md, &mut audit, 13);
    assert_eq!(md.machine.sys.slot.island.port.latch, 0x07);
    assert!(audit.obs.applies.is_empty());
    run(&mut md, &mut audit, 14);
    assert_eq!(md.machine.sys.slot.island.port.latch, 0x51);
    assert_eq!(
        applied(&audit.obs),
        [(13, 3, Sample, 0x07), (13, 0, Change, 0x51)]
    );
    assert_eq!(md.machine.sys.slot.island.port.blocked[0], Some(103));
    // Reload with one cycle between its effect and its end.
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    md.load(&mut slot).unwrap();
    run(&mut md, &mut audit, 15);
    assert_eq!(md.machine.sys.slot.island.port.result[0], Some(0x07));
    assert_eq!(md.machine.sys.slot.harness.port.blocked[0], Some(100));
    run(&mut md, &mut audit, 16);
    assert_eq!(md.machine.sys.slot.harness.port.result[0], Some(0x51));
    run(&mut md, &mut audit, 25);
    assert_eq!(
        applied(&audit.obs),
        [
            (13, 3, Sample, 0x07),
            (13, 0, Change, 0x51),
            (15, 4, Sample, 0x51),
            (16, 2, Change, 0x62),
        ]
    );
    // A waiter takes its bus at the edge that releases it, and no earlier.
    assert_eq!(
        reserved(&audit.obs, Resource::Main),
        [(0, 10, Some(15)), (2, 15, Some(17))]
    );
    assert_eq!(
        reserved(&audit.obs, Resource::PairBus),
        [(3, 12, Some(14)), (4, 14, Some(16))]
    );
    assert_eq!(md.machine.sys.slot.island.port.result[1], Some(0x51));
    assert_eq!(md.machine.sys.slot.harness.port.result[2], Some(0x62));

    let mut uncut = staggered_comm(2);
    run(&mut uncut, &mut Play, 25);
    assert_eq!(hash(&mut uncut), hash(&mut md));
}

#[test]
fn a_long_cartridge_hold_keeps_both_waiting_initiators() {
    let build = |id| {
        let mut md = machine(false, id);
        queue(&mut md, 3, 10, decode::SLOW | decode::CART, Some(0x77));
        queue(&mut md, 0, 11, decode::CART, None);
        queue(&mut md, 4, 12, decode::CART, Some(0x44));
        queue(&mut md, 2, 14, decode::COMM, Some(5));
        md
    };
    let mut md = build(1);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 13);
    assert_eq!(md.machine.sys.slot.harness.port.latch, 0);
    run(&mut md, &mut audit, 15);
    assert_eq!(md.machine.sys.slot.harness.port.latch, 0x77);
    // The 68000 holds main, open, from 11. The slave still waits for pair.
    assert_eq!(reserved(&audit.obs, Resource::Main), [(0, 11, None)]);
    assert_eq!(
        reserved(&audit.obs, Resource::Cartridge),
        [(3, 10, Some(15))]
    );
    assert_eq!(
        md.machine.sys.slot.harness.transfers.records[4].phase(),
        RecordPhase::Posted
    );
    run(&mut md, &mut audit, 30);
    assert_eq!(
        reserved(&audit.obs, Resource::Cartridge),
        [(3, 10, Some(15)), (0, 15, Some(17)), (4, 17, Some(19))]
    );
    assert_eq!(
        reserved(&audit.obs, Resource::Main),
        [(0, 11, None), (0, 11, Some(17)), (2, 17, Some(19))]
    );
    assert_eq!(
        reserved(&audit.obs, Resource::PairBus),
        [
            (3, 10, None),
            (3, 10, Some(15)),
            (4, 15, None),
            (4, 15, Some(19))
        ]
    );
    assert_eq!(md.machine.sys.slot.harness.port.result[0], Some(0x77));
    assert_eq!(md.machine.sys.slot.harness.port.latch, 0x44);
    assert_eq!(md.machine.sys.slot.island.port.latch, 5);
    // One grant per cycle on each arbiter, however long the wait.
    assert_eq!(
        audit.counters.buses[crate::ArbiterId::Pair as usize].grants,
        2
    );
    assert_eq!(
        audit.counters.buses[crate::ArbiterId::Cartridge as usize].grants,
        3
    );
    // One wait per visited edge: the slave for pair at 12..=14, the DMA
    // for main at 14..=16, and an open cart cycle at 11..=14 and 16.
    let waits = audit.counters.buses.map(|bus| bus.waits);
    assert_eq!(waits[crate::ArbiterId::Pair as usize], 3);
    assert_eq!(waits[crate::ArbiterId::Main as usize], 3);
    assert_eq!(waits[crate::ArbiterId::Cartridge as usize], 5);

    let mut uncut = build(2);
    run(&mut uncut, &mut Play, 30);
    assert_eq!(hash(&mut uncut), hash(&mut md));
}

#[test]
fn every_cut_through_both_apertures_matches_exact_and_reloads() {
    fn populate(md: &mut System<S32x>) {
        queue(md, 0, 10, decode::SLOW | decode::COMM, Some(0x51));
        queue(md, 1, 12, decode::SLOW | decode::CART, None);
        queue(md, 2, 11, decode::COMM, Some(0x62));
        queue(md, 3, 12, decode::COMM, None);
        queue(md, 4, 13, decode::SLOW | decode::CART, Some(0x44));
        queue(md, 5, 13, decode::SDRAM, Some(0x35));
        queue(md, 6, 14, decode::SLOW | decode::SDRAM, None);
    }
    for reverse in [false, true] {
        let mut systems: Vec<_> = (1..=5).map(|id| machine(reverse, id)).collect();
        for system in &mut systems {
            populate(system);
        }
        let [play, exact, audit, reloaded, continuous] = systems.as_mut_slice() else {
            unreachable!("five fixture systems");
        };
        let mut exact_exec = Inspect::trace(Trace::default(), TableKind::Exact);
        exact_exec.steps = NonZeroU32::MIN;
        let mut audit_exec = Inspect::trace(Trace::default(), TableKind::Audit);
        run(continuous, &mut Play, 70);
        for at in 9..=70 {
            run(play, &mut Play, at);
            run(exact, &mut exact_exec, at);
            run(audit, &mut audit_exec, at);
            run(reloaded, &mut Play, at);
            let mut slot = reloaded.slot();
            reloaded.save(&mut slot).unwrap();
            reloaded.load(&mut slot).unwrap();
            let expected = hash(exact);
            for (name, machine) in [
                ("Play", &mut *play),
                ("Audit", &mut *audit),
                ("reloaded Play", &mut *reloaded),
            ] {
                assert_eq!(expected, hash(machine), "{name} at {at}, reverse={reverse}");
            }
        }
        assert_eq!(hash(continuous), hash(play));
        assert_eq!(audit_exec.obs, exact_exec.obs);
        assert_eq!(exact_exec.obs.cycles.len(), 7);
        for port in [
            &play.machine.sys.slot.harness.port.result[..],
            &play.machine.sys.slot.island.port.result,
        ] {
            assert!(port.iter().all(Option::is_some));
        }
    }
}

#[test]
fn a_probe_stop_leaves_crossing_phases_at_the_cut_pending() {
    #[derive(Clone)]
    struct StopAt(u32);
    impl top_core::Rewind for StopAt {
        type Mark = Self;

        fn mark(&mut self) -> Self {
            self.clone()
        }
        fn rewind(&mut self, to: &Self) {
            self.clone_from(to);
        }
    }

    impl Observer for StopAt {
        const ENABLED: bool = true;
        type Reason = Vec<crate::RuleMatch<()>>;

        fn event(&mut self, _: u8, _: &Event) {}
        fn apply(&mut self, _: u16, _: &Apply) {}

        fn probe(&mut self, event: &ProbeEvent, resumed: bool) -> Flow<Self::Reason> {
            if resumed || self.0 == 0 || !matches!(event, ProbeEvent::Before { master: 0, .. }) {
                return Flow::Continue;
            }
            self.0 -= 1;
            if self.0 == 0 {
                Flow::Stop(vec![crate::RuleMatch {
                    rule_id: 0,
                    reason: (),
                }])
            } else {
                Flow::Continue
            }
        }
    }
    let stop = |md: &mut System<S32x>| {
        let mut exec = Inspect::trace(StopAt(9), TableKind::Audit);
        let mut recovery = md.slot();
        md.save(&mut recovery).unwrap();
        let mark = crate::run::RunMark::take(&mut exec);
        let table = S32x::table(TableKind::Audit);
        let from = md.cut().edge;
        let mut run = Execution::new(&mut exec, 100_000, table);
        run.with_matches();
        S32x::run(&mut md.machine.sys, &mut run, from);
        let cut = run.finish().hits[0].cut;
        md.load(&mut recovery).unwrap();
        mark.restore(&mut exec);
        let mut retained = Execution::new(&mut exec, cut.edge, table);
        S32x::run(&mut md.machine.sys, &mut retained, from);
        md.machine.set_cut(cut);
        cut.edge
    };
    let cut = stop(&mut machine(false, 1));

    let build = |id| {
        let mut md = machine(false, id);
        // One effect and one post fall on the cut.
        queue(&mut md, 0, cut - 1, decode::CART, None);
        queue(&mut md, 3, cut, decode::COMM, Some(0x5a));
        queue(&mut md, 4, cut - 1, decode::CART, Some(0x2b));
        md
    };
    let mut md = build(2);
    assert_eq!(stop(&mut md), cut);
    let sys = &md.machine.sys;
    // The slave's write is due at the cut. The 68000 waits behind it.
    assert_eq!(
        sys.slot.harness.transfers.records[4].pending_effect(),
        Some(cut)
    );
    assert_eq!(sys.slot.harness.port.latch, 0);
    assert_eq!(
        sys.slot.harness.transfers.records[0].phase(),
        RecordPhase::Granted
    );
    assert_eq!(sys.slot.harness.transfers.records[0].timing().end, None);
    assert_eq!(sys.slot.island.port.blocked[0], None);
    assert_eq!(sys.slot.island.port.queued[0].unwrap().request.edge, cut);

    run(&mut md, &mut Play, cut + 8);
    let sys = &md.machine.sys;
    assert_eq!(sys.slot.harness.port.result[0], Some(0x2b));
    assert_eq!(sys.slot.island.port.latch, 0x5a);
    let mut uncut = build(3);
    run(&mut uncut, &mut Play, cut + 8);
    assert_eq!(hash(&mut uncut), hash(&mut md));
}

#[test]
fn load_rejects_crossing_state_the_driver_cannot_produce() {
    use top_bus::{Timing, Transaction};
    type Damage = fn(&mut S32xMachine);
    // At 12 the 68000's slow COMM write is granted with its effect at 13.
    // The slave's cartridge read has its result and ends at 12. The VDP
    // DMA request is still queued.
    let build = || {
        let mut md = machine(false, 1);
        queue(&mut md, 0, 10, decode::SLOW | decode::COMM, Some(1));
        queue(&mut md, 4, 10, decode::CART, None);
        queue(&mut md, 2, 40, decode::COMM, None);
        run(&mut md, &mut Play, 12);
        md
    };
    let mut md = build();
    let sys = &md.machine.sys;
    assert_eq!(
        sys.slot.harness.transfers.records[0].pending_effect(),
        Some(13)
    );
    assert_eq!(
        sys.slot.harness.transfers.records[4].phase(),
        RecordPhase::Effected
    );
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    md.load(&mut slot).unwrap();

    let cases: [(&str, Damage); 10] = [
        ("lost retry token", |sys| {
            sys.slot.harness.port.blocked[0] = None;
        }),
        ("foreign retry token", |sys| {
            sys.slot.harness.port.blocked[0] = Some(999);
        }),
        ("start too late for the longest cycle", |sys| {
            sys.slot.harness.port.queued[2].as_mut().unwrap().request = Time::md(u64::MAX - 3);
        }),
        ("request queued behind its own cycle", |sys| {
            sys.slot.harness.port.queued[0] = Some(*sys.slot.harness.transfers.records[0].req());
        }),
        ("record in another master's slot", |sys| {
            sys.slot.harness.transfers.records[1] = sys.slot.harness.transfers.records[0];
            sys.slot.harness.transfers.records[0] = Transaction::default();
            sys.slot.harness.port.blocked[1] = sys.slot.harness.port.blocked[0].take();
        }),
        ("two holders of main", |sys| {
            let req = sys.slot.harness.port.queued[2].take().unwrap();
            let mut record = Transaction::posted(CycleReq {
                request: Time::md(11),
                ..req
            });
            let timing = decode::timing(decode::route(&req).unwrap(), 11, 11);
            assert!(record.grant(Storage::X32Comm as u16, timing, 1));
            sys.slot.harness.port.blocked[2] = Some(req.seq);
            sys.slot.harness.transfers.records[2] = record;
        }),
        ("another object's latched target", |sys| {
            let mut record = Transaction::posted(*sys.slot.harness.transfers.records[0].req());
            let timing = sys.slot.harness.transfers.records[0].timing();
            assert!(record.grant(Storage::X32Sdram as u16, timing, 1));
            sys.slot.harness.transfers.records[0] = record;
        }),
        ("effect before the route's lead", |sys| {
            let mut record = Transaction::posted(*sys.slot.harness.transfers.records[0].req());
            let timing = Timing {
                effect: Some(12),
                end: Some(14),
                ..sys.slot.harness.transfers.records[0].timing()
            };
            assert!(record.grant(Storage::X32Comm as u16, timing, 1));
            sys.slot.harness.transfers.records[0] = record;
        }),
        ("end off the route's hold", |sys| {
            let mut record = Transaction::posted(*sys.slot.harness.transfers.records[0].req());
            let timing = Timing {
                end: Some(14),
                ..sys.slot.harness.transfers.records[0].timing()
            };
            assert!(record.grant(Storage::X32Comm as u16, timing, 1));
            sys.slot.harness.transfers.records[0] = record;
        }),
        ("open wait off the cartridge", |sys| {
            let mut record = Transaction::posted(*sys.slot.harness.transfers.records[0].req());
            let timing = Timing {
                effect: None,
                end: None,
                ..sys.slot.harness.transfers.records[0].timing()
            };
            assert!(record.grant(Storage::X32Comm as u16, timing, 1));
            sys.slot.harness.transfers.records[0] = record;
        }),
    ];
    for (name, damage) in cases {
        let mut md = build();
        damage(&mut md.machine.sys);
        let mut slot = md.slot();
        md.save(&mut slot).unwrap();
        assert_eq!(md.load(&mut slot), Err(StateError::InvalidScalar), "{name}");
    }
}

#[test]
fn load_rejects_slot_and_record_state_outside_the_protocol() {
    use top_bus::{SampleAt, Timing, Transaction};
    type Damage = fn(&mut S32xMachine);
    // The queued VDP DMA request, recast as a follow-up in the same slot.
    fn follow(sys: &mut S32xMachine, change: fn(&mut CycleReq)) {
        let mut req = CycleReq {
            seq: 202,
            request: Time::md(0),
            ..sys.slot.harness.port.queued[2].unwrap()
        };
        change(&mut req);
        sys.slot.harness.port.follow_up[2] = Some(req);
    }
    fn regrant(sys: &mut S32xMachine, timing: Timing, charged: u32) {
        let mut record = Transaction::posted(*sys.slot.harness.transfers.records[0].req());
        assert!(record.grant(Storage::X32Comm as u16, timing, charged));
        sys.slot.harness.transfers.records[0] = record;
    }
    let cases: [(&str, Damage); 13] = [
        ("well-formed follow-up", |sys| follow(sys, |_| {})),
        ("lost retry token on X", |sys| {
            sys.slot.island.port.blocked[1] = None;
        }),
        ("request queued in another master's slot", |sys| {
            sys.slot.harness.port.queued[1] = sys.slot.harness.port.queued[2].take();
        }),
        ("queued request without a route", |sys| {
            sys.slot.harness.port.queued[2].as_mut().unwrap().addr = decode::SDRAM;
        }),
        ("follow-up behind no request", |sys| {
            follow(sys, |req| req.master = 1);
            sys.slot.harness.port.follow_up[1] = sys.slot.harness.port.follow_up[2].take();
        }),
        ("follow-up with its predecessor's token", |sys| {
            follow(sys, |req| req.seq = 102);
        }),
        ("follow-up in another master's slot", |sys| {
            follow(sys, |req| req.master = 0);
        }),
        ("follow-up with an edge before its receipt", |sys| {
            follow(sys, |req| req.request = Time::md(40));
        }),
        ("follow-up without a route", |sys| {
            follow(sys, |req| req.addr = decode::SDRAM);
        }),
        ("abandoned cycle", |sys| {
            assert_eq!(sys.slot.harness.transfers.records[0].abandon(), Some(15));
        }),
        ("posted start too late for the longest cycle", |sys| {
            let req = CycleReq {
                request: Time::md(u64::MAX - 3),
                ..sys.slot.harness.port.queued[2].take().unwrap()
            };
            sys.slot.harness.port.blocked[2] = Some(req.seq);
            sys.slot.harness.transfers.records[2] = Transaction::posted(req);
        }),
        ("two charges for one grant", |sys| {
            regrant(sys, sys.slot.harness.transfers.records[0].timing(), 2);
        }),
        ("in-cycle sample the seam never grants", |sys| {
            let timing = Timing {
                sample: SampleAt::At(12),
                ..sys.slot.harness.transfers.records[0].timing()
            };
            regrant(sys, timing, 1);
        }),
    ];
    for (name, damage) in cases {
        // The cut of the test above: the 68000's slow COMM write is granted
        // at 10, the slave's cartridge read ends at 12, the DMA is queued.
        let mut md = machine(false, 1);
        queue(&mut md, 0, 10, decode::SLOW | decode::COMM, Some(1));
        queue(&mut md, 4, 10, decode::CART, None);
        queue(&mut md, 2, 40, decode::COMM, None);
        run(&mut md, &mut Play, 12);
        damage(&mut md.machine.sys);
        let mut slot = md.slot();
        md.save(&mut slot).unwrap();
        let expected = if name.starts_with("well-formed") {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        };
        assert_eq!(md.load(&mut slot), expected, "{name}");
    }
}

#[test]
fn the_md_board_completes_no_cartridge_cycle_early() {
    // ADR-0012: no cartridge access is eligible for lookahead here. The
    // same program on the plain machine uses it for its ROM fetches.
    let rom = || {
        let mut rom = vec![0; 0x200];
        rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
        rom[0x100..0x102].copy_from_slice(&[0x60, 0xfe]);
        rom.into_boxed_slice()
    };
    let cut = Time::md(100_000);
    let mut plain =
        System::<crate::Md>::power_on(Board::EARLY_NTSC, rom(), Box::new([]), NonZeroU64::MIN)
            .unwrap();
    let mut fast = Inspect::trace(Trace::default(), TableKind::Fast);
    assert!(matches!(
        plain.run_until(&mut fast, cut, &mut plain.slot()),
        RunOutcome::Reached(_)
    ));
    let plain_main = fast.counters.masters[0];
    assert!(plain_main.lookahead > 0);

    let mut md = machine(false, 2);
    queue(&mut md, 3, 50_000, decode::CART, None);
    let mut fast = Inspect::trace(Trace::default(), TableKind::Fast);
    run(&mut md, &mut fast, cut.edge);
    let main = fast.counters.masters[0];
    assert_eq!(main.cycles, plain_main.cycles);
    assert_eq!(main.lookahead, 0);
}

#[test]
fn construction_refuses_a_table_that_is_not_closed() {
    let required = md::route_requirements().unwrap();
    // The 68000 touches the cartridge with every SH master. Its bound
    // must therefore include them.
    let mut influencers = FAST.influencers;
    influencers[0] = M_MASK;
    let open = ResourceTable {
        influencers,
        ..FAST
    };
    assert!(!open.closed(MASTERS));
    assert_eq!(
        decode::validate::<false>([&FAST, &EXACT, &open], required, decode::NEVER_REACH),
        Err(StateError::InvalidScalar)
    );
    assert_eq!(
        decode::validate::<false>([&FAST, &EXACT, &AUDIT], required, decode::NEVER_REACH),
        Ok(())
    );
}

#[test]
fn construction_rejects_a_route_declared_never_reachable() {
    let mut never = decode::NEVER_REACH;
    never[usize::from(MasterSlot::SlaveSh2 as u8)] |= decode::CART_BUS;
    assert_eq!(
        decode::validate::<false>(
            [&FAST, &EXACT, &AUDIT],
            md::route_requirements().unwrap(),
            never
        ),
        Err(StateError::InvalidScalar)
    );
}

#[test]
fn sci_profile_governs_rows_and_saved_wiring() {
    for kind in [TableKind::Fast, TableKind::Audit] {
        let wired = S32xProfile::<true>::table(kind);
        let unwired = S32x::table(kind);
        for (resource, cpu, peer, dma) in [
            (
                Resource::MasterSh2Private,
                MasterSlot::MasterSh2,
                MasterSlot::SlaveSh2,
                MasterSlot::MasterDmac,
            ),
            (
                Resource::SlaveSh2Private,
                MasterSlot::SlaveSh2,
                MasterSlot::MasterSh2,
                MasterSlot::SlaveDmac,
            ),
        ] {
            let local = (1 << cpu as u8) | (1 << dma as u8);
            assert_eq!(unwired.touchers(resource), local);
            assert_eq!(wired.touchers(resource), local | (1 << peer as u8));
        }
    }
    let required = md::route_requirements().unwrap();
    for tables in [
        [&FAST, &WIRED_EXACT, &WIRED_AUDIT],
        [&WIRED_FAST, &WIRED_EXACT, &AUDIT],
    ] {
        assert_eq!(
            decode::validate::<true>(tables, required, decode::NEVER_REACH),
            Err(StateError::InvalidScalar)
        );
    }
    let machine = machine_profile::<true>(false, 1);
    let mut image = S32xProfile::<true>::scalar_seed(&machine.machine.sys);
    let config = machine.machine.sys.config();
    assert!(S32xMachine::<true>::validate(&image, config).is_ok());
    image.pair.sci_link = false;
    assert_eq!(
        S32xMachine::<true>::validate(&image, config),
        Err(StateError::InvalidScalar)
    );
    // Reject a cross-profile image at the table fingerprint in the envelope,
    // before decoding its SCI scalar.
    let mut unwired = machine_profile::<false>(false, 1);
    let form = top_state::Form::Positional;
    let mut bytes = vec![0; top_state::size_bound(&machine.machine)];
    let (mut src, _) = machine.hash_tools();
    let (mut dst, _) = unwired.hash_tools();
    top_state::encode(&machine.machine, form, &mut bytes, &mut src).unwrap();
    assert_eq!(
        top_state::decode(&mut unwired.machine, form, &bytes, &mut dst),
        Err(StateError::Layout)
    );
}

#[test]
fn serial_table_fingerprints_are_pinned() {
    assert_eq!(
        [FAST, EXACT, AUDIT].map(|table| table.fingerprint()),
        [
            0x9626_24f5_906b_81f6,
            0x6ff1_c887_5823_e406,
            0x4800_1f74_4b30_7422,
        ]
    );
    assert_eq!(
        [WIRED_FAST, WIRED_EXACT, WIRED_AUDIT].map(|table| table.fingerprint()),
        [
            0x8311_2d71_3a8a_b3dd,
            0x72d8_dc2c_e020_dfe2,
            0x5701_1d9b_bcb2_9b59,
        ]
    );
}

#[test]
fn crossing_effect_is_observed_between_board_windows() {
    let mut md = machine(false, 1);
    queue(&mut md, 4, 1_000, decode::COMM, Some(0x20));
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut md, &mut audit, 5_000);
    let applies = &audit.obs.applies;
    let crossing = applies
        .iter()
        .position(|(id, apply)| *id == Storage::X32Comm as u16 && apply.at.edge == 1_001)
        .unwrap();
    let board_cart = |(id, apply): &(u16, Apply)| {
        *id == Storage::X32Cartridge as u16 && apply.source == top_bus::SourceId::Master(0)
    };
    assert!(applies[..crossing].iter().any(board_cart));
    assert!(applies[crossing + 1..].iter().any(board_cart));
}

#[test]
fn a_device_stop_inside_a_window_blocks_crossing_discovery() {
    let mut rom = vec![0; 0x100];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    store(&mut rom, 0xc0_0004, 0x8104, true);
    store(&mut rom, 0xc0_0004, 0x8c80, true); // Unsupported fast H32 clock.
    emit(&mut rom, &[0x60fe]);
    let build = || {
        System::power_on_serial(
            Board::EARLY_NTSC,
            rom.clone().into(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let target = Time::md(10_000);
    let mut md = build();
    let RunOutcome::DeviceStopped {
        cut, ref errors, ..
    } = md.run_until(&mut Play, target, &mut md.slot())
    else {
        panic!("unsupported video clock must stop the board");
    };
    assert!(cut.edge > 3 && cut.edge + 2 < target.edge);

    let with_crossings = || {
        let mut md = build();
        queue(&mut md, 3, cut.edge - 3, decode::COMM, Some(0x10));
        queue(&mut md, 4, cut.edge + 2, decode::CART, Some(0x20));
        md
    };
    let mut md = with_crossings();
    let mut paths = CountPlay::default();
    assert_eq!(
        md.run_until(&mut paths, target, &mut md.slot()),
        RunOutcome::DeviceStopped {
            cut,
            errors: errors.clone(),
            stops: vec![]
        }
    );
    // Both passes post the first crossing and stop before the second.
    assert_eq!(
        paths
            .0
            .borrow()
            .iter()
            .filter(|path| matches!(path, SchedulerPath::X32XPost))
            .count(),
        2
    );
    let mut reference = with_crossings();
    run(&mut reference, &mut Play, cut.edge);
    assert_eq!(hash(&mut md), hash(&mut reference));

    // A start on the stop edge itself stays queued, as at any other cut.
    let on_the_cut = || {
        let mut md = build();
        queue(&mut md, 4, cut.edge, decode::CART, Some(0x20));
        md
    };
    let mut md = on_the_cut();
    let mut paths = CountPlay::default();
    assert_eq!(
        md.run_until(&mut paths, target, &mut md.slot()),
        RunOutcome::DeviceStopped {
            cut,
            errors: errors.clone(),
            stops: vec![]
        }
    );
    // Neither pass posts it.
    assert!(
        !paths
            .0
            .borrow()
            .iter()
            .any(|path| matches!(path, SchedulerPath::X32XPost))
    );
    assert_eq!(md.machine.sys.slot.island.port.blocked[1], None);
    let mut reference = on_the_cut();
    run(&mut reference, &mut Play, cut.edge);
    assert_eq!(hash(&mut md), hash(&mut reference));
}

#[test]
fn receipts_at_one_edge_leave_in_the_configured_rank() {
    for reverse in [false, true] {
        let mut md = machine(reverse, 1);
        queue(&mut md, 0, 20, decode::COMM, Some(0x20));
        queue(&mut md, 4, 20, decode::SDRAM, Some(0x40));
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut md, &mut audit, 23);
        let ended: Vec<_> = audit.obs.cycles.iter().map(|(master, _)| *master).collect();
        assert_eq!(ended, if reverse { [4, 0] } else { [0, 4] });
    }
}

#[test]
fn the_state_image_and_hash_cover_slots_follow_ups_and_records() {
    type Change = fn(&mut S32xMachine);
    // At 21 both first cycles are granted and both follow-ups are pending.
    let build = || {
        let mut md = machine(false, 1);
        queue(&mut md, 0, 20, decode::COMM, Some(0x20));
        follow_up(&mut md, 0, 0x22);
        queue(&mut md, 4, 20, decode::SDRAM, Some(0x40));
        follow_up(&mut md, 4, 0x44);
        run(&mut md, &mut Play, 21);
        md
    };
    let mut md = build();
    let at_cut = hash(&mut md);
    let changes: [(&str, Change); 6] = [
        ("M latch", |sys| sys.slot.harness.port.latch ^= 1),
        ("X latch", |sys| sys.slot.island.port.latch ^= 1),
        ("SDRAM", |sys| sys.slot.island.sdram_fixture ^= 1),
        ("M follow-up", |sys| {
            sys.slot.harness.port.follow_up[0] = None;
        }),
        ("X follow-up", |sys| {
            sys.slot.island.port.follow_up[1] = None;
        }),
        ("transfer record", |sys| {
            sys.slot.harness.transfers.records[0] = top_bus::Transaction::default();
        }),
    ];
    for (name, change) in changes {
        let mut other = build();
        change(&mut other.machine.sys);
        assert_ne!(hash(&mut other), at_cut, "{name}");
    }

    // After the follow-ups were released, the slot and the positional
    // image each bring them back.
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    let (mut scratch, _) = md.hash_tools();
    let mut image = vec![0; top_state::size_bound(&md.machine)];
    let form = top_state::Form::Positional;
    top_state::encode(&md.machine, form, &mut image, &mut scratch).unwrap();
    run(&mut md, &mut Play, 30);
    let end = hash(&mut md);
    assert_eq!(md.machine.sys.slot.island.port.latch, 0x22);
    assert_eq!(md.machine.sys.slot.island.sdram_fixture, 0x44);
    assert_eq!(md.machine.sys.slot.harness.port.follow_up[0], None);
    md.load(&mut slot).unwrap();
    assert_eq!(hash(&mut md), at_cut);
    run(&mut md, &mut Play, 30);
    assert_eq!(hash(&mut md), end);
    // Decode through scratch scalars taken from the advanced machine.
    let (mut scratch, _) = md.hash_tools();
    top_state::decode(&mut md.machine, form, &image, &mut scratch).unwrap();
    assert_eq!(hash(&mut md), at_cut);
    run(&mut md, &mut Play, 30);
    assert_eq!(hash(&mut md), end);
}

fn emit(rom: &mut Vec<u8>, words: &[u16]) {
    rom.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

/// MOVE.W or MOVE.B of an immediate to an absolute long address.
fn store(rom: &mut Vec<u8>, address: u32, value: u16, word: bool) {
    let [a, b, c, d] = address.to_be_bytes();
    let (high, low) = (u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]));
    emit(rom, &[if word { 0x33fc } else { 0x13fc }, value, high, low]);
}

fn board_digest(board: &MdMachine) -> Vec<u64> {
    let mut scalars = board.seed();
    board.save_scalars(&mut scalars);
    let mut digest = Vec::new();
    MdMachine::scalar_instances(&scalars, |_, _, hash| digest.push(hash));
    board.blocks(|block| digest.push(top_state::xxh64(0, block.bytes())));
    digest
}

#[test]
fn the_board_between_crossings_is_the_plain_machine() {
    // Both CPUs run. The Z80 reads the cartridge through its bank window:
    // LD HL,$1000 / LD A,($8000) / INC (HL) / JR back to the read.
    let mut rom = vec![0; 0x100];
    rom[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 1, 0]);
    // Hold the Z80, wait for the grant, load its program and release it.
    store(&mut rom, 0x00a1_1100, 0x100, true);
    store(&mut rom, 0x00a1_1200, 0x100, true);
    // MOVE.W $A11100,D0 / BTST #8,D0 / BNE.S back to the read.
    emit(&mut rom, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    let z80 = [0x21, 0x00, 0x10, 0x3a, 0x00, 0x80, 0x34, 0x18, 0xfa];
    for (offset, byte) in (0_u32..).zip(z80) {
        store(&mut rom, 0x00a0_0000 + offset, byte, false);
    }
    store(&mut rom, 0x00a1_1100, 0, true);
    // ADDQ.W #1,$FF0000 / BRA.S back to it.
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f8]);
    for reverse in [false, true] {
        let board = Board {
            reverse_priority: reverse,
            ..Board::EARLY_NTSC
        };
        let mut plain =
            System::<crate::Md>::power_on(board, rom.clone().into(), Box::new([]), NonZeroU64::MIN)
                .unwrap();
        let mut md = System::power_on_serial(
            board,
            rom.clone().into(),
            Box::new([]),
            NonZeroU64::new(2).unwrap(),
        )
        .unwrap();
        let mut seed = 0x9e37_79b9_u32;
        let mut next = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed >> 8
        };
        let (mut at, mut crossings) = (0, 0);
        for _ in 0..200 {
            // Every idle slot starts a crossing at a seeded edge, so the
            // board's windows end at edges its own program does not choose.
            for master in 0..7_u8 {
                let i = usize::from(master);
                let sys = &md.machine.sys;
                let (queued, blocked) = if i < M_MASTERS {
                    (
                        sys.slot.harness.port.queued[i],
                        sys.slot.harness.port.blocked[i],
                    )
                } else {
                    let i = i - M_MASTERS;
                    (
                        sys.slot.island.port.queued[i],
                        sys.slot.island.port.blocked[i],
                    )
                };
                if queued.is_some() || blocked.is_some() {
                    continue;
                }
                let object = match next() % 3 {
                    0 => decode::CART,
                    2 if i >= M_MASTERS => decode::SDRAM,
                    _ => decode::COMM,
                };
                let addr = object | if next() & 1 == 0 { 0 } else { decode::SLOW };
                let write = (next() & 1 == 0).then(&mut next);
                let edge = at + u64::from(next() % 3_000);
                queue(&mut md, master, edge, addr, write);
                crossings += 1;
            }
            at += 1 + u64::from(next() % 9_000);
            assert!(matches!(
                plain.run_until(&mut Play, Time::md(at), &mut plain.slot()),
                RunOutcome::Reached(_)
            ));
            run(&mut md, &mut Play, at);
            assert_eq!(
                board_digest(&plain.machine.sys),
                board_digest(&md.machine.sys.md),
                "at {at}, reverse={reverse}"
            );
        }
        assert!(crossings > 1_000, "{crossings}");
    }
}

pub(super) fn boot_machine(id: u64) -> System<S32x> {
    ranked_boot_machine(id, false)
}

fn ranked_boot_machine(id: u64, reverse: bool) -> System<S32x> {
    let dir = std::path::PathBuf::from(
        std::env::var_os("TOP_X32_FIXTURE_DIR").expect("build testroms/x32 first"),
    );
    let image = |name: &str| std::fs::read(dir.join(name)).unwrap().into_boxed_slice();
    System::synthetic_boot(
        Board {
            reverse_priority: reverse,
            ..Board::EARLY_NTSC
        },
        image("md-cart.bin"),
        BootFixture {
            overlay: image("md-overlay.bin"),
            writer: image("md-writer.bin"),
            boot: [image("master-boot.bin"), image("slave-boot.bin")],
            vectors: [image("master-vectors.bin"), image("slave-vectors.bin")],
            payload: [image("master-payload.bin"), image("slave-payload.bin")],
        },
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

#[test]
#[ignore = "requires the pinned cross-assembled images; explicitly run in CI"]
fn boot_comm_record() {
    let mut play = boot_machine(1);
    let mut exact = boot_machine(2);
    let mut oracle = Inspect::trace(Silent, TableKind::Exact);
    oracle.steps = NonZeroU32::MIN;
    let sys = &play.machine.sys;
    let regs = sys.md.main_registers();
    assert_eq!(
        (regs.au - 4, regs.ssp, regs.sr),
        (0xff_1000, 0xff_fffc, 0x2700)
    );
    assert!(sys.slot.link.map.aden && sys.slot.link.map.released && !sys.slot.link.map.rv);
    for v in sys.slot.harness.overlay[8..].chunks_exact(4) {
        assert_eq!(v, &0xff_1200u32.to_be_bytes());
    }
    let mut counted = boot_machine(3);
    let mut paths = CountPlay::default();
    let mut continuous = boot_machine(4);
    run(&mut continuous, &mut Play, 180_000);
    let mut seed = 0x4e1b_u32;
    let mut cuts: Vec<_> = (0..24)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            u64::from(seed % 10_000) + 1
        })
        .collect();
    cuts.extend([
        1, 77, 210, 252, 253, 336, 337, 1491, 1492, 1512, 1513, 6400, 12_345, 50_000, 180_000,
    ]);
    cuts.sort_unstable();
    cuts.dedup();
    for cut in cuts {
        run(&mut counted, &mut paths, cut);
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut oracle, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        assert_eq!(hash(&mut counted), hash(&mut play), "counted cut {cut}");
        let mut slot = counted.slot();
        counted.save(&mut slot).unwrap();
        counted.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut continuous), hash(&mut play));
    for path in [
        SchedulerPath::X32BootRead,
        SchedulerPath::X32AdapterPeer,
        SchedulerPath::X32AdapterWindow,
        SchedulerPath::X32CommMdGrant,
        SchedulerPath::X32CommShGrant,
        SchedulerPath::X32CommMdEffect,
        SchedulerPath::X32CommShEffect,
    ] {
        assert!(paths.0.borrow().contains(&path), "missed {path:?}");
    }
    let sys = &play.machine.sys;
    for (chip, sp, vbr) in [(0, 0x0603_f000, 0x0600_0000), (1, 0x0603_e000, 0x0600_0400)] {
        let regs = sys.slot.island.pair.chip_regs(chip);
        assert_eq!((regs.r[15], regs.vbr), (sp, vbr));
    }
    assert_eq!(
        &sys.slot.island.pair.comm.bytes[..8],
        &[0x4d, 0x31, 0, 0x7e, 0x53, 0x32, 0, 0x85]
    );
    assert!(sys.slot.link.map.rv);
    let mut record = Vec::new();
    sys.blocks(|b| {
        if b.class() == top_state::MemClass::Durable {
            record.extend_from_slice(&b.bytes()[1..33]);
        }
    });
    assert_eq!(&record[..5], b"TOPR\x01");
    assert_eq!(&record[6..14], &[0, 5, 0, 1, 0, 32, 0, 1]);
    assert_eq!(
        &record[16..],
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]
    );
    assert_eq!(
        u16::from_be_bytes([record[14], record[15]]),
        record[..14]
            .iter()
            .chain(&record[16..])
            .map(|b| u16::from(*b))
            .sum::<u16>()
    );
}

#[test]
#[ignore = "requires the pinned cross-assembled images; explicitly run in CI"]
fn boot_comm_lanes() {
    for reverse in [false, true] {
        for (pc, expected) in [
            (0xff_1300, [0xa5, 0x85]),
            (0xff_1320, [0, if reverse { 0xa5 } else { 0x85 }]),
        ] {
            let mut play = ranked_boot_machine(1, reverse);
            play.machine.sys.md.start_writer(pc, 0xff_fffc, 1176);
            run(&mut play, &mut Play, 1512);
            let pending = play.machine.sys.slot.link.comm_cycle;
            assert_eq!(pending.pending_effect(), Some(1512));
            let mut paths = CountPlay::default();
            run(&mut play, &mut paths, 1513);
            assert!(paths.0.borrow().contains(&if pc == 0xff_1300 {
                SchedulerPath::X32CommDisjoint
            } else {
                SchedulerPath::X32CommOverlap
            }));
            assert_eq!(play.machine.sys.slot.island.pair.comm.bytes[6..8], expected);
            let mut traced = ranked_boot_machine(2, reverse);
            traced.machine.sys.md.start_writer(pc, 0xff_fffc, 1176);
            let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
            run(&mut traced, &mut audit, 1513);
            let mut writes = [
                (top_bus::SourceId::Master(0), top_bus::Class::Change, 0xa5),
                (top_bus::SourceId::Master(4), top_bus::Class::Change, 0x85),
            ];
            if reverse {
                writes.reverse();
            }
            assert_eq!(comm_trace(&audit.obs, 1512), writes);
            assert_eq!(hash(&mut traced), hash(&mut play));
        }
    }
}

#[test]
#[ignore = "requires the pinned cross-assembled images; explicitly run in CI"]
fn boot_comm_grant_and_tied_start() {
    let mut system = boot_machine(1);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    for (g, x_grant, addr, seq) in [
        (252, false, 0xa1_5120, 3),
        (1470, true, 0x2000_4023, 0),
        (1491, true, 0x2000_4027, 0),
        (1512, false, 0xa1_5120, 17),
    ] {
        run(&mut system, &mut audit, g);
        let before = &system.machine.sys;
        if g == 1512 {
            assert_eq!(before.slot.island.pair.comm.bytes[7], 0);
        }
        if !x_grant {
            assert_eq!(before.slot.link.comm_cycle.phase(), RecordPhase::Idle);
        }
        // The exclusive grant cut can hold an older occupied cycle and a
        // Posted waiter. Reload on both sides of the arbitration edge.
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        system.load(&mut slot).unwrap();
        run(&mut system, &mut audit, g + 1);
        let sys = &system.machine.sys;
        let s = S32x::scalar_seed(sys);
        let r = if x_grant {
            &s.pair_comm_cycle
        } else {
            &s.comm_cycle
        };
        assert_eq!(r.phase(), RecordPhase::Granted);
        assert_eq!((r.req().addr, r.timing().grant), (addr, g));
        if x_grant {
            assert!(s.pair.matches_comm(r));
            if g == 1470 {
                assert_eq!(r.req().request.edge, 1386);
                assert!(
                    audit
                        .obs
                        .reserves
                        .iter()
                        .any(|(resource, reservation)| *resource
                            == crate::Resource::PairBus as u16
                            && reservation.master == r.req().master
                            && reservation.seq == r.req().seq
                            && reservation.grant.edge == g
                            && reservation.end == Some(Time::md(g + 21)))
                );
            }
            assert_eq!(r.timing().effect, Some(g + 21));
        } else {
            assert_eq!(r.req().seq, seq);
            assert!(s.md.matches_comm(r, s.map.aden));
            assert_eq!(r.timing().effect, Some(g + 84));
        }
        if g == 1512 {
            assert_eq!(sys.slot.island.pair.comm.bytes[7], 0x85);
            assert_eq!(audit.obs.tied_order, ["slave checksum", "68000 start"]);
        }
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        system.load(&mut slot).unwrap();
    }
}

#[test]
#[ignore = "requires the pinned cross-assembled images; explicitly run in CI"]
fn boot_comm_aden_delivery() {
    let mut system = boot_machine(1);
    system.machine.sys.md.start_writer(0xff_1340, 0xff_fffc, 0);
    run(&mut system, &mut Play, 336);
    assert_eq!(
        system.machine.sys.slot.link.map.select(0),
        map::Select::Adapter
    );
    run(&mut system, &mut Play, 337);
    assert_eq!(
        system.machine.sys.slot.link.map.select(0),
        map::Select::Host
    );
    run(&mut system, &mut Play, 1000);
}

#[test]
#[ignore = "requires the pinned cross-assembled images"]
fn boot_comm_reset_during_grant_discards_only_the_receipt() {
    // MOVE.B #1,$A15101; MOVE.B #3,$A15101; BRA.S *
    let writer = [
        0x13, 0xfc, 0, 1, 0, 0xa1, 0x51, 1, 0x13, 0xfc, 0, 3, 0, 0xa1, 0x51, 1, 0x60, 0xfe,
    ];
    let make = |id| {
        let mut s = boot_machine(id);
        let sys = &mut s.machine.sys;
        sys.md.seed_writer(&sys.slot.harness.overlay, &writer);
        s
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Exact);
    audit.steps = NonZeroU32::MIN;
    for cut in [336, 337, 343, 344, 378, 379, 700, 2000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut audit, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert!(play.machine.sys.slot.link.map.released);
    for chip in [3, 4] {
        let first = audit
            .obs
            .cycles
            .iter()
            .find_map(|(master, event)| match *event {
                Event::Cycle { addr, grant, .. } if *master == chip && grant >= 378 => {
                    Some((addr, grant))
                }
                _ => None,
            })
            .expect("both SH CPUs fetch their reset vector after release");
        assert_eq!(first.0, 0);
        assert!(
            first.1 >= 600,
            "SH-{chip} was granted at {} during RES",
            first.1
        );
    }
    assert_eq!(
        audit
            .obs
            .cycles
            .iter()
            .filter(|(m, e)| *m == 3
                && matches!(
                    e,
                    Event::Cycle {
                        seq: 8,
                        grant: 294,
                        effect: 378,
                        ..
                    }
                ))
            .count(),
        1
    );
}

#[test]
#[ignore = "requires the pinned cross-assembled images"]
fn boot_comm_tied_sample_precedes_change() {
    use top_bus::{Class, SourceId};

    for reverse in [false, true] {
        let mut s = ranked_boot_machine(1, reverse);
        let sys = &mut s.machine.sys;
        // Distinguish the sampled byte from its neighbour and the incoming SH write.
        sys.slot.island.pair.comm.bytes[7] = 0x37;
        // MOVE.B $A15127,D0; BRA.S *
        sys.md.seed_writer(
            &sys.slot.harness.overlay,
            &[0x10, 0x39, 0, 0xa1, 0x51, 0x27, 0x60, 0xfe],
        );
        sys.md.start_writer(0xff_1000, 0xff_fffc, 1260);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut s, &mut audit, 1513);
        assert_eq!(
            comm_trace(&audit.obs, 1512),
            [
                (SourceId::Master(0), Class::Sample, 0x37),
                (SourceId::Master(4), Class::Change, 0x85)
            ]
        );
        // MOV.L literal,R1; copy COMM byte 6 through R0 to byte 7; repeat.
        let mut s = ranked_boot_machine(2, reverse);
        let code = [
            0xd102u16, 0x8412, 0x8013, 0xaffc, 0x0009, 0x0009, 0x2000, 0x4024,
        ];
        let payload: Vec<_> = code.into_iter().flat_map(u16::to_be_bytes).collect();
        s.machine.sys.slot.island.pair.blocks_mut(|block| {
            if block.id().path == *b"X32 " && block.id().key == 1 {
                assert!(block.write(0x2000, &payload));
            }
        });
        s.machine.sys.md.start_writer(0xff_1300, 0xff_fffc, 1218);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut s, &mut audit, 2479);
        assert_eq!(
            comm_trace(&audit.obs, 1554),
            [
                (SourceId::Master(4), Class::Sample, 0),
                (SourceId::Master(0), Class::Change, 0xa5)
            ]
        );
        assert_eq!(
            comm_trace(&audit.obs, 2205),
            [(SourceId::Master(4), Class::Sample, 0xa5)]
        );
        assert_eq!(
            comm_trace(&audit.obs, 2478),
            [(SourceId::Master(4), Class::Change, 0xa5)]
        );
        assert_eq!(s.machine.sys.slot.island.pair.comm.bytes[7], 0xa5);
    }
}

fn comm_trace(trace: &Trace, edge: u64) -> Vec<(top_bus::SourceId, top_bus::Class, u32)> {
    trace
        .applies
        .iter()
        .filter(|(r, a)| *r == Storage::X32Comm as u16 && a.at.edge == edge)
        .map(|(_, a)| (a.source, a.class, a.sampled))
        .collect()
}

#[test]
#[ignore = "requires the pinned cross-assembled images"]
fn boot_comm_invalid_resolver_records() {
    for (cut, sh) in [(253, false), (1471, true)] {
        let mut system = boot_machine(1);
        run(&mut system, &mut Play, cut - 1);
        let before = S32x::scalar_seed(&system.machine.sys);
        run(&mut system, &mut Play, cut);
        let sys = &system.machine.sys;
        let s = S32x::scalar_seed(sys);
        if !sh {
            let reject_initiator = |md| {
                let mut bad = s;
                bad.md = md;
                assert!(!bad.md.matches_comm(&bad.comm_cycle, bad.map.aden));
                assert!(S32xMachine::<false>::validate(&bad, &sys.config).is_err());
            };
            reject_initiator(s.md.with_pregrant_cpu(&before.md));
            reject_initiator(s.md.with_pregrant_reservation(&before.md));
        }
        let valid = if sh { s.pair_comm_cycle } else { s.comm_cycle };
        let reject = |r| {
            let mut bad = s;
            if sh {
                bad.pair_comm_cycle = r;
            } else {
                bad.comm_cycle = r;
            }
            assert!(S32xMachine::<false>::validate(&bad, &sys.config).is_err());
        };
        reject(top_bus::Transaction::default());
        let mut abandoned = valid;
        assert!(abandoned.abandon().is_some());
        reject(abandoned);
        let req = *valid.req();
        let timing = valid.timing();
        for (request, timing, charge) in [
            (req, timing, valid.charged() + 1),
            (
                top_bus::CycleReq {
                    seq: req.seq + 1,
                    ..req
                },
                timing,
                valid.charged(),
            ),
            (
                req,
                top_bus::Timing {
                    effect: timing.effect.map(|e| e + 1),
                    end: timing.end.map(|e| e + 1),
                    ..timing
                },
                valid.charged(),
            ),
        ] {
            let mut r = top_bus::Transaction::posted(request);
            assert!(r.grant(valid.target(), timing, charge));
            reject(r);
        }
    }
}

fn live_reset_machine(writer: Vec<u8>, id: u64) -> System<S32x> {
    let mut overlay = vec![0; 0x100];
    overlay[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0x00, 0xff, 0x10, 0x00]);
    // SH-2 reset vectors, then BRA . / NOP. The running pair keeps the
    // MD in short live adapter windows throughout the reset pulse.
    let boot = [0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09];
    System::build_serial(
        Board::EARLY_NTSC,
        vec![0; 0x200].into_boxed_slice(),
        Box::new([]),
        NonZeroU64::new(id).unwrap(),
        Some(BootFixture {
            overlay: overlay.into_boxed_slice(),
            writer: writer.into_boxed_slice(),
            boot: core::array::from_fn(|_| boot.into()),
            vectors: core::array::from_fn(|_| Box::default()),
            payload: core::array::from_fn(|_| Box::default()),
        }),
    )
    .unwrap()
}

fn compare_live_reset_cuts(
    mut play: System<S32x>,
    mut exact: System<S32x>,
    cuts: core::ops::RangeInclusive<u64>,
    phase: u64,
    reset_master: usize,
) {
    let mut paths = CountPlay::default();
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
    let first = *cuts.start();
    let mut initial_offers = 0;
    for cut in cuts {
        run(&mut play, &mut paths, cut);
        let sound_entries = one.counters.masters[1].scheduler_entries;
        run(&mut exact, &mut one, cut);
        if cut == first {
            initial_offers = one.counters.masters[reset_master].offers;
        }
        // This one-tick window follows a sound clock edge. A pending
        // reset may be offered at the next sound clock, but restarting
        // the window one tick early retries the offer on the old edge.
        if cut != first && (cut - 2).is_multiple_of(u64::from(top_time::Z80_TICKS)) {
            assert_eq!(
                one.counters.masters[1].scheduler_entries, sound_entries,
                "phase {phase}, cut {cut}: window re-entered the Z80 between clock edges",
            );
        }
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            exact
                .state_hash(&mut exact_scratch, &mut exact_cache)
                .unwrap(),
            "phase {phase}, cut {cut}",
        );
    }
    assert!(one.counters.masters[reset_master].offers > initial_offers);
    let paths = paths.0.into_inner();
    assert!(paths.contains(&SchedulerPath::X32AdapterWindow));
    assert!(paths.contains(&SchedulerPath::X32AdapterPeer));
}

#[test]
fn deferred_quiet_spans_and_reset_chatter_have_canonical_exclusive_cuts() {
    let mut writer = Vec::new();
    emit(&mut writer, &[0x4e71, 0x60fc]);
    let mut play = live_reset_machine(writer.clone(), 1);
    let mut exact = live_reset_machine(writer, 2);
    for system in [&mut play, &mut exact] {
        for (at, asserted) in [
            (2000, true),
            (2001, false),
            (2020, true),
            (2042, false),
            (2043, true),
            (2111, false),
        ] {
            system.machine.sys.md.queue_reset_for_test(at, asserted);
        }
    }
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    for cut in [
        1, 2, 20, 21, 22, 44, 45, 46, 113, 1003, 1999, 2000, 2001, 2002, 2020, 2021, 2042, 2043,
        2044, 2111, 2112, 2223, 4001, 17_003,
    ] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(
            hash(&mut play),
            hash(&mut exact),
            "canonical taps, capture latches and clocks at cut {cut}"
        );
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        assert_eq!(hash(&mut play), hash(&mut exact), "restored cut {cut}");
    }
}

#[test]
fn live_md_reset_matches_one_step_exact_at_every_cut() {
    let mut writer = Vec::new();
    emit(&mut writer, &[0x3039, 0x00a1, 0x0008, 0x4e71, 0x60f6]);
    for assertion in 2000..=2062 {
        let mut play = live_reset_machine(writer.clone(), 1);
        let mut exact = live_reset_machine(writer.clone(), 2);
        for system in [&mut play, &mut exact] {
            let board = &mut system.machine.sys.md;
            board.queue_reset_for_test(assertion, true);
            board.queue_reset_for_test(assertion + 64, false);
        }
        compare_live_reset_cuts(play, exact, 2000..=2200, assertion, 0);
    }
}

#[test]
fn live_parked_z80_busreq_and_release_match_exact() {
    // Execute from work RAM while both SH-2s run. Request and return the
    // bus without releasing reset, then let the Z80 start independently.
    let mut writer = Vec::new();
    for (address, value) in [(0xa1_1100, 0x100), (0xa1_1100, 0), (0xa1_1200, 0x100)] {
        emit(&mut writer, &[0x4e71; 16]);
        store(&mut writer, address, value, true);
    }
    emit(&mut writer, &[0x5279, 0x00ff, 0, 0x60f8]);
    let mut play = live_reset_machine(writer.clone(), 1);
    let mut exact = live_reset_machine(writer, 2);
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    for cut in [900, 2000, 3001, 4500, 6000, 8001, 12000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        let mut saved = play.slot();
        play.save(&mut saved).unwrap();
        play.load(&mut saved).unwrap();
    }
    assert_ne!(&play.work_ram()[..2], &[0, 0]);
    assert!(one.counters.masters[1].scheduler_entries > 2);
}

#[test]
fn live_guest_sound_reset_matches_one_step_exact_at_every_cut() {
    for delay in 0..15 {
        let delay_ticks = 84 * delay as u64;
        let mut writer = Vec::new();
        store(&mut writer, 0xa1_1100, 0x100, true);
        store(&mut writer, 0xa1_1200, 0x100, true);
        // Wait for BUSACK and install a HALT in sound RAM.
        emit(&mut writer, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
        store(&mut writer, 0xa0_0000, 0x76, false);
        store(&mut writer, 0xa1_1100, 0, true);
        emit(&mut writer, &[0x4e71; 8]);
        emit(&mut writer, &vec![0x4e71; delay]);
        store(&mut writer, 0xa1_1200, 0, true);
        store(&mut writer, 0xa1_1200, 0x100, true);
        emit(&mut writer, &[0x60fe, 0x4e71]);
        compare_live_reset_cuts(
            live_reset_machine(writer.clone(), 1),
            live_reset_machine(writer, 2),
            (3300 + delay_ticks)..=(4200 + delay_ticks),
            delay as u64,
            1,
        );
    }
}

fn live_cart_machine(id: u64, writer: &[u16]) -> System<S32x> {
    // The slave loops inside its boot ROM.
    live_cart_boot(
        id,
        writer,
        &[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09],
    )
}

fn live_cart_boot(id: u64, writer: &[u16], slave: &[u8]) -> System<S32x> {
    live_cart_image(id, writer, slave, |_| {})
}

fn live_cart_image(
    id: u64,
    writer: &[u16],
    slave: &[u8],
    configure: impl FnOnce(&mut [u8]),
) -> System<S32x> {
    let mut overlay = vec![0; 0x100];
    overlay[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xf0, 0x00, 0xff, 0x10, 0x00]);
    let writer = writer
        .iter()
        .flat_map(|word| word.to_be_bytes())
        .collect::<Vec<_>>();
    let mut cart = vec![0; 0x2000];
    cart[0x1070..0x1074].copy_from_slice(&[0x13, 0x57, 0x24, 0x68]);
    // BRA . / NOP. The same bytes serve as the MD read signature.
    cart[0x100..0x104].copy_from_slice(&[0xaf, 0xfe, 0x00, 0x09]);
    configure(&mut cart);
    let master = [0x22, 0, 1, 0, 0x06, 0x03, 0xf0, 0];
    System::build_serial(
        Board::EARLY_NTSC,
        cart.into_boxed_slice(),
        Box::new([]),
        NonZeroU64::new(id).unwrap(),
        Some(BootFixture {
            overlay: overlay.into_boxed_slice(),
            writer: writer.into_boxed_slice(),
            boot: [master.into(), slave.into()],
            vectors: core::array::from_fn(|_| Box::default()),
            payload: core::array::from_fn(|_| Box::default()),
        }),
    )
    .unwrap()
}

#[test]
fn live_cart_open_ready_and_reload() {
    // MOVE.W $880100,D0; BRA.S *
    let make = |id| {
        let mut machine = live_cart_machine(id, &[0x3039, 0x0088, 0x0100, 0x60fe]);
        // The MD read selects 168 ticks after entry. SH reset-vector and
        // loop traffic put its next pair grant at the same tick, 315.
        machine
            .machine
            .sys
            .md
            .start_writer(0xff_1000, 0xff_fff0, 147);
        machine
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut counted = make(3);
    let mut continuous = make(4);
    let mut paths = CountPlay::default();
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
    let mut slot = play.slot();
    let mut open_md = false;
    let mut ready_md = false;
    let mut open_sh = false;
    let mut ready_sh = false;
    for cut in 1..=550 {
        run(&mut play, &mut Play, cut);
        run(&mut counted, &mut paths, cut);
        run(&mut exact, &mut one, cut);
        let sys = &play.machine.sys;
        if cut == 316 {
            let cart = sys.slot.island.pair.cart_cycle().unwrap();
            assert_eq!(cart.timing().grant, 315);
            assert!(cart.timing().effect.is_none());
            assert!(sys.md.cart_cycle().unwrap().timing().effect.is_none());
        }
        if cut == 317 {
            assert_eq!(
                sys.slot.island.pair.cart_cycle().unwrap().timing().effect,
                Some(371)
            );
            assert!(sys.md.cart_cycle().unwrap().timing().effect.is_none());
        }
        if let Some(record) = sys.md.cart_cycle() {
            assert_eq!(record.timing().grant, 315);
            if record.timing().effect.is_none() {
                open_md = true;
            } else {
                ready_md = true;
            }
        }
        if let Some(record) = sys.slot.island.pair.cart_cycle() {
            if record.timing().effect.is_none() {
                open_sh = true;
            } else {
                ready_sh = true;
            }
        }
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            exact
                .state_hash(&mut exact_scratch, &mut exact_cache)
                .unwrap(),
            "cut {cut}",
        );
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert!(open_md && ready_md && open_sh && ready_sh);
    assert_eq!(play.machine.sys.md.main_registers().d[0] & 0xffff, 0xaffe);
    run(&mut continuous, &mut Play, 550);
    assert_eq!(hash(&mut play), hash(&mut continuous));
    assert_eq!(hash(&mut play), hash(&mut counted));
    let entries = [
        SchedulerPath::X32LiveCartGrant,
        SchedulerPath::X32LiveCartReady,
        SchedulerPath::X32LiveCartEnd,
    ]
    .map(|path| paths.0.borrow().iter().filter(|p| **p == path).count());
    // Six SH fetches and the MD read are granted and become ready. The
    // last fetch still holds the cartridge at the final cut.
    assert_eq!(entries, [7, 7, 6], "grant, ready and end entries");
    assert_cart_holds_are_disjoint(&one.obs.cart_holds);
    assert_eq!(
        one.obs
            .applies
            .iter()
            .filter(|(storage, apply)| {
                *storage == Storage::X32Cartridge as u16
                    && apply.source == top_bus::SourceId::Master(0)
            })
            .count(),
        1,
    );
}

#[derive(Clone, Default)]
struct RvWindowTrace(Vec<(u8, Event)>);

impl crate::Rewind for RvWindowTrace {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for RvWindowTrace {
    const ENABLED: bool = true;
    type Reason = Infallible;
    fn event(&mut self, master: u8, event: &Event) {
        if matches!(event, Event::Cycle { .. }) {
            self.0.push((master, *event));
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

/// Official: crates/top-core/src/x32/map.rs, "RV and the live cartridge bus".
/// The program is synthetic; an already-prefetched word may survive, but the
/// first high-window fetch issued after the RV write must no longer select ROM.
#[test]
fn live_rv_set_from_high_rom_unmaps_the_next_fetch() {
    for kind in [TableKind::Fast, TableKind::Exact] {
        let mut machine = live_cart_image(
            1,
            &[0x4ef9, 0x0088, 0x0400], // JMP $880400 from work RAM.
            &[0, 0, 0, 8, 0x06, 0x03, 0xf0, 0, 0xaf, 0xfe, 0x00, 0x09],
            |cart| {
                // MOVE.W #1,$A15106; MOVEQ #$5A,D6; MOVEQ #$63,D7; BRA.S *.
                let words: [u16; 7] = [0x33fc, 1, 0x00a1, 0x5106, 0x7c5a, 0x7e63, 0x60fe];
                for (i, word) in words.into_iter().enumerate() {
                    cart[0x400 + 2 * i..0x402 + 2 * i].copy_from_slice(&word.to_be_bytes());
                }
            },
        );
        let mut trace = Inspect::trace(RvWindowTrace::default(), kind);
        run(&mut machine, &mut trace, 5000);
        assert!(machine.machine.sys.slot.link.map.rv, "{kind:?}");
        let changed = trace
            .obs
            .0
            .iter()
            .find_map(|(master, event)| match *event {
                Event::Cycle {
                    addr: 0xa1_5106,
                    kind: CycleKind::Write,
                    data: 1,
                    effect,
                    ..
                } if *master == 0 => Some(effect),
                _ => None,
            })
            .expect("the high-ROM instruction sets RV");
        let fetches = trace
            .obs
            .0
            .iter()
            .filter_map(|(master, event)| match *event {
                Event::Cycle {
                    addr: 0x88_0400..=0x88_0410,
                    kind: CycleKind::Fetch,
                    status,
                    request,
                    ..
                } if *master == 0 => Some((request, status)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            fetches
                .iter()
                .any(|&(at, status)| { at < changed && status == top_bus::CycleStatus::Ok }),
            "the 68000 fetched the RV-setting instruction from ROM: {kind:?}"
        );
        let after = fetches
            .iter()
            .filter(|(at, _)| *at > changed)
            .collect::<Vec<_>>();
        assert!(!after.is_empty(), "a subsequent fetch was issued: {kind:?}");
        assert!(
            after
                .iter()
                .all(|&&(_, status)| status == top_bus::CycleStatus::OpenBus),
            "RV must unmap the high window on the next new fetch: {kind:?}, {after:?}"
        );
        assert_ne!(machine.machine.sys.md.main_registers().d[7], 0x63);
    }
}

fn rv_hole_writer() -> Vec<u16> {
    let mut writer = vec![
        // MOVE.B #1,$A15107; MOVE.W $1070,D0.
        0x13fc, 1, 0x00a1, 0x5107, 0x3039, 0, 0x1070,
        // MOVE.W $A15106,D1: an adapter register also floats, but is no hole.
        0x3239, 0x00a1, 0x5106,
    ];
    // Enable VDP DMA, source $1070 (word address $838), two words.
    for value in [
        0x8114, 0x8f02, 0x9302, 0x9400, 0x9538, 0x9608, 0x9700, 0x4000, 0x0080,
    ] {
        writer.extend([0x33fc, value, 0x00c0, 4]);
    }
    writer.push(0x60fe);
    writer
}

#[test]
fn live_cart_rv_hole_selects_dma_but_floats_for_cpu() {
    let writer = rv_hole_writer();
    let mut play = live_cart_machine(1, &writer);
    let mut exact = live_cart_machine(2, &writer);
    let mut continuous = live_cart_machine(3, &writer);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
    let cuts = (1..=7000).step_by(37);
    for cut in cuts.clone() {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            exact
                .state_hash(&mut exact_scratch, &mut exact_cache)
                .unwrap(),
            "cut {cut}",
        );
    }
    assert_eq!(
        trace
            .obs
            .adapter
            .iter()
            .filter(|e| e.1 == top_bus::AdapterObservation::RvHole)
            .map(|e| (e.0, e.2))
            .collect::<Vec<_>>(),
        [(0, 0x1070)]
    );
    let dma = crate::MasterSlot::MdVdpDma as u8;
    let beats: Vec<_> = trace
        .obs
        .cart_holds
        .iter()
        .filter(|hold| hold.master == dma)
        .collect();
    assert_eq!(beats.len(), 2);
    for beat in beats {
        run(&mut continuous, &mut Play, beat.end.unwrap().edge);
        let pending = continuous.machine.sys.md.cart_cycle().unwrap();
        assert_eq!((pending.req().master, pending.req().seq), (dma, beat.seq));
        assert_eq!(pending.charged(), 18);
    }
    run(&mut continuous, &mut Play, cuts.last().unwrap());
    assert_eq!(hash(&mut continuous), hash(&mut play));
    assert_cart_holds_are_disjoint(&trace.obs.cart_holds);
    let reads: Vec<_> = trace
        .obs
        .applies
        .into_iter()
        .filter_map(|(storage, a)| {
            (storage == Storage::X32Cartridge as u16 && (0x1070..0x1074).contains(&a.addr))
                .then_some((a.source, a.addr, a.sampled))
        })
        .collect();
    assert_eq!(
        reads,
        [
            (top_bus::SourceId::Master(2), 0x1070, 0x1357),
            (top_bus::SourceId::Master(2), 0x1072, 0x2468)
        ]
    );
}

#[test]
fn live_sh_save_lane_marks_the_selected_beat() {
    let make = |id| {
        let writer = [
            0x13fc, 1, 0x00a1, 0x30f1, // Enable cartridge save RAM.
            0x13fc, 0, 0x00a1, 0x5107, // Release the waiting SH fetches.
            0x60fe,
        ];
        let slave = [0x22, 0x20, 0, 0, 0x06, 0x03, 0xf0, 0];
        let mut machine = live_cart_image(id, &writer, &slave, |cart| {
            cart[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
        });
        machine.machine.sys.slot.link.map.rv = true;
        machine
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for cut in [131, 391, 761, 1241, 2000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact));
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    let saves: Vec<_> = trace
        .obs
        .adapter
        .iter()
        .filter(|e| e.1 == top_bus::AdapterObservation::ShSaveLane)
        .collect();
    assert!(
        saves.iter().any(|e| e.0 == 4 && e.2 == 0x2220_0000),
        "{saves:?}"
    );
    assert!(
        saves
            .iter()
            .all(|e| (0x2220_0000..=0x2220_0003).contains(&e.2))
    );
}

#[test]
fn live_sh_save_lane_reports_a_write() {
    use top_bus::AdapterObservation::ShSaveLane;
    let make = |id| {
        let writer = [
            0x13fc, 1, 0x00a1, 0x30f1, // Enable cartridge save RAM.
            0x13fc, 0, 0x00a1, 0x5107, // Release the waiting SH fetches.
            0x60fe,
        ];
        // The slave starts in cartridge ROM at $1800.
        let slave = [0x22, 0, 0x18, 0, 0x06, 0x03, 0xf0, 0];
        let mut machine = live_cart_image(id, &writer, &slave, |cart| {
            cart[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
            // MOV.L @($180C),R1; MOV #$55,R0; MOV.L R0,@R1; BRA *; NOP; NOP.
            cart[0x1800..0x1810].copy_from_slice(&[
                0xd1, 0x02, 0xe0, 0x55, 0x21, 0x02, 0xaf, 0xfe, 0x00, 0x09, 0x00, 0x09, 0x22, 0x20,
                0x00, 0x00,
            ]);
        });
        machine.machine.sys.slot.link.map.rv = true;
        machine
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for cut in [131, 391, 761, 1241, 3000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact));
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    // The only save-lane attempt is the slave's longword write.
    assert_eq!(
        trace
            .obs
            .adapter
            .iter()
            .filter(|e| e.1 == ShSaveLane)
            .map(|e| (e.0, e.2))
            .collect::<Vec<_>>(),
        [(4, 0x2220_0000)]
    );
}

#[test]
fn live_high_window_refresh_observes_cm_at_each_read() {
    use top_bus::AdapterObservation::HighWindowRefresh;
    let writer = [
        0x3039, 0x0088, 0x0100, // MOVE.W $880100,D0
        0x13fc, 1, 0x00a1, 0x511b, // MOVE.B #1,CM
        0x3039, 0x009f, 0xfffe, // MOVE.W $9ffffe,D0
        0x60fe,
    ];
    let mut play = live_cart_machine(1, &writer);
    let mut exact = live_cart_machine(2, &writer);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for cut in [131, 391, 761, 1241, 2000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact));
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(
        trace
            .obs
            .adapter
            .iter()
            .filter_map(|&(m, o, a, _)| match o {
                HighWindowRefresh { cm } => Some((m, a, cm)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [(0, 0x88_0100, false), (0, 0x9f_fffe, true)]
    );
    assert!(
        trace
            .obs
            .adapter
            .iter()
            .any(|e| e.1 == top_bus::AdapterObservation::ShMinimumWait)
    );
}

#[test]
fn live_cart_later_dma_clock_preserves_ready_marker() {
    let writer = rv_hole_writer();
    let make = |id| live_cart_machine(id, &writer);
    let mut discovery = make(1);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut discovery, &mut audit, 7000);
    let dma = crate::MasterSlot::MdVdpDma as u8;
    let first = audit
        .obs
        .cart_holds
        .iter()
        .find(|r| r.master == dma)
        .unwrap();
    let ready = first.grant.edge;
    let end = first.end.unwrap().edge;
    let now = ready + 5;
    let seed = |id| {
        let mut machine = make(id);
        run(&mut machine, &mut Play, ready);
        let board = &mut machine.machine.sys.md;
        let open = board.cart_cycle().unwrap();
        assert_eq!((open.req().master, open.req().seq), (dma, first.seq));
        assert_eq!(open.timing().effect, None);
        // A directed master-clock fixture. Keep the granted request, but
        // make its next reissue eligible after the target's ready edge.
        board.defer_dma_reissue(now);
        machine
    };
    let mut uncut = seed(2);
    run(&mut uncut, &mut Play, end + 2);
    let mut play = seed(3);
    let mut exact = seed(4);
    let mut play_start = play.slot();
    let mut exact_start = exact.slot();
    play.save(&mut play_start).unwrap();
    exact.save(&mut exact_start).unwrap();
    for cut in ready + 1..=end + 1 {
        play.load(&mut play_start).unwrap();
        exact.load(&mut exact_start).unwrap();
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        trace.steps = NonZeroU32::MIN;
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        assert_eq!(
            play.machine.sys.md.dma_ready_marker(),
            (cut <= now).then_some(ready)
        );
        run(&mut play, &mut Play, end + 2);
        run(&mut exact, &mut trace, end + 2);
        assert_eq!(hash(&mut play), hash(&mut uncut));
        assert_eq!(
            trace
                .obs
                .applies
                .iter()
                .filter(|(storage, a)| *storage == Storage::X32Cartridge as u16
                    && a.source == top_bus::SourceId::Master(dma)
                    && a.sampled == 0x1357)
                .count(),
            1
        );
    }
}

#[test]
fn live_cart_res_cancels_open_sh_select() {
    // The master waits with RV=1. Assert RES while it owns the pair bus,
    // release RES, then let the restarted CPU reach the cartridge again.
    let make = |id| {
        let mut machine = live_cart_machine(
            id,
            &[
                0x13fc, 1, 0x00a1, 0x5101, // RES assert
                0x13fc, 3, 0x00a1, 0x5101, // RES release
                0x13fc, 0, 0x00a1, 0x5107, // RV clear
                0x60fe,
            ],
        );
        machine.machine.sys.slot.link.map.rv = true;
        machine
    };
    let mut play = make(1);
    let mut exact = make(2);
    let mut continuous = make(3);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
    let mut slot = play.slot();
    // These cuts sit on the grant, RES and release edges. The uncut run
    // below is the one that no cut can help.
    run(&mut continuous, &mut Play, 1400);
    for cut in [84, 85, 336, 337, 343, 344, 350, 351, 500, 700, 1000, 1400] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        let cycle = play.machine.sys.slot.island.pair.cart_cycle();
        if (85..=343).contains(&cut) {
            assert_eq!(cycle.unwrap().timing().effect, None, "cut {cut}");
        }
        if cut == 351 {
            assert!(cycle.is_none());
        }
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            exact
                .state_hash(&mut exact_scratch, &mut exact_cache)
                .unwrap(),
            "cut {cut}",
        );
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut continuous), hash(&mut play));
    assert_cart_holds_are_disjoint(&trace.obs.cart_holds);
    let first_cart = trace.obs.cycles.iter().find(|(_, event)| {
        matches!(event, Event::Cycle { target, .. } if *target == Storage::X32Cartridge as u16)
    });
    assert!(matches!(first_cart, Some((3, Event::Cycle { grant, .. })) if *grant > 344));
}

/// The 68000 loads a Z80 program that reads $880100 through its bank once.
fn live_cart_z80_writer() -> Vec<u16> {
    z80_bank_writer(0x110, &[0x3a, 0, 0x81])
}

fn z80_bank_writer(bank: u16, program: &[u8]) -> Vec<u16> {
    // Program the Z80 bank latch LSB first for the fixed 32X aperture.
    let mut sound = Vec::new();
    for bit in 0..9 {
        sound.extend([0x3e, (bank >> bit).to_le_bytes()[0] & 1, 0x32, 0, 0x60]);
    }
    sound.extend(program);
    sound.push(0x76); // HALT
    let mut writer = Vec::new();
    store(&mut writer, 0xa1_1100, 0x100, true);
    store(&mut writer, 0xa1_1200, 0x100, true);
    emit(&mut writer, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    for (offset, byte) in sound.into_iter().enumerate() {
        store(
            &mut writer,
            0xa0_0000 + u32::try_from(offset).unwrap(),
            u16::from(byte),
            false,
        );
    }
    store(&mut writer, 0xa1_1100, 0, true);
    emit(&mut writer, &[0x60fe]);
    writer
        .chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0], w[1]]))
        .collect()
}

#[test]
fn live_adapter_z80_hazards_and_pin_edges() {
    use top_bus::AdapterObservation::{BusRequest, ResetPin, Z80PostPsg, Z80WriteLockup};
    // Program the bank, write the PSG, then write through the bank window.
    for (bank, offset, hazardous_psg, lock) in [
        (0x110, 0x8100u16, true, true),
        (0x142, 0xd100, false, true),
        (0x001, 0x8100, true, false),
        (0x1fe, 0x8100, false, false),
    ] {
        let [lo, hi] = offset.to_le_bytes();
        let mut writer = z80_bank_writer(bank, &[0x32, 0x11, 0x7f, 0x32, lo, hi]);
        writer.pop();
        writer.extend([0x5287, 0x60fc]); // ADDQ.L #1,D7; BRA.S back
        let make = |id| live_cart_machine(id, &writer);
        let mut play = make(1);
        let mut exact = make(2);
        let mut continuous = make(3);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Exact);
        audit.steps = NonZeroU32::MIN;
        let mut slot = play.slot();
        run(&mut continuous, &mut Play, 64_000);
        for cut in [1213, 9533, 27557, 53003, 64000] {
            run(&mut play, &mut Play, cut);
            run(&mut exact, &mut audit, cut);
            assert_eq!(hash(&mut play), hash(&mut exact));
            play.save(&mut slot).unwrap();
            play.load(&mut slot).unwrap();
        }
        assert_eq!(hash(&mut play), hash(&mut continuous));
        let heartbeat = play.machine.sys.md.main_registers().d[7];
        run(&mut play, &mut Play, 68_021);
        run(&mut exact, &mut audit, 68_021);
        assert_eq!(hash(&mut play), hash(&mut exact));
        assert_eq!(
            play.machine.sys.md.main_registers().d[7] == heartbeat,
            lock,
            "bank {bank:x}"
        );
        let events: Vec<_> = audit
            .obs
            .adapter
            .iter()
            .map(|&(m, o, a, _)| (m, o, a))
            .collect();
        assert_eq!(
            events.iter().filter(|e| e.1 == Z80PostPsg { bank }).count(),
            usize::from(hazardous_psg)
        );
        let external = (u32::from(bank) << 15) | u32::from(offset & 0x7fff);
        assert_eq!(
            events
                .iter()
                .filter(|e| **e == (1, Z80WriteLockup, external))
                .count(),
            usize::from(lock)
        );
        assert_eq!(
            events
                .iter()
                .filter_map(|&(_, o, _)| match o {
                    BusRequest(level) => Some(level),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert!(!events.iter().any(|e| matches!(e.1, ResetPin(_))));
    }
}

#[test]
fn live_reset_instruction_emits_both_adapter_pin_edges() {
    use top_bus::AdapterObservation::{BusRequest, ResetPin};
    // RESET; BRA.S * from MD work RAM.
    let make = |id| live_cart_machine(id, &[0x4e70, 0x60fe]);
    let mut play = make(1);
    let mut exact = make(2);
    let mut continuous = make(3);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    run(&mut continuous, &mut Play, 5000);
    for cut in [13, 301, 1903, 3011, 5000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact));
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut play), hash(&mut continuous));
    let pins: Vec<_> = trace
        .obs
        .adapter
        .iter()
        .filter_map(|&(m, o, _, at)| match o {
            ResetPin(level) => Some((m, level, at)),
            BusRequest(_) => panic!("RESET drove BUSREQ"),
            _ => None,
        })
        .collect();
    assert_eq!(pins.len(), 2);
    assert_eq!(
        (pins[0].0, pins[0].1, pins[1].0, pins[1].1),
        (0, true, 0, false)
    );
    // The pin pulse is 124 68000 clocks of 21 ticks each (crates/top-m68000/src/execute/mod.rs §5.5).
    assert_eq!(pins[1].2 - pins[0].2, 124 * 21);
}

#[test]
fn live_busreq_reports_level_changes_only() {
    use top_bus::AdapterObservation::BusRequest;
    // Request the Z80 bus twice, release it twice, then BRA.S *.
    let mut writer = Vec::new();
    for value in [0x100, 0x100, 0, 0] {
        store(&mut writer, 0xa1_1100, value, true);
    }
    emit(&mut writer, &[0x60fe]);
    let writer: Vec<u16> = writer
        .chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0], w[1]]))
        .collect();
    let mut play = live_cart_machine(1, &writer);
    let mut exact = live_cart_machine(2, &writer);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for cut in [131, 391, 761, 2000] {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(hash(&mut play), hash(&mut exact));
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    // All four writes ran: the 68000 is in its final BRA.S *.
    assert_eq!(play.machine.sys.md.main_registers().ird, 0x60fe);
    assert_eq!(
        trace
            .obs
            .adapter
            .iter()
            .filter_map(|&(m, o, _, _)| match o {
                BusRequest(level) => Some((m, level)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [(0, true), (0, false)]
    );
}

#[test]
fn live_cart_z80_banked_read_uses_the_sound_initiator() {
    let writer = live_cart_z80_writer();
    let mut play = live_cart_machine(1, &writer);
    let mut exact = live_cart_machine(2, &writer);
    let mut continuous = live_cart_machine(3, &writer);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    let (mut play_scratch, mut play_cache) = play.hash_tools();
    let (mut exact_scratch, mut exact_cache) = exact.hash_tools();
    let mut slot = play.slot();
    let cuts = (1..=64_000).step_by(331);
    run(&mut continuous, &mut Play, cuts.clone().last().unwrap());
    for cut in cuts {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut trace, cut);
        assert_eq!(
            play.state_hash(&mut play_scratch, &mut play_cache).unwrap(),
            exact
                .state_hash(&mut exact_scratch, &mut exact_cache)
                .unwrap(),
            "cut {cut}",
        );
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(&mut continuous), hash(&mut play));
    assert_cart_holds_are_disjoint(&trace.obs.cart_holds);
    let sampled: Vec<_> = trace
        .obs
        .applies
        .into_iter()
        .filter_map(|(storage, a)| {
            (storage == Storage::X32Cartridge as u16 && a.source == top_bus::SourceId::Master(1))
                .then_some((a.addr, a.sampled))
        })
        .collect();
    assert_eq!(sampled, [(0x8100, 0xaf)]);
}

#[test]
fn live_cart_z80_hold_outlives_its_record_and_binds_the_image() {
    let writer = live_cart_z80_writer();
    // Only the Z80 reaches the cartridge from the MD side in this fixture.
    let mut scout = live_cart_machine(1, &writer);
    let mut first = 0;
    while scout.machine.sys.md.cart_cycle().is_none() {
        first += 45;
        run(&mut scout, &mut Play, first);
    }
    let mut play = live_cart_machine(2, &writer);
    let mut exact = live_cart_machine(3, &writer);
    let mut one = Inspect::trace(Silent, TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    let idle = S32x::scalar_seed(&play.machine.sys);
    let (mut open, mut ready, mut held) = (false, false, None);
    let mut cut = first - 90;
    loop {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        let sys = &play.machine.sys;
        let record = sys.md.cart_cycle();
        open |= record.is_some_and(|r| r.timing().end.is_none());
        ready |= record.is_some_and(|r| r.timing().end.is_some());
        if let (None, Some(end)) = (record, sys.slot.link.sound_cart_end) {
            // The Z80 has its byte. The bridge keeps both buses and the
            // cartridge through the end of the cycle. A cut on that edge
            // leaves the release pending.
            assert!(cut <= end);
            let image = S32x::scalar_seed(sys);
            assert!(S32xMachine::<false>::validate(&image, &sys.config).is_ok());
            for forged in [end + 45, u64::MAX] {
                let mut bad = image;
                bad.sound_cart_end = Some(forged);
                assert!(S32xMachine::<false>::validate(&bad, &sys.config).is_err());
            }
            held = Some(end);
        } else if let Some(end) = held {
            assert_eq!(cut, end + 1, "the hold ends with the bridge cycle");
            let mut bad = S32x::scalar_seed(sys);
            assert!(bad.sound_cart_end.is_none());
            bad.sound_cart_end = Some(end);
            assert!(S32xMachine::<false>::validate(&bad, &sys.config).is_err());
            break;
        }
        cut += 1;
        assert!(
            cut < first + 2000,
            "the bridge never released the cartridge"
        );
    }
    assert!(open && ready);
    let mut bad = idle;
    bad.sound_cart_end = held;
    assert!(S32xMachine::<false>::validate(&bad, &play.machine.sys.config).is_err());
}

/// Cartridge holds never overlap, whichever initiator owns them.
fn assert_cart_holds_are_disjoint(holds: &[Reservation]) {
    assert!(!holds.is_empty());
    for pair in holds.windows(2) {
        assert!(
            pair[1].grant.edge >= pair[0].end.unwrap().edge,
            "cartridge hold {:?} starts inside {:?}",
            pair[1],
            pair[0]
        );
    }
}

/// The Z80 reads its bank in a loop while the 68000 reads the cartridge,
/// pulses RES, raises RV for a native read and a VDP DMA, and resets the
/// Z80 once.
fn live_cart_contention_writer() -> Vec<u16> {
    // The Z80 points its bank at $880000 and reads $8100 forever.
    let mut sound = Vec::new();
    for bit in 0..9 {
        sound.extend([0x3e, (0x110u16 >> bit).to_le_bytes()[0] & 1, 0x32, 0, 0x60]);
    }
    sound.extend([0x3a, 0, 0x81, 0x18, 0xfb]); // LD A,($8100); JR -5
    let mut writer = Vec::new();
    store(&mut writer, 0xa1_1100, 0x100, true);
    store(&mut writer, 0xa1_1200, 0x100, true);
    emit(&mut writer, &[0x3039, 0x00a1, 0x1100, 0x0800, 8, 0x66f4]);
    for (offset, byte) in sound.into_iter().enumerate() {
        store(
            &mut writer,
            0xa0_0000 + u32::try_from(offset).unwrap(),
            u16::from(byte),
            false,
        );
    }
    store(&mut writer, 0xa1_1100, 0, true);
    emit(&mut writer, &[0x7e06]); // MOVEQ #6,D7
    let top = 0xff_1000 + u32::try_from(writer.len()).unwrap();
    // MOVE.W address,D0
    let read = |writer: &mut Vec<u8>, address: u32| {
        emit(
            writer,
            &[0x3039, (address >> 16) as u16, (address & 0xffff) as u16],
        );
    };
    read(&mut writer, 0x88_0100);
    store(&mut writer, 0xa1_5101, 1, false); // RES asserted
    read(&mut writer, 0x88_0102);
    store(&mut writer, 0xa1_5101, 3, false); // RES released
    read(&mut writer, 0x88_0100);
    read(&mut writer, 0x88_0100);
    store(&mut writer, 0xa1_5107, 1, false); // RV set
    read(&mut writer, 0x00_0100);
    read(&mut writer, 0x00_1070);
    // VDP DMA of two words from $1070.
    for value in [
        0x8114, 0x8f02, 0x9302, 0x9400, 0x9538, 0x9608, 0x9700, 0x4000, 0x0080,
    ] {
        store(&mut writer, 0xc0_0004, value, true);
    }
    store(&mut writer, 0xa1_5107, 0, false); // RV clear
    read(&mut writer, 0x88_0100);
    // Reset the Z80 once, in the sixth pass.
    emit(&mut writer, &[0x5347, 0x6616]); // SUBQ.W #1,D7; BNE.S past the pulse
    store(&mut writer, 0xa1_1200, 0, true);
    read(&mut writer, 0x88_0100);
    store(&mut writer, 0xa1_1200, 0x100, true);
    read(&mut writer, 0x88_0100);
    read(&mut writer, 0x88_0102);
    emit(
        &mut writer,
        &[0x4ef9, (top >> 16) as u16, (top & 0xffff) as u16],
    );
    writer
        .chunks_exact(2)
        .map(|w| u16::from_be_bytes([w[0], w[1]]))
        .collect()
}

#[test]
fn live_cart_contention_matches_exact_across_seeded_cuts() {
    let writer = live_cart_contention_writer();
    // Both SH-2s fetch the cartridge loop through the cache-through alias.
    let make = |id| live_cart_boot(id, &writer, &[0x22, 0, 1, 0, 0x06, 0x03, 0xe0, 0]);
    let mut systems: Vec<_> = (1..=4).map(make).collect();
    let [play, exact, fast, continuous] = systems.as_mut_slice() else {
        unreachable!("four fixture systems");
    };
    let mut exact_exec = Inspect::trace(Trace::default(), TableKind::Exact);
    exact_exec.steps = NonZeroU32::MIN;
    let mut fast_exec = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut slot = play.slot();
    let mut cuts = Vec::new();
    let (mut seed, mut at) = (0x4e2a_0266_u32, 0);
    while at < 140_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        at += 1 + u64::from(seed >> 16) % 577;
        cuts.push(at);
    }
    run(continuous, &mut Play, at);
    for at in cuts {
        run(play, &mut Play, at);
        run(exact, &mut exact_exec, at);
        run(fast, &mut fast_exec, at);
        let expected = hash(exact);
        assert_eq!(hash(play), expected, "Play at {at}");
        assert_eq!(hash(fast), expected, "observed Fast at {at}");
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
    }
    assert_eq!(hash(continuous), hash(play));
    assert_eq!(fast_exec.obs, exact_exec.obs);
    let mut sources = [0u32; 5];
    for (storage, apply) in &exact_exec.obs.applies {
        if *storage == Storage::X32Cartridge as u16
            && let top_bus::SourceId::Master(master) = apply.source
        {
            sources[usize::from(master)] += 1;
        }
    }
    assert!(sources.iter().all(|&count| count > 1), "{sources:?}");
    assert_cart_holds_are_disjoint(&exact_exec.obs.cart_holds);
    // A 68000, bridge or DMA cycle that waits for the cartridge keeps the
    // main bus. No other master starts on it before that cycle ends.
    let mut main = exact_exec.obs.main_holds.clone();
    main.sort_by_key(|hold| hold.grant.edge);
    for pair in main.windows(2) {
        assert!(
            pair[0].master == pair[1].master || pair[1].grant.edge >= pair[0].end.unwrap().edge,
            "main-bus hold {:?} starts inside {:?}",
            pair[1],
            pair[0]
        );
    }
}

/// The live adapter with both CPUs running and the COMM crossings of the
/// boot workload. The opt-in hooks must leave Play's branches and state alone.
#[cfg(feature = "serial-measurement")]
mod measured {
    use super::*;
    use crate::measurement::{Mark, Measurement};

    #[derive(Default)]
    struct MeasuredPlay(Vec<Measurement>, RefCell<Vec<SchedulerPath>>);

    impl Exec for MeasuredPlay {
        fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
            Some(core::any::TypeId::of::<Self>())
        }
        type Obs = Silent;
        const STEPPED: bool = false;
        const MEASURE: bool = true;

        fn measurement(&mut self, event: Measurement) {
            self.0.push(event);
        }
        fn path_hit(&self, path: SchedulerPath) {
            self.1.borrow_mut().push(path);
        }
        fn observer(&mut self) -> Option<&mut Silent> {
            None
        }
        fn table_kind(&self) -> TableKind {
            Play.table_kind()
        }
        fn steps(&self) -> NonZeroU32 {
            Play.steps()
        }
        fn stopping(&self) -> bool {
            false
        }
        fn resumed(&self, _: &ProbeEvent) -> bool {
            false
        }
    }

    #[test]
    fn cartridge_ready_and_release_limit_measured_windows() {
        let mut machine = live_cart_machine(1, &[0x3039, 0x0088, 0x0100, 0x60fe]);
        machine
            .machine
            .sys
            .md
            .start_writer(0xff_1000, 0xff_fff0, 147);
        let mut sink = MeasuredPlay::default();
        run(&mut machine, &mut sink, 550);
        for edge in [316, 371, 462] {
            assert!(
                sink.0.iter().any(|e| matches!(e.mark, Mark::X(bound)
                if bound.edge == edge && bound.causes & crate::measurement::Bound::CART != 0)),
                "no cartridge floor at {edge}"
            );
        }
    }

    /// Verify that every H32 VDP dot and OPN2 slot in `0..at` is reported
    /// exactly once, in order, including work rendered in `skip_empty_adapter`
    /// and deferred audio flushed by `materialize_adapter`.
    fn assert_dots_and_fm_counted_once(events: &[Measurement], at: u64) {
        let mut next_dot = 0u64;
        let mut dots = 0u64;
        let mut next_fm = 125u64;
        let mut fm = 0u64;
        for event in events {
            match event.mark {
                Mark::Dots { count, period } => {
                    assert_eq!(period, 30, "expected H32 dot period");
                    assert_eq!(event.edge, next_dot, "dot gap or double count");
                    next_dot += count * u64::from(period);
                    dots += count;
                }
                Mark::Fm { count, period } => {
                    assert_eq!(period, 126, "expected OPN2 slot period");
                    assert_eq!(event.edge, next_fm, "FM gap or double count");
                    next_fm += count * u64::from(period);
                    fm += count;
                }
                _ => {}
            }
        }
        assert_eq!(dots, at.div_ceil(30), "VDP dots over 0..{at}");
        assert_eq!(fm, at / 126, "FM samples over 0..{at}");
    }

    #[test]
    fn raster_floor_reports_device_cause_not_fifo() {
        let mut rom = vec![0; 512];
        rom[..8].copy_from_slice(&[0, 255, 255, 252, 0, 0, 1, 0]);
        rom[256..258].copy_from_slice(&[0x60, 0xfe]);
        let mut machine = System::<S32x>::power_on_serial(
            Board::EARLY_NTSC,
            rom.into_boxed_slice(),
            Box::new([]),
            NonZeroU64::MIN,
        )
        .unwrap();
        let mut sink = MeasuredPlay::default();
        run(&mut machine, &mut sink, 1_000);
        assert!(sink.0.iter().any(|e| matches!(
            e.mark,
            Mark::X(bound)
                if bound.edge == 780
                    && bound.causes & crate::measurement::Bound::DEVICE != 0
                    && bound.causes & crate::measurement::Bound::FIFO == 0
        )));
        assert!(sink.0.iter().all(|e| !matches!(
            e.mark,
            Mark::X(bound) if bound.causes & crate::measurement::Bound::FIFO != 0
        )));
        assert_dots_and_fm_counted_once(&sink.0, 1_000);
    }

    /// The cartridge floors watch Play. Both SH-2s, the 68000, the Z80
    /// bridge and VDP DMA contend for the cartridge; the measured run must
    /// take the same scheduler paths and reach the same state.
    #[test]
    fn cartridge_measured_play_takes_the_same_scheduler_paths() {
        let writer = live_cart_contention_writer();
        let make = |id| live_cart_boot(id, &writer, &[0x22, 0, 1, 0, 0x06, 0x03, 0xe0, 0]);
        let (mut plain, mut measured) = (make(1), make(2));
        let (paths, mut sink) = (&mut CountPlay::default(), MeasuredPlay::default());
        let (mut seed, mut at) = (0x4e2a_0266_u32, 0);
        while at < 60_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            at += 1 + u64::from(seed >> 16) % 577;
            run(&mut plain, paths, at);
            run(&mut measured, &mut sink, at);
            assert_eq!(hash(&mut measured), hash(&mut plain), "state at {at}");
            assert_eq!(*sink.1.borrow(), *paths.0.borrow(), "paths at {at}");
        }
        let hit = |path| paths.0.borrow().iter().filter(|&&p| p == path).count();
        for path in [
            SchedulerPath::X32LiveCartGrant,
            SchedulerPath::X32LiveCartReady,
            SchedulerPath::X32LiveCartEnd,
        ] {
            assert_ne!(hit(path), 0, "{path:?}");
        }
        let cart = sink
            .0
            .iter()
            .filter(
                |e| matches!(e.mark, Mark::X(b) if b.causes & crate::measurement::Bound::CART != 0),
            )
            .count();
        assert_ne!(cart, 0);
        for event in &sink.0 {
            if let Mark::X(bound) = event.mark {
                assert!(bound.edge >= event.edge, "{event:?}");
            }
        }
        assert_dots_and_fm_counted_once(&sink.0, at);
    }

    #[test]
    #[ignore = "requires the pinned cross-assembled images; explicitly run in CI"]
    fn boot_comm_measured_play_takes_the_same_scheduler_paths() {
        let (mut plain, mut measured) = (boot_machine(1), boot_machine(2));
        let (paths, mut sink) = (&mut CountPlay::default(), MeasuredPlay::default());
        let mut rng = 0x4e1c_u32;
        let mut at = 0;
        while at < 18_000 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            at += 1 + u64::from(rng % 499);
            run(&mut plain, paths, at);
            run(&mut measured, &mut sink, at);
            assert_eq!(hash(&mut measured), hash(&mut plain), "state at {at}");
            assert_eq!(*sink.1.borrow(), *paths.0.borrow(), "paths at {at}");
        }
        // Both directions crossed, and each MD effect was reported once.
        let hit = |path| paths.0.borrow().iter().filter(|&&p| p == path).count();
        assert_ne!(hit(SchedulerPath::X32CommShEffect), 0);
        assert_ne!(hit(SchedulerPath::X32OwnerWindow), 0);
        let replies = sink
            .0
            .iter()
            .filter(|event| matches!(event.mark, Mark::Reply(0)))
            .count();
        assert_eq!(replies, hit(SchedulerPath::X32CommMdEffect));
        assert_ne!(replies, 0);
        // No floor lies in the past of the edge that reports it.
        for event in &sink.0 {
            if let Mark::X(bound) = event.mark {
                assert!(bound.edge >= event.edge, "{event:?}");
            }
        }
        assert_dots_and_fm_counted_once(&sink.0, at);
    }
}

#[test]
fn cartridge_ready_on_and_between_clock_edges() {
    assert_eq!(super::cart_ready_edge(21, 7), 21);
    assert_eq!(super::cart_ready_edge(22, 7), 28);
}

/// From a reset vector in private boot ROM, execute word writes on the
/// shared pair bus. Each tuple supplies the preceding NOP count, address
/// and value. PC-relative loads keep every tested access on the guest path.
fn irq_writer(writes: &[(usize, u32, u32)]) -> Box<[u8]> {
    sh_writer(writes.iter().map(|&(n, a, v)| (n, a, v, Size::Word)))
}

fn sh_writer(writes: impl Iterator<Item = (usize, u32, u32, Size)>) -> Box<[u8]> {
    let mut code = vec![0, 0, 0, 8, 0x06, 3, 0xf0, 0];
    let mut literals = Vec::new();
    for (delay, address, data, size) in writes {
        for _ in 0..delay {
            emit(&mut code, &[0x0009]);
        }
        for (reg, literal) in [(1, address), (0, data)] {
            literals.push((code.len(), literal));
            emit(&mut code, &[0xd000 | reg << 8]);
        }
        let store = match size {
            Size::Word => 0x2101,
            Size::Long => 0x2102,
            Size::Byte => 0x2100,
        };
        emit(&mut code, &[store]); // MOV.W/L R0,@R1
    }
    emit(&mut code, &[0xaffe, 0x0009]);
    if code.len() & 3 != 0 {
        emit(&mut code, &[0x0009]);
    }
    for (pc, literal) in literals {
        code[pc + 1] = u8::try_from((code.len() - ((pc + 4) & !3)) / 4).unwrap();
        code.extend(literal.to_be_bytes());
    }
    code.into_boxed_slice()
}

fn interrupt_machine(id: u64, boot: [Box<[u8]>; 2], corrected: bool) -> System<S32x> {
    interrupt_machine_profile::<true>(id, boot, corrected)
}
fn interrupt_machine_profile<const GRID: bool>(
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
) -> System<S32xProfile<false, GRID>> {
    let mut writer = Vec::new();
    store(&mut writer, 0x00a1_5102, 3, true);
    emit(&mut writer, &[0x60fe, 0x4e71]);
    interrupt_machine_md_profile(id, boot, corrected, writer)
}
fn interrupt_machine_md(
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
    writer: Vec<u8>,
) -> System<S32x> {
    interrupt_machine_md_profile::<true>(id, boot, corrected, writer)
}
fn interrupt_machine_md_profile<const GRID: bool>(
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
    writer: Vec<u8>,
) -> System<S32xProfile<false, GRID>> {
    interrupt_board::<GRID, false>(id, boot, corrected, writer)
}
fn interrupt_machine_md_pal(
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
    writer: Vec<u8>,
) -> System<S32x> {
    interrupt_board_with::<true, false>(
        Board {
            pal: true,
            ..Board::EARLY_NTSC
        },
        id,
        boot,
        corrected,
        writer,
    )
}
fn interrupt_board<const GRID: bool, const PEER: bool>(
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
    writer: Vec<u8>,
) -> System<S32xProfile<false, GRID, PEER>> {
    interrupt_board_with::<GRID, PEER>(Board::EARLY_NTSC, id, boot, corrected, writer)
}

fn interrupt_board_with<const GRID: bool, const PEER: bool>(
    board: Board,
    id: u64,
    boot: [Box<[u8]>; 2],
    corrected: bool,
    writer: Vec<u8>,
) -> System<S32xProfile<false, GRID, PEER>> {
    let mut overlay = vec![0; 256];
    overlay[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0xff, 0x10, 0]);
    System::build_serial_wiring(
        board,
        vec![0; 512].into(),
        Box::default(),
        NonZeroU64::new(id).unwrap(),
        Some(BootFixture {
            overlay: overlay.into(),
            boot,
            writer: writer.into(),
            vectors: Default::default(),
            payload: Default::default(),
        }),
        corrected,
    )
    .unwrap()
}

// Two SH writers race on one private SDRAM word, then publish distinct
// values to COMM. The MD loops over both words with a real MOVE.L.
fn racing_peer_board<const PEER: bool>(id: u64) -> System<S32xProfile<false, true, PEER>> {
    let boot = [
        irq_writer(&[(1, 0x2600_3100, 0x1111), (12, 0x2000_4020, 0xaaaa)]),
        irq_writer(&[(1, 0x2600_3100, 0x2222), (0, 0x2000_4022, 0xbbbb)]),
    ];
    let mut writer = Vec::new();
    emit(&mut writer, &[0x2039, 0x00a1, 0x5120, 0x60f8]);
    interrupt_board::<true, PEER>(id, boot, false, writer)
}

// Same reset program as testroms/x32/peer/tas.s.
fn split_tas_boot() -> [Box<[u8]>; 2] {
    core::array::from_fn(|chip| {
        let mut code = Vec::new();
        emit(&mut code, &[0, 16, 0x0603, 0xf000, 0, 16, 0x0603, 0xf000]); // reset vectors
        emit(&mut code, &[0xd105, 0x0009, 0x0009, 0x411b, 0x0229]); // load lock / NOP x2 / TAS / MOVT
        emit(&mut code, &[0xe040, 0x202b, 0xd103, 0x2101]); // publish 0x40 | T to own COMM word
        emit(&mut code, &[0x001b, 0x0009, 0x0009]); // sleep and align literals
        emit(&mut code, &[0x2600, 0x3140, 0x2000, [0x4020, 0x4022][chip]]);
        code.into_boxed_slice()
    })
}

#[test]
fn peer_tas_lock_survives_the_turn_and_restore() {
    // Both RMW reads issue at 140. The countdown expires at 147,
    // before the write at 154 on the development peer board.
    let boot = split_tas_boot();
    let mut writer = Vec::new();
    emit(&mut writer, &[0x60fe, 0x4e71]);
    let mut sys = interrupt_board::<true, true>(1, boot, false, writer);
    run(&mut sys, &mut Play, 147);
    let turns = sys.machine.sys.slot.island.pair.turns;
    let contender = sys.inspect_32x().sh_transactions[1];
    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    run(&mut sys, &mut Play, 700);
    // Check guest output before internal state: removing the lock yields 41,41.
    assert_eq!(&sys.inspect_32x().comm[..4], &[0, 0x41, 0, 0x40]);
    let expected = hash(&mut sys);
    assert_eq!(turns.tas_owner, Some(0));
    assert_eq!(turns.clocks, [147, 147]);
    assert_eq!(contender.phase(), top_bus::RecordPhase::Posted);
    assert_eq!(
        (contender.req().kind, contender.req().request.edge),
        (CycleKind::RmwRead, 140)
    );
    sys.load(&mut slot).unwrap();
    run(&mut sys, &mut Play, 700);
    assert_eq!(hash(&mut sys), expected);
}

#[test]
fn peer_host_line_admission_is_independent_of_midturn_cut() {
    let mut late = racing_peer_board::<true>(1);
    let mut early = racing_peer_board::<true>(2);
    let mut slot = late.slot();
    let mut t = 1;
    loop {
        assert!(t < 350, "fixture did not produce private lead");
        assert!(matches!(
            late.run_until(&mut Play, Time::md(t), &mut slot),
            RunOutcome::Reached(_)
        ));
        if late
            .inspect_32x()
            .sh_private_clocks
            .unwrap()
            .into_iter()
            .min()
            .unwrap()
            > t + 1
        {
            break;
        }
        t += 1;
    }
    let earliest = late
        .inspect_32x()
        .sh_private_clocks
        .unwrap()
        .into_iter()
        .max()
        .unwrap();
    assert_eq!(
        late.machine
            .sys
            .slot
            .island
            .pair
            .drive_irq_at([8, 8], t + 1),
        Err(pair::LineError::Past { earliest })
    );
    assert_eq!(
        late.machine
            .sys
            .slot
            .island
            .pair
            .deliver_reset(false, t + 1),
        Err(pair::LineError::Past { earliest })
    );
    for sys in [&mut early, &mut late] {
        sys.submit_irq(S32xIrq::Vertical, Time::md(t + 1)).unwrap();
        sys.submit_reset(Time::md(t + 1), true).unwrap();
    }
    run(&mut late, &mut Play, 350);
    run(&mut early, &mut Play, 350);
    assert_eq!(hash(&mut early), hash(&mut late));
    assert_eq!(
        late.machine.sys.slot.link.irq_edges[S32xIrq::Vertical as usize],
        Some(350)
    );
    run(&mut early, &mut Play, 701);
    run(&mut late, &mut Play, 701);
    assert_eq!(hash(&mut early), hash(&mut late));
    assert_eq!(
        late.machine.sys.slot.link.irq_edges[S32xIrq::Vertical as usize],
        None
    );
}

#[test]
fn peer_turns_survive_every_tick_and_state_restore() {
    let mut continuous = racing_peer_board::<true>(1);
    let mut ticked = racing_peer_board::<true>(2);
    let mut stepped = Inspect::trace(Silent, TableKind::Exact);
    stepped.steps = NonZeroU32::MIN;
    let mut slot = ticked.slot();
    for cut in 1..=2400 {
        assert!(
            matches!(
                ticked.run_until(&mut stepped, Time::md(cut), &mut slot),
                RunOutcome::Reached(_)
            ),
            "cut {cut}"
        );
        if cut % 53 == 1 {
            ticked.save(&mut slot).unwrap();
            ticked.machine.sys.slot.island.pair.peer_cap = cut;
            ticked
                .load(&mut slot)
                .unwrap_or_else(|e| panic!("cut {cut}: {e:?}"));
            assert_eq!(ticked.machine.sys.slot.island.pair.peer_cap, u64::MAX);
        }
    }
    run(&mut continuous, &mut Play, 2400);
    assert_eq!(hash(&mut continuous), hash(&mut ticked));
    assert_eq!(&ticked.inspect_32x().comm[..4], &[0xaa, 0xaa, 0xbb, 0xbb]);
    assert_eq!(ticked.inspect_32x().main.d[0], 0xaaaa_bbbb);
}

#[test]
fn peer_comm_wait_keeps_idle_ticks_inside_the_pair() {
    // The slave has the COMM1 grant from 252 to 273. The ordinary
    // observer enters the board at every waiting tick. Compare its
    // exclusive cuts with unobserved execution, including a mid-wait load.
    let mut desktop = racing_peer_board::<true>(1);
    let mut reference = racing_peer_board::<true>(2);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut paths = CountPlay::default();
    run(&mut desktop, &mut Play, 253);
    run(&mut reference, &mut trace, 253);
    assert_eq!(hash(&mut desktop), hash(&mut reference));
    assert_eq!(
        desktop.inspect_32x().sh_transactions[1].pending_effect(),
        Some(273)
    );
    let mut saved = desktop.slot();
    for cut in [260, 272, 273] {
        run(&mut desktop, &mut paths, cut);
        run(&mut reference, &mut trace, cut);
        assert_eq!(hash(&mut desktop), hash(&mut reference), "cut {cut}");
        if cut == 260 {
            desktop.save(&mut saved).unwrap();
        }
    }
    let windows = paths
        .0
        .borrow()
        .iter()
        .filter(|&&path| path == SchedulerPath::X32AdapterWindow)
        .count();
    assert!((1..20).contains(&windows), "{windows} windows for 20 ticks");
    assert_eq!(&desktop.inspect_32x().comm[2..4], &[0, 0]);
    for cut in [274, 337] {
        run(&mut desktop, &mut Play, cut);
        run(&mut reference, &mut trace, cut);
        assert_eq!(hash(&mut desktop), hash(&mut reference), "cut {cut}");
    }
    assert_eq!(&desktop.inspect_32x().comm[2..4], &[0xbb, 0xbb]);
    desktop.load(&mut saved).unwrap();
    run(&mut desktop, &mut Play, 337);
    assert_eq!(hash(&mut desktop), hash(&mut reference));
}

#[test]
fn peer_laggard_comm_write_is_visible_at_the_next_md_read() {
    use top_bus::{Class, SourceId};
    let mut one = racing_peer_board::<true>(1);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    audit.obs.all_grants = true;
    run(&mut one, &mut audit, 2400);
    // The 68000's absolute MOVE.L takes two 84-tick data cycles. At
    // 252 it samples COMM0 and selects COMM1. The slave requests COMM1
    // on that same edge. Its three-SH-clock write strobes at 273.
    let slave_cycle = audit
        .obs
        .cycles
        .iter()
        .find_map(|&(id, event)| match event {
            Event::Cycle {
                addr: 0x2000_4022,
                kind: CycleKind::Write,
                request,
                grant,
                effect,
                ..
            } if id == 4 => Some((request, grant, effect)),
            _ => None,
        });
    assert_eq!(slave_cycle, Some((252, 252, 273)));
    let grants: Vec<_> = audit
        .obs
        .reserves
        .iter()
        .filter(|(_, r)| r.grant.edge == 252)
        .map(|(resource, r)| (*resource, r.master, r.end))
        .collect();
    assert_eq!(
        grants,
        [
            (Resource::Main as u16, 0, Some(Time::md(336))),
            (Resource::PairBus as u16, 4, Some(Time::md(273))),
        ]
    );
    let samples: Vec<_> = audit
        .obs
        .applies
        .iter()
        .filter(|(target, _)| *target == Storage::X32Comm as u16)
        .take(3)
        .map(|(_, a)| (a.at.edge, a.source, a.class, a.addr, a.sampled))
        .collect();
    assert_eq!(
        samples,
        [
            (252, SourceId::Master(0), Class::Sample, 0x00a1_5120, 0),
            (273, SourceId::Master(4), Class::Change, 0x2000_4022, 0xbbbb),
            (336, SourceId::Master(0), Class::Sample, 0x00a1_5122, 0xbbbb),
        ]
    );
    let mut cut = racing_peer_board::<true>(2);
    let mut again = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut cut, &mut again, 252);
    let view = cut.inspect_32x();
    assert!(view.sh_private_clocks.unwrap()[0] > 252);
    let slave = view.sh_transactions[1];
    assert_eq!(slave.phase(), top_bus::RecordPhase::Posted);
    assert_eq!(slave.req().request, Time::md(252));
    run(&mut cut, &mut again, 273);
    assert_eq!(&cut.inspect_32x().comm[2..4], &[0, 0]);
    run(&mut cut, &mut again, 274);
    assert_eq!(&cut.inspect_32x().comm[2..4], &[0xbb, 0xbb]);
    run(&mut cut, &mut again, 337);
    run(&mut cut, &mut again, 2400);
    assert_eq!(hash(&mut cut), hash(&mut one));
    assert_eq!(again.obs.applies, audit.obs.applies);
}

#[test]
fn peer_watchdog_reaches_md_only_on_its_exact_edge() {
    let make = |id| {
        let mut writer = Vec::new();
        emit(&mut writer, &[0x60fe, 0x4e71]);
        interrupt_board::<true, true>(
            id,
            [
                irq_writer(&[(0, 0xffff_fe80, 0x5aff), (0, 0xffff_fe80, 0xa560)]),
                irq_writer(&[]),
            ],
            true,
            writer,
        )
    };
    let mut baseline = make(1);
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut baseline, &mut exact, 2800);
    let edges: Vec<_> = exact
        .obs
        .adapter
        .iter()
        .filter(|e| e.1 == top_bus::AdapterObservation::WatchdogReset)
        .map(|e| e.3)
        .collect();
    let [rise, fall] = edges[..] else {
        panic!("watchdog pulse {edges:?}");
    };
    assert_eq!(fall - rise, 128 * 7);
    let mut replay = make(2);
    for (cut, asserted) in [
        (rise, false),
        (rise + 1, true),
        (fall, true),
        (fall + 1, false),
    ] {
        run(&mut replay, &mut Play, cut);
        assert_eq!(
            replay.machine.sys.md.system_reset_asserted(),
            asserted,
            "cut {cut}"
        );
    }
    run(&mut replay, &mut Play, 2800);
    assert_eq!(hash(&mut baseline), hash(&mut replay));
}

fn interrupt_cuts<const GRID: bool>(
    make: impl Fn(u64) -> System<S32xProfile<false, GRID>>,
    cuts: &[u64],
    mut check: impl FnMut(&System<S32xProfile<false, GRID>>, u64),
) -> Trace {
    let mut play = make(1);
    let mut exact = make(2);
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    let (mut ps, mut pc) = play.hash_tools();
    let (mut es, mut ec) = exact.hash_tools();
    for &cut in cuts {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut one, cut);
        assert_eq!(
            play.state_hash(&mut ps, &mut pc).unwrap(),
            exact.state_hash(&mut es, &mut ec).unwrap(),
            "cut {cut}"
        );
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        check(&play, cut);
    }
    let mut continuous = make(3);
    run(&mut continuous, &mut Play, *cuts.last().unwrap());
    assert_eq!(hash(&mut play), hash(&mut continuous));
    one.obs
}

#[test]
fn live_encoder_five_sources_and_local_clears() {
    let make = |id| {
        let boot = [0, 1].map(|cpu| {
            let mut writes = vec![(0, 0x2000_4000, 15)];
            for (i, clear) in [0x4014, 0x4016, 0x4018, 0x401a, 0x401c]
                .into_iter()
                .enumerate()
            {
                writes.push((
                    if i == 0 { 80 + cpu * 20 } else { 2 },
                    0x2000_0000 | clear,
                    0,
                ));
            }
            irq_writer(&writes)
        });
        let mut sys = interrupt_machine_profile::<true>(id, boot, false);
        for (source, at) in [
            (S32xIrq::Pwm, 1000),
            (S32xIrq::Horizontal, 1100),
            (S32xIrq::Vertical, 1200),
        ] {
            sys.submit_irq(source, Time::md(at)).unwrap();
        }
        sys.submit_reset(Time::md(1300), true).unwrap();
        sys.submit_reset(Time::md(1550), false).unwrap();
        sys
    };
    let cuts: Vec<_> = (59..11000)
        .step_by(97)
        .filter(|c| c % 7 != 0 && ![1000, 1100, 1200, 1300, 1550].contains(c))
        .collect();
    let mut seen = [Vec::new(), Vec::new()];
    let mut independent_vres = false;
    let trace = interrupt_cuts(make, &cuts, |sys, _| {
        let levels = sys.machine.sys.slot.island.pair.irq_levels();
        independent_vres |= levels == [12, 14];
        for (seq, level) in seen.iter_mut().zip(levels) {
            if seq.last() != Some(&level) {
                seq.push(level);
            }
        }
    });
    assert!(
        independent_vres,
        "master clear must leave slave VRES asserted"
    );
    for seq in seen {
        assert!(
            seq.windows(6).any(|s| s == [14, 12, 10, 8, 6, 0]),
            "{seq:?}"
        );
    }
    for cpu in [3, 4] {
        let clears: Vec<_> = trace
            .cycles
            .iter()
            .filter_map(|(m, e)| match e {
                Event::Cycle {
                    addr: a @ 0x2000_4014..=0x2000_401c,
                    ..
                } if *m == cpu => Some(*a & 255),
                _ => None,
            })
            .collect();
        assert_eq!(clears, [0x14, 0x16, 0x18, 0x1a, 0x1c]);
    }
}

#[test]
fn live_master_wdt_board_wiring() {
    let mut pulses = Vec::new();
    for corrected in [false, true] {
        let make = |id| {
            interrupt_machine(
                id,
                [
                    irq_writer(&[(0, 0xffff_fe80, 0x5aff), (0, 0xffff_fe80, 0xa560)]),
                    irq_writer(&[]),
                ],
                corrected,
            )
        };
        let mut high = Vec::new();
        let trace = interrupt_cuts(
            make,
            &(5..2800).step_by(14).collect::<Vec<_>>(),
            |sys, at| {
                if sys.machine.sys.slot.island.pair.master_watchdog() {
                    high.push(at);
                }
                assert_eq!(
                    sys.machine.sys.md.system_reset_asserted(),
                    corrected && sys.machine.sys.slot.island.pair.master_watchdog()
                );
                assert!(sys.machine.sys.slot.link.map.vres_at.is_none());
            },
        );
        assert!(!high.is_empty());
        pulses.push(high);
        let edges: Vec<_> = trace
            .adapter
            .iter()
            .filter(|e| e.1 == top_bus::AdapterObservation::WatchdogReset)
            .map(|e| e.3)
            .collect();
        if corrected {
            assert_eq!(edges.len(), 2);
            assert_eq!(edges[1] - edges[0], 128 * 7);
        } else {
            assert!(edges.is_empty());
        }
    }
    assert_eq!(pulses[0], pulses[1]);
}

#[test]
fn live_vres_marks_only_overlapping_cart_beats() {
    let make = |id| {
        let mut m = live_cart_machine(id, &[0x60fe]);
        m.submit_reset(Time::md(320), true).unwrap();
        m.submit_reset(Time::md(700), false).unwrap();
        m
    };
    let cuts: Vec<_> = (13..4200).step_by(28).collect();
    let trace = interrupt_cuts(make, &cuts, |_, _| {});
    let marked: Vec<_> = trace
        .adapter
        .iter()
        .filter(|e| e.1 == top_bus::AdapterObservation::VresCartridge)
        .map(|e| e.3)
        .collect();
    let mut expected = Vec::new();
    let mut straddled = false;
    let mut after = false;
    for (_, event) in trace.cycles {
        if let Event::Cycle {
            target,
            grant,
            effect,
            ..
        } = event
            && target == Storage::X32Cartridge as u16
        {
            if effect >= 320 && grant < 320 + 128 * 21 {
                expected.push(effect);
            }
            straddled |= grant < 320 && effect >= 320;
            after |= grant >= 320 + 128 * 21;
        }
    }
    assert!(straddled && after && !expected.is_empty());
    assert_eq!(marked, expected);
}

#[test]
fn live_encoder_masks_and_command_readback() {
    // Master accepts V and subsequently masks it. Slave enables only CMD.
    // CMD is already pending on both before either writes its mask.
    let make = |id| {
        let master = irq_writer(&[
            (0, 0x2000_4000, 8),
            (75, 0x2000_4000, 0),
            (40, 0x2000_4016, 0),
            (8, 0x2000_4000, 2),
            (12, 0x2000_4000, 0),
            (8, 0x2000_4000, 2),
            (8, 0x2000_401a, 0),
        ]);
        let slave = irq_writer(&[(0, 0x2000_4000, 2)]);
        let mut sys = interrupt_machine(id, [master, slave], false);
        sys.submit_irq(S32xIrq::Vertical, Time::md(1000)).unwrap();
        sys
    };
    let cuts: Vec<_> = (19..11000).step_by(56).collect();
    let mut sequence = Vec::new();
    let mut master_levels = Vec::new();
    let trace = interrupt_cuts(make, &cuts, |sys, cut| {
        let map = &sys.machine.sys.slot.link.map;
        let sample = (
            sys.machine.sys.slot.island.pair.irq_levels(),
            map.read(&[], &map::Comm::EMPTY, 0xa1_5103),
        );
        master_levels.push((cut, sample.0[0]));
        if sequence.last() != Some(&sample) {
            sequence.push(sample);
        }
    });
    // R4 p. 31: V latched while enabled stays pending after the mask
    // clears, until the $4016 clear. Sample strictly between the two effects.
    let master_write = |addr: u32, value: u32| {
        trace
            .cycles
            .iter()
            .find_map(|(m, e)| match *e {
                Event::Cycle {
                    addr: a,
                    data,
                    kind,
                    effect,
                    ..
                } if *m == MasterSlot::MasterSh2 as u8
                    && a == addr
                    && data == value
                    && kind.is_write() =>
                {
                    Some(effect)
                }
                _ => None,
            })
            .unwrap()
    };
    let (masked, cleared) = (master_write(0x2000_4000, 0), master_write(0x2000_4016, 0));
    let held: Vec<_> = master_levels
        .iter()
        .filter(|&&(cut, _)| cut > masked + 7 && cut < cleared)
        .collect();
    assert!(
        held.len() >= 2 && held.iter().all(|&&(_, level)| level == 12),
        "masked V must stay pending: {held:?}"
    );
    let expected = [
        ([12, 8], 3),
        ([0, 8], 3),
        ([8, 8], 3),
        ([0, 8], 3),
        ([8, 8], 3),
        ([0, 8], 2),
    ];
    // The local clear affects MD readback at its effect, and IRL on the
    // receiving SH clock. A cut may see the intermediate value.
    let mut states = sequence.iter();
    for state in expected {
        assert!(states.any(|item| *item == state), "{sequence:?}");
    }
    assert!(
        trace
            .adapter
            .iter()
            .any(|e| e.0 == MasterSlot::SlaveSh2 as u8
                && e.1 == top_bus::AdapterObservation::IrqLatch
                && e.3 == 1000)
    );
    assert!(
        trace
            .adapter
            .iter()
            .any(|e| e.0 == MasterSlot::MasterSh2 as u8
                && e.1 == top_bus::AdapterObservation::IrqLatch
                && e.2 == 0x2000_4016)
    );
}

#[test]
fn encoder_mask_register_lanes_and_shared_hen() {
    // R4 p. 28: ADEN reads at bit 9, HEN at bit 7 is shared, the four
    // enables are per CPU. The high byte holds FM, so a byte write there
    // leaves HEN and the enables alone. Both processors see the same FM.
    let access = |enc: &mut map::Encoder, master: MasterSlot, kind, addr, size, data, aden| {
        enc.access(
            &CycleReq {
                master: master as u8,
                kind,
                addr,
                size,
                data,
                ..CycleReq::default()
            },
            aden,
        )
        .0
    };
    let (m, s) = (MasterSlot::MasterSh2, MasterSlot::SlaveSh2);
    let (r, w) = (CycleKind::Read, CycleKind::Write);
    let mut enc = map::Map::POWER.irq;
    let word = |enc: &mut map::Encoder, cpu| access(enc, cpu, r, 0x2000_4000, Size::Word, 0, true);
    access(&mut enc, m, w, 0x2000_4000, Size::Word, 0x8085, true);
    assert_eq!((word(&mut enc, m), word(&mut enc, s)), (0x8285, 0x8280));
    access(&mut enc, s, w, 0x4001, Size::Byte, 0x0a, true);
    assert_eq!((word(&mut enc, m), word(&mut enc, s)), (0x8205, 0x820a));
    access(&mut enc, m, w, 0x2000_4000, Size::Byte, 0xff, true);
    assert_eq!(word(&mut enc, m), 0x8205);
    assert_eq!(
        access(&mut enc, m, r, 0x4000, Size::Byte, 0, true) & 0x7f,
        2
    );
    assert_eq!(access(&mut enc, m, r, 0x4001, Size::Byte, 0, true), 5);
    assert_eq!(
        access(&mut enc, s, r, 0x4000, Size::Word, 0, false) & 0x7fff,
        0xa
    );
}

#[test]
fn live_vres_hazard_window_edges() {
    // Pin both ends of the 128-clock interval (U-0320) against beats of a
    // reference run. The MD loops in work RAM and stays in reset through
    // the interval, so the button does not move the master's cartridge
    // beats; the test checks that before relying on it.
    let window = 128 * 21;
    let end = 6000;
    let beats = |trace: &Trace| -> Vec<(u64, u64)> {
        trace
            .cycles
            .iter()
            .filter_map(|(m, e)| match *e {
                Event::Cycle {
                    target,
                    grant,
                    effect,
                    ..
                } if *m == MasterSlot::MasterSh2 as u8
                    && target == Storage::X32Cartridge as u16 =>
                {
                    Some((grant, effect))
                }
                _ => None,
            })
            .collect()
    };
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    run(&mut live_cart_machine(1, &[0x60fe]), &mut one, end);
    let reference = beats(&one.obs);
    let opening = *reference.iter().find(|b| b.1 >= 400).unwrap();
    let closing = *reference.iter().find(|b| b.0 >= 400 + window).unwrap();
    for (start, beat, marked) in [
        (opening.1, opening, true),
        (opening.1 + 1, opening, false),
        (closing.0 - window, closing, false),
        (closing.0 - window + 1, closing, true),
    ] {
        let make = |id| {
            let mut m = live_cart_machine(id, &[0x60fe]);
            m.submit_reset(Time::md(start), true).unwrap();
            m.submit_reset(Time::md(end), false).unwrap();
            m
        };
        let cuts: Vec<_> = (101..end)
            .step_by(97)
            .filter(|c| ![start, start + window, beat.0, beat.1].contains(c))
            .collect();
        let trace = interrupt_cuts(make, &cuts, |_, _| {});
        let seen = beats(&trace);
        assert!(seen.contains(&beat), "VRES at {start} moved {beat:?}");
        assert!(
            seen.iter().all(|b| reference.contains(b)),
            "VRES at {start}"
        );
        let hits: Vec<_> = trace
            .adapter
            .iter()
            .filter(|e| e.1 == top_bus::AdapterObservation::VresCartridge)
            .map(|e| e.3)
            .collect();
        assert_eq!(hits.contains(&beat.1), marked, "VRES at {start}: {hits:?}");
    }
}

#[test]
fn live_wdt_and_button_compose_md_reset() {
    // Corrected wiring: MD reset is the OR of the button and the master's
    // WDTOVF pulse. One press ends inside the pulse, the next spans its end.
    let program = || {
        [
            irq_writer(&[(0, 0xffff_fe80, 0x5aff), (0, 0xffff_fe80, 0xa560)]),
            irq_writer(&[]),
        ]
    };
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    run(&mut interrupt_machine(1, program(), true), &mut one, 3000);
    let pulse: Vec<_> = one
        .obs
        .adapter
        .iter()
        .filter(|e| e.1 == top_bus::AdapterObservation::WatchdogReset)
        .map(|e| e.3)
        .collect();
    let [rise, fall] = pulse[..] else {
        panic!("{pulse:?}")
    };
    let presses = [(rise - 98, rise + 301), (rise + 504, fall + 301)];
    let make = |id| {
        let mut sys = interrupt_machine(id, program(), true);
        for (on, off) in presses {
            sys.submit_reset(Time::md(on), true).unwrap();
            sys.submit_reset(Time::md(off), false).unwrap();
        }
        sys
    };
    let cuts: Vec<_> = (5..fall + 1500).step_by(14).collect();
    let mut checked = [false; 2];
    let trace = interrupt_cuts(make, &cuts, |sys, at| {
        let wdt = sys.machine.sys.slot.island.pair.master_watchdog();
        let button = presses.iter().any(|&(on, off)| (on..off).contains(&at));
        checked[0] |= wdt && !button;
        checked[1] |= button && !wdt && at > fall;
        assert_eq!(
            sys.machine.sys.md.system_reset_asserted(),
            wdt || button,
            "cut {at}"
        );
    });
    assert!(checked[0] && checked[1]);
    let edges: Vec<_> = trace
        .adapter
        .iter()
        .filter(|e| e.1 == top_bus::AdapterObservation::WatchdogReset)
        .map(|e| e.3)
        .collect();
    assert_eq!(edges, pulse, "the button moved the WDT pulse");
}

#[test]
fn live_encoder_clear_tied_with_arrival() {
    // The master clears V on the edge V arrives (U-0202). The diagnostic
    // reports the tie; the model applies the arrival, then the clear. One
    // SH clock later the arrival survives and nothing is reported.
    let boot = || {
        [
            irq_writer(&[(0, 0x2000_4000, 8), (60, 0x2000_4016, 0)]),
            irq_writer(&[(0, 0x2000_4000, 8)]),
        ]
    };
    let mut one = Inspect::trace(Trace::default(), TableKind::Exact);
    one.steps = NonZeroU32::MIN;
    run(
        &mut interrupt_machine_profile::<true>(1, boot(), false),
        &mut one,
        3000,
    );
    let clear = one
        .obs
        .cycles
        .iter()
        .find_map(|(m, e)| match *e {
            Event::Cycle {
                addr: 0x2000_4016,
                effect,
                ..
            } if *m == MasterSlot::MasterSh2 as u8 => Some(effect),
            _ => None,
        })
        .unwrap();
    for (arrival, levels) in [(clear, [0, 12]), (clear + 7, [12, 12])] {
        let make = |id| {
            let mut sys = interrupt_machine_profile::<true>(id, boot(), false);
            sys.submit_irq(S32xIrq::Vertical, Time::md(arrival))
                .unwrap();
            sys
        };
        let cuts: Vec<_> = (59..3000)
            .step_by(97)
            .filter(|c| !(clear..=clear + 7).contains(c))
            .collect();
        let trace = interrupt_cuts(make, &cuts, |sys, at| {
            if at > clear + 30 {
                assert_eq!(
                    sys.machine.sys.slot.island.pair.irq_levels(),
                    levels,
                    "cut {at}"
                );
            }
        });
        let tied = trace.adapter.iter().any(|e| {
            e.1 == top_bus::AdapterObservation::IrqLatch && e.2 == 0x2000_4016 && e.3 == clear
        });
        assert_eq!(tied, arrival == clear, "arrival {arrival}");
    }
}

#[test]
fn live_cmd_reaches_only_its_cpu_on_the_absolute_grid() {
    // Both SH-2s enable CMD and sleep, then the MD sets INTM alone (bit 0).
    // The master's IRL must follow the write's effect on the next absolute 350-tick boundary;
    // INTS stays clear.
    let make = |id| {
        let mut writer = Vec::new();
        emit(&mut writer, &[0x4e71; 30]);
        store(&mut writer, 0x00a1_5102, 1, true);
        emit(&mut writer, &[0x60fe, 0x4e71]);
        // SLEEP after the mask write (SR.I = 15 keeps both asleep), so the
        // pair is quiet and the MD window would run past the write.
        let boot = [0, 1].map(|_| {
            let mut code = irq_writer(&[(0, 0x2000_4000, 2)]).into_vec();
            let tail = code
                .windows(4)
                .position(|w| w == [0xaf, 0xfe, 0, 9])
                .unwrap();
            code[tail..tail + 4].copy_from_slice(&[0, 0x1b, 0, 0x1b]);
            code.into_boxed_slice()
        });
        interrupt_machine_md(id, boot, false, writer)
    };
    // The first edge whose state shows the write is one past its effect.
    let mut probe = make(1);
    let write = (1..6000)
        .find(|&t| {
            run(&mut probe, &mut Play, t);
            probe
                .machine
                .sys
                .slot
                .link
                .map
                .read(&[], &map::Comm::EMPTY, 0xa1_5103)
                != 0
        })
        .unwrap()
        - 1;
    let due = (write / 350 + 1) * 350;
    let mut cuts: Vec<_> = (59..6000).step_by(97).collect();
    cuts.extend([write - 1, write + 1, due, due + 1]);
    cuts.sort_unstable();
    cuts.dedup();
    interrupt_cuts(make, &cuts, |sys, at| {
        let levels = sys.machine.sys.slot.island.pair.irq_levels();
        let readback = sys
            .machine
            .sys
            .slot
            .link
            .map
            .read(&[], &map::Comm::EMPTY, 0xa1_5103);
        assert_eq!(levels, if at <= due { [0, 0] } else { [8, 0] }, "cut {at}");
        assert_eq!(readback, u8::from(at > write), "register readback at {at}");
    });
}

#[test]
fn live_button_around_reset_pulse_keeps_natural_release() {
    use top_bus::AdapterObservation::ResetPin;
    // RESET; BRA.S * from MD work RAM. The pin asserts at 84 and releases
    // 124 68000 clocks later. A button edge before, on or inside the pulse
    // never releases it early: `Port::abandon` asserts that it is not
    // entered with the pin asserted.
    for at in [63, 83, 84, 85, 630, 2667, 2687, 2688] {
        for width in [1, 3000] {
            let mut sys = live_cart_machine(1, &[0x4e70, 0x60fe]);
            sys.submit_reset(Time::md(at), true).unwrap();
            sys.submit_reset(Time::md(at + width), false).unwrap();
            let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
            trace.steps = NonZeroU32::MIN;
            run(&mut sys, &mut trace, 6000);
            let pins: Vec<_> = trace
                .obs
                .adapter
                .iter()
                .filter_map(|&(_, o, _, at)| match o {
                    ResetPin(level) => Some((level, at)),
                    _ => None,
                })
                .collect();
            assert_eq!(
                pins[..2],
                [(true, 84), (false, 84 + 124 * 21)],
                "{at}+{width}"
            );
            for pulse in pins.chunks(2) {
                if let [(true, on), (false, off)] = *pulse {
                    assert_eq!(off - on, 124 * 21, "{at}+{width}: {pins:?}");
                }
            }
        }
    }
}

#[path = "x32_dreq.rs"]
mod dreq0;

#[path = "x32_pwm.rs"]
mod pwm_live;

#[path = "x32_video.rs"]
mod video_tests;

#[path = "x32_state.rs"]
mod state;

/// Cold boot the same authored SH programs as the black-box reference.
#[test]
#[ignore = "build testroms/x32/peer and set TOP_X32_PEER_FIXTURE"]
fn peer_reference_cartridge_signature() {
    check_peer_cartridge::<false>();
    check_peer_cartridge::<true>();
    let mut split = load_peer_cartridge::<true>("tas-master.bin", "tas-slave.bin");
    run(&mut split, &mut Play, 45_000);
    assert_eq!(
        &split.inspect_32x().comm[..4],
        &[0, 0x41, 0, 0x40],
        "split TAS flags"
    );
}

fn load_peer_cartridge<const PEER: bool>(
    master: &str,
    slave: &str,
) -> System<S32xProfile<false, true, PEER>> {
    let dir = std::path::PathBuf::from(
        std::env::var_os("TOP_X32_PEER_FIXTURE")
            .expect("set TOP_X32_PEER_FIXTURE; see testroms/x32/peer/README.md"),
    );
    let image = |name| std::fs::read(dir.join(name)).unwrap().into_boxed_slice();

    System::<S32xProfile<false, true, PEER>>::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(image("peer.32x")),
        Box::default(),
        MdOptions::default(),
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master: image(master).try_into().unwrap(),
            slave: image(slave).try_into().unwrap(),
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn check_peer_cartridge<const PEER: bool>() {
    let load = || load_peer_cartridge::<PEER>("master.bin", "slave.bin");
    let mut play = load();
    let mut exact = load();
    let mut stepped = Inspect::trace(Silent, TableKind::Exact);
    stepped.steps = NonZeroU32::MIN;
    if PEER {
        // Resume from the captured line while the twelve-clock fill is still busy.
        let mut slot = play.slot();
        let mut found = false;
        for cut in (1..90_000).step_by(37) {
            assert!(matches!(
                play.run_until(&mut Play, Time::md(cut), &mut slot),
                RunOutcome::Reached(_)
            ));
            if play
                .machine
                .sys
                .slot
                .island
                .pair
                .turns
                .fills
                .iter()
                .any(Option::is_some)
            {
                play.save(&mut slot).unwrap();
                play.load(&mut slot).unwrap();
                found = true;
                break;
            }
        }
        assert!(found, "fixture should allocate an SDRAM cache line");
    }
    for cut in [349, 350, 351, 12_345, 90_001, 300_000] {
        if cut < play.cut().edge {
            run(&mut exact, &mut stepped, cut);
            continue;
        }
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut stepped, cut);
        if PEER {
            assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        }
    }
    let bytes = play.export_save();
    assert_eq!(bytes[64], 0xa5, "MD did not acknowledge the final SH word");
    let words: [u32; 16] =
        core::array::from_fn(|i| u32::from_be_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()));
    std::println!("Tower peer signature {words:08x?}");
    assert_eq!(&words[..4], &[0, 0, 0x1122_3344, 0x1122_3344]);
    // Both cooperative profiles must keep a TAS lock over the two phases.
    assert!(
        matches!(&words[4..6], [1, 0] | [0, 1]),
        "U-0599 single winner"
    );
    if !PEER {
        // Retain the old interleaving as a debug-only witness.
        assert_eq!(&exact.export_save()[16..24], &[0, 0, 0, 1, 0, 0, 0, 1]);
    }
    assert_eq!(
        &words[6..14],
        &[0x80, 0x5a35, 2, 0, 0, 0x1122_3344, 0xeedd_ccbb, 0x1122_3344,]
    );
    assert_eq!(&words[14..], &[23, 23], "direct SDRAM FRC deltas");
    if !PEER {
        assert_eq!(&exact.export_save()[56..64], &[0, 0, 0, 23, 0, 0, 0, 67]);
    }
}

/// A source-built MD writer runs the enable sequence in work RAM. Each
/// SH reset handler reads the two COMM words into R2 and R3, then sleeps.
fn cold_start_probe(options: MdOptions, poll_first: bool) -> System<S32x> {
    let comm = [0x23fc, 0x1357, 0x2468, 0x00a1, 0x5128];
    let poll = [0x0839, 7, 0x00a1, 0x5101, 0x67f6]; // BTST.B / BEQ back
    let mut writer: Vec<u16> = Vec::new();
    if poll_first {
        writer.extend(poll);
    }
    writer.extend(comm);
    writer.extend(poll);
    writer.extend([0x33fc, 1, 0xa1, 0x5100, 0x33fc, 3, 0xa1, 0x5100, 0x60fe]);
    cold_start_writer(options, writer)
}

/// Cold start that copies the MD writer to work RAM and runs it there.
fn cold_start_writer(options: MdOptions, writer: Vec<u16>) -> System<S32x> {
    let mut cart = vec![0; 0x200];
    cart[..8].copy_from_slice(&[0, 0xff, 0xff, 0xf0, 0, 0, 2, 0]);
    for (i, word) in writer.into_iter().enumerate() {
        for op in [0x33fc, word, 0xff, u16::try_from(2 * i).unwrap()] {
            cart.extend(op.to_be_bytes());
        }
    }
    for op in [0x4ef9_u16, 0xff, 0] {
        cart.extend(op.to_be_bytes());
    }
    let mut master = Box::new([0; 2048]);
    let mut slave = Box::new([0; 1024]);
    let code = [
        0, 0, 0, 8, 6, 3, 0xf0, 0, // reset PC and stack
        0xd1, 2, 0x62, 0x15, 0x63, 0x11, // load pointer, MOV.W @R1+,R2 / @R1,R3
        0, 0x1b, 0, 9, 0, 9, 0x20, 0, 0x40, 0x28,
    ];
    master[..code.len()].copy_from_slice(&code);
    slave[..code.len()].copy_from_slice(&code);
    System::load_cartridge(
        Board::EARLY_NTSC,
        Image::from_raw(cart.into()),
        Box::default(),
        options,
        S32xFirmware {
            overlay: Box::new([0; 256]),
            master,
            slave,
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Edge, class and value of each 68000 COMM effect.
fn md_comm_effects(trace: &Trace) -> Vec<(u64, top_bus::Class, u32)> {
    trace
        .applies
        .iter()
        .filter(|(target, a)| {
            *target == Storage::X32Comm as u16 && a.source == top_bus::SourceId::Master(0)
        })
        .map(|(_, a)| (a.at.edge, a.class, a.sampled))
        .collect()
}

#[test]
fn cold_comm_survives_aden_and_both_sh_cpus_read_it_after_release() {
    let mut system = cold_start_probe(MdOptions::default(), false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut system, &mut trace, 60_000);
    let writes = md_comm_effects(&trace.obs);
    assert_eq!(
        writes.iter().map(|w| (w.1, w.2)).collect::<Vec<_>>(),
        [
            (top_bus::Class::Change, 0x1357),
            (top_bus::Class::Change, 0x2468)
        ]
    );
    let view = system.inspect_32x();
    assert!(view.adapter.aden && view.adapter.released);
    assert_eq!(
        view.sh.map(|s| [s.regs.r[2], s.regs.r[3]]),
        [[0x1357, 0x2468]; 2]
    );
    // Save between the two MD word effects and resume from that cut.
    let mut replay = cold_start_probe(MdOptions::default(), false);
    run(&mut replay, &mut Play, writes[0].0 + 1);
    assert_eq!(&replay.inspect_32x().comm[8..12], &[0x13, 0x57, 0, 0]);
    let mut slot = replay.slot();
    replay.save(&mut slot).unwrap();
    run(&mut replay, &mut Play, 60_000);
    let uninterrupted = hash(&mut replay);
    replay.load(&mut slot).unwrap();
    run(&mut replay, &mut Play, 60_000);
    assert_eq!(hash(&mut replay), uninterrupted);
    let after = replay.inspect_32x();
    assert_eq!(after.comm, view.comm);
    assert_eq!(
        after.sh.map(|s| [s.regs.r[2], s.regs.r[3]]),
        [[0x1357, 0x2468]; 2]
    );
    assert!(replay.machine.sys.slot.island.cooperative.active);
}

fn strict_options() -> MdOptions {
    MdOptions {
        strict_video: true,
        ..MdOptions::default()
    }
}

#[test]
fn strict_cold_start_reaches_release_and_both_sh_cpus_read_comm() {
    for poll_first in [false, true] {
        let mut strict = cold_start_probe(strict_options(), poll_first);
        run(&mut strict, &mut Play, 60_000);
        assert!(!strict.machine.sys.slot.island.cooperative.active);
        let view = strict.inspect_32x();
        assert!(view.adapter.aden && view.adapter.released);
        assert_eq!(
            view.sh.map(|s| [s.regs.r[2], s.regs.r[3]]),
            [[0x1357, 0x2468]; 2]
        );
    }
}

#[test]
fn retired_boot_bits_in_the_options_change_nothing() {
    use top_bus::HackId::{X32PreEnableComm, X32ResetEnable};
    let boot = |comm, ren| {
        let options = MdOptions {
            video_hacks: Some(
                MdOptions::DEFAULT_HACKS
                    .with(X32PreEnableComm, comm)
                    .with(X32ResetEnable, ren),
            ),
            ..MdOptions::default()
        };
        let mut system = cold_start_probe(options, false);
        run(&mut system, &mut Play, 60_000);
        system
    };
    let mut plain = boot(false, false);
    let expected = hash(&mut plain);
    let mut tools = plain.file_tools(0).unwrap();
    for (comm, ren) in [(false, true), (true, false), (true, true)] {
        let mut system = boot(comm, ren);
        assert_eq!(hash(&mut system), expected);
        assert_eq!(system.video_hacks(), plain.video_hacks());
        assert_eq!(system.reported_adapter_hacks(), 0);
        // The file identity ignores the bits too.
        let bytes = state::file_image(&system);
        plain.load_file(&bytes, &mut tools).unwrap();
    }
}

#[test]
fn cold_comm_reads_back_to_the_68000_before_aden() {
    use top_bus::Class::{Change, Sample};
    let writer = || {
        vec![
            0x23fc, 0x1357, 0x2468, 0x00a1, 0x5128, // MOVE.L #$13572468,$A15128
            0x3039, 0x00a1, 0x5128, // MOVE.W $A15128,D0
            0x1239, 0x00a1, 0x5129, // MOVE.B $A15129,D1
            0x1439, 0x00a1, 0x512a, // MOVE.B $A1512A,D2
            0x13fc, 0x005a, 0x00a1, 0x512b, // MOVE.B #$5A,$A1512B
            0x3639, 0x00a1, 0x512a, // MOVE.W $A1512A,D3
            0x13fc, 0x00a5, 0x00a1, 0x5128, // MOVE.B #$A5,$A15128
            0x3839, 0x00a1, 0x5128, // MOVE.W $A15128,D4
            0x60fe,
        ]
    };
    let check = |system: &System<S32x>| {
        let view = system.inspect_32x();
        assert!(!view.adapter.aden && !view.adapter.released);
        assert_eq!(view.comm[8..12], [0xa5, 0x57, 0x24, 0x5a]);
        let d = view.main.d;
        assert_eq!(
            [
                d[0] & 0xffff,
                d[1] & 0xff,
                d[2] & 0xff,
                d[3] & 0xffff,
                d[4] & 0xffff
            ],
            [0x1357, 0x57, 0x24, 0x245a, 0xa557]
        );
    };
    let mut play = cold_start_writer(MdOptions::default(), writer());
    run(&mut play, &mut Play, 60_000);
    assert!(play.machine.sys.slot.island.cooperative.active);
    check(&play);

    let mut strict = cold_start_writer(strict_options(), writer());
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut strict, &mut trace, 60_000);
    check(&strict);
    let effects = md_comm_effects(&trace.obs);
    assert_eq!(
        effects.iter().map(|e| (e.1, e.2)).collect::<Vec<_>>(),
        [
            (Change, 0x1357),
            (Change, 0x2468),
            (Sample, 0x1357),
            (Sample, 0x57),
            (Sample, 0x24),
            (Change, 0x5a),
            (Sample, 0x245a),
            (Change, 0xa5),
            (Sample, 0xa557),
        ]
    );
    // Save while the first read waits for its effect on the posted path.
    let mut resumed = cold_start_writer(strict_options(), writer());
    run(&mut resumed, &mut Play, effects[2].0);
    let pending = resumed.machine.sys.slot.link.comm_cycle;
    assert_eq!(pending.phase(), RecordPhase::Granted);
    assert_eq!(pending.req().addr, 0xa1_5128);
    let timing = pending.timing();
    assert_eq!(timing.effect, Some(effects[2].0));
    assert_eq!(
        timing.effect.unwrap() - timing.grant,
        4 * u64::from(top_time::M68000_TICKS)
    );
    let mut slot = resumed.slot();
    resumed.save(&mut slot).unwrap();
    resumed.load(&mut slot).unwrap();
    run(&mut resumed, &mut Play, 60_000);
    check(&resumed);
}

#[test]
fn ren_reads_one_before_aden_after_aden_and_with_res_low() {
    let writer = || {
        vec![
            0x3039, 0x00a1, 0x5100, // MOVE.W $A15100,D0
            0x1239, 0x00a1, 0x5101, // MOVE.B $A15101,D1
            0x33fc, 1, 0x00a1, 0x5100, // ADEN set, RES low
            0x3439, 0x00a1, 0x5100, // MOVE.W $A15100,D2
            0x33fc, 3, 0x00a1, 0x5100, // RES high
            0x3639, 0x00a1, 0x5100, // MOVE.W $A15100,D3
            0x33fc, 1, 0x00a1, 0x5100, // RES low again
            0x1839, 0x00a1, 0x5101, // MOVE.B $A15101,D4
            0x60fe,
        ]
    };
    for options in [MdOptions::default(), strict_options()] {
        let mut system = cold_start_writer(options, writer());
        run(&mut system, &mut Play, 60_000);
        let d = system.inspect_32x().main.d;
        assert_eq!(
            [
                d[0] & 0xffff,
                d[1] & 0xff,
                d[2] & 0xffff,
                d[3] & 0xffff,
                d[4] & 0xff
            ],
            [0x80, 0x80, 0x81, 0x83, 0x81]
        );
    }
}

#[test]
fn states_with_the_retired_firing_bits_load_and_other_bits_do_not() {
    let mut system = cold_start_probe(MdOptions::default(), false);
    run(&mut system, &mut Play, 60_000);
    assert_eq!(system.machine.sys.slot.link.map.boot_fired, 0);
    assert_eq!(map::RETIRED_BOOT_BITS, 1 << 17 | 1 << 18);
    let mut tools = system.file_tools(0).unwrap();
    for bit in 0..32 {
        system.machine.sys.slot.link.map.boot_fired = 1 << bit;
        let bytes = state::file_image(&system);
        system.machine.sys.slot.link.map.boot_fired = 0;
        let loaded = system.load_file(&bytes, &mut tools);
        if map::RETIRED_BOOT_BITS & 1 << bit != 0 {
            loaded.unwrap();
            assert_eq!(system.reported_adapter_hacks(), 0);
        } else {
            assert_eq!(
                loaded.err(),
                Some(top_state::file::Error::Scalar(StateError::InvalidScalar))
            );
        }
    }
}

#[test]
fn sh_system_longword_strobes_high_then_low_and_orders_tied_md_read() {
    use top_bus::{Class, SourceId};
    let slave: Vec<_> = [
        0, 8, 0x0603, 0xf000, // reset PC, SP
        0xd102, 0xd003, // load COMM0 address and sentinel
        0x2102, 0x6212, // MOV.L R0,@R1; MOV.L @R1,R2
        0x001b, 0x0009, 0x2000, 0x4020, 0x1357, 0x2468,
    ]
    .into_iter()
    .flat_map(u16::to_be_bytes)
    .collect();
    let make = |start| {
        // MOVE.W $A15122,D0; BRA.S *
        let mut s = live_cart_boot(1, &[0x3039, 0x00a1, 0x5122, 0x60fe], &slave);
        s.machine.sys.slot.island.pair.comm.bytes[..4]
            .copy_from_slice(&0x7711_8822_u32.to_be_bytes());
        s.machine.sys.md.start_writer(0xff_1000, 0xff_fff0, start);
        s
    };
    let mut system = make(0);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut system, &mut audit, 5000);
    let effects: Vec<_> = audit
        .obs
        .applies
        .iter()
        .filter(|(target, a)| *target == Storage::X32Comm as u16 && a.source == SourceId::Master(4))
        .map(|(_, a)| (a.at.edge, a.class, a.addr, a.sampled))
        .collect();
    assert_eq!(effects.len(), 4);
    let high_write = effects[0].0;
    let high_read = effects[2].0;
    let word = 3 * u64::from(top_time::SH2_TICKS);
    assert_eq!(
        effects,
        [
            (high_write, Class::Change, 0x2000_4020, 0x1357),
            (high_write + word, Class::Change, 0x2000_4022, 0x2468),
            (high_read, Class::Sample, 0x2000_4020, 0x1357),
            (high_read + word, Class::Sample, 0x2000_4022, 0x2468),
        ]
    );
    assert_eq!(system.inspect_32x().sh[1].regs.r[2], 0x1357_2468);
    let md_latency = audit
        .obs
        .applies
        .iter()
        .find(|(t, a)| *t == Storage::X32Comm as u16 && a.source == SourceId::Master(0))
        .unwrap()
        .1
        .at
        .edge;
    let low_write = high_write + word;
    let mut tied = make(low_write - md_latency);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut tied, &mut audit, low_write + 1);
    assert_eq!(
        comm_trace(&audit.obs, low_write),
        [
            (SourceId::Master(0), Class::Sample, 0x8822),
            (SourceId::Master(4), Class::Change, 0x2468),
        ]
    );
    run(&mut tied, &mut audit, high_read + 1);
    let mut slot = tied.slot();
    tied.save(&mut slot).unwrap();
    tied.load(&mut slot).unwrap();
    run(&mut tied, &mut audit, 5000);
    assert_eq!(tied.inspect_32x().sh[1].regs.r[2], 0x1357_2468);
}

#[derive(Default, Clone)]
struct ActualMdActions(Vec<(u64, u32, CycleKind)>);
impl crate::Rewind for ActualMdActions {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, mark: &Self) {
        self.clone_from(mark);
    }
}
impl Observer for ActualMdActions {
    type Reason = Infallible;
    const ENABLED: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        if usize::from(master) < M_MASTERS
            && let Event::Cycle {
                grant, addr, kind, ..
            } = *event
        {
            self.0.push((grant, addr, kind));
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

#[test]
fn certified_md_empty_floor_is_audited_at_every_prefix_cut_including_timing_writes() {
    let mut writer = Vec::new();
    emit(&mut writer, &[0x4e71; 8]);
    store(&mut writer, 0xc0_0004, 0x8c81, true);
    emit(&mut writer, &[0x4e71, 0x4e71]);
    store(&mut writer, 0xc0_0004, 0x8c00, true);
    emit(&mut writer, &[0x60fe]);
    let mut reference = live_reset_machine(writer.clone(), 501);
    let mut observed = Inspect::trace(ActualMdActions::default(), TableKind::Exact);
    observed.steps = NonZeroU32::MIN;
    run(&mut reference, &mut observed, 4800);
    let actions = &observed.obs.0;
    assert!(
        actions
            .iter()
            .any(|&(_, addr, kind)| addr == 0xc0_0004 && kind.is_write()),
        "timing-write oracle exercised"
    );
    let mut candidate = live_reset_machine(writer, 502);
    let mut admitted = 0;
    for cut in 1..=3600 {
        run(&mut candidate, &mut Play, cut);
        let mut policy = Play;
        let exec = Execution::new(&mut policy, 4800, S32x::table(TableKind::Fast));
        let floor = candidate
            .machine
            .sys
            .md
            .adapter_outward_floor(&exec, cut)
            .min(4800);
        if floor > cut {
            admitted += 1;
        }
        if let Some(first_write) = actions
            .iter()
            .filter(|&&(at, addr, kind)| at >= cut && addr == 0xc0_0004 && kind.is_write())
            .map(|a| a.0)
            .min()
        {
            assert!(
                floor <= first_write,
                "omitted MD timing write: promise {floor}, actual write {first_write}, first invalid interval [{cut},{floor})"
            );
        }
        if let Some(first) = actions
            .iter()
            .filter(|&&(at, _, _)| at >= cut)
            .map(|a| a.0)
            .min()
        {
            assert!(
                floor <= first,
                "MD promise {floor} skips actual action {first} at first invalid interval [{cut},{floor})"
            );
        }
    }
    assert!(admitted > 0, "empty class actually exercised");
}

#[test]
fn owner_resource_promise_is_audited_against_actual_m_actions_at_every_cut() {
    let mut writer = Vec::new();
    emit(&mut writer, &[0x4e71; 8]);
    store(&mut writer, 0xc0_0004, 0x8c81, true);
    emit(&mut writer, &[0x4e71, 0x4e71]);
    store(&mut writer, 0xc0_0004, 0x8c00, true);
    emit(&mut writer, &[0x60fe]);
    let mut reference = live_reset_machine(writer.clone(), 701);
    let mut observed = Inspect::trace(ActualMdActions::default(), TableKind::Exact);
    observed.steps = NonZeroU32::MIN;
    run(&mut reference, &mut observed, 4800);
    let mut candidate = live_reset_machine(writer, 702);
    let mut admitted = 0;
    for cut in 1..=3600 {
        run(&mut candidate, &mut Play, cut);
        let mut policy = Play;
        let exec = Execution::new(&mut policy, 4800, S32x::table(TableKind::Fast));
        let promise = candidate.machine.sys.owner_floor(&exec, cut);
        admitted += usize::from(promise > cut);
        if let Some(first) = observed
            .obs
            .0
            .iter()
            .filter(|&&(at, _, _)| at >= cut)
            .map(|a| a.0)
            .min()
        {
            assert!(
                promise <= first,
                "owner promise {promise}, first actual M action {first}, invalid interval [{cut},{promise})"
            );
        }
    }
    assert!(admitted > 0);
}

#[test]
fn owner_comm_grants_and_receipts_match_exact_at_every_cut_and_reload() {
    let mut code = Vec::new();
    emit(&mut code, &[0x4e72, 0x2700]);
    let make = |id| {
        interrupt_machine_md(
            id,
            [
                irq_writer(&[(30, 0x2000_4020, 0x1357), (0, 0x2000_4022, 0x2468)]),
                irq_writer(&[]),
            ],
            false,
            code.clone(),
        )
    };
    let (mut candidate, mut reference) = (make(710), make(711));
    let mut policy = CountPlay::default();
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for cut in 1..=4200 {
        run(&mut candidate, &mut policy, cut);
        run(&mut reference, &mut exact, cut);
        assert_eq!(
            hash(&mut candidate),
            hash(&mut reference),
            "owner COMM at {cut}"
        );
        if cut % 211 == 0 {
            for sys in [&mut candidate, &mut reference] {
                let mut image = sys.slot();
                sys.save(&mut image).unwrap();
                sys.load(&mut image).unwrap();
            }
        }
    }
    let paths = policy.0.borrow();
    assert!(paths.contains(&SchedulerPath::X32OwnerGrant));
    assert!(paths.contains(&SchedulerPath::X32OwnerReceipt));
}

#[test]
fn aggregate_cart_floor_includes_actual_pending_selects_at_every_cut() {
    let writer = [0x3039, 0x0088, 0x0100, 0x60fe];
    let make = |id| live_cart_machine(id, &writer);
    let mut reference = make(720);
    let mut exact = Inspect::trace(Trace::default(), TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    run(&mut reference, &mut exact, 6000);
    let mut candidate = make(721);
    let mut checked = 0;
    for cut in 1..=3000 {
        run(&mut candidate, &mut Play, cut);
        if let Some(record) = candidate
            .machine
            .sys
            .slot
            .island
            .pair
            .cart_cycle()
            .filter(|r| r.timing().end.is_none())
        {
            let req = record.req();
            let actual = exact
                .obs
                .cycles
                .iter()
                .find_map(|&(master, event)| match event {
                    Event::Cycle {
                        seq, target, grant, ..
                    } if master == req.master
                        && seq == req.seq
                        && target == Storage::X32Cartridge as u16 =>
                    {
                        Some(grant)
                    }
                    _ => None,
                })
                .expect("independent Exact path completed this select");
            let mut play = Play;
            let exec = Execution::new(&mut play, 6000, S32x::table(TableKind::Fast));
            let promise = candidate
                .machine
                .sys
                .slot
                .island
                .pair
                .cart_floor(&exec, cut - 1);
            assert!(
                promise <= actual,
                "cart promise {promise} skips first actual pending select {actual} at decision cut {}",
                cut - 1
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "pending select lifetime actually audited");
}

#[test]
fn banked_read_finishes_while_main_polls_busack() {
    // Same ownership pattern as the reported 32X hang, with authored code:
    // bank 0 reads at $8005, then BUSREQ and dense work-RAM BUSACK polling.
    let mut mid_cycle = false;
    for delay in 240..256 {
        let mut writer = z80_bank_writer(0, &[0x3a, 5, 0x80, 0x18, 0xfb]);
        writer.pop(); // Replace the main CPU's self-branch after release.
        writer.extend(core::iter::repeat_n(0x4e71, delay));
        writer.extend([0x33fc, 0x100, 0x00a1, 0x1100]);
        // BTST #0,$A11100 / BNE back / MOVE.W #$CAFE,$FF0000 / BRA .
        writer.extend([
            0x0839, 0, 0x00a1, 0x1100, 0x66f6, 0x33fc, 0xcafe, 0x00ff, 0, 0x60fe,
        ]);
        let mut machine = live_cart_machine(1, &writer);
        let mut trace = Inspect::trace(
            Trace {
                all_grants: true,
                ..Trace::default()
            },
            TableKind::Fast,
        );
        run(
            &mut machine,
            &mut bounded::Bounded::new(&mut trace),
            160_000,
        );
        assert_eq!(
            &machine.machine.sys.md.work_ram()[..2],
            &[0xca, 0xfe],
            "delay {delay}"
        );
        let asserted = trace
            .obs
            .adapter
            .iter()
            .filter_map(|&(_, event, _, at)| {
                matches!(event, top_bus::AdapterObservation::BusRequest(true)).then_some(at)
            })
            .next_back()
            .unwrap();
        mid_cycle |= trace.obs.bank_cycles.iter().any(|e| {
            matches!(e, Event::Cycle { addr: 0x8005, request, end, .. }
                if *request < asserted && asserted < *end)
        });
        assert_cart_holds_are_disjoint(&trace.obs.cart_holds);
        let bank_holds: Vec<_> = trace
            .obs
            .main_holds
            .iter()
            .filter(|r| r.master == 1)
            .collect();
        assert!(!bank_holds.is_empty());
        assert!(bank_holds.iter().all(|r| {
            let target = trace
                .obs
                .cart_holds
                .iter()
                .find(|c| c.master == 1 && c.seq == r.seq)
                .map_or(r.grant.edge, |c| c.grant.edge.div_ceil(45) * 45);
            // Native cartridge contention is a separate target wait; the
            // low boot-overlay aperture uses the direct MD path instead.
            r.end.unwrap().edge <= target + 8 * 21
        }));
    }
    assert!(mid_cycle, "BUSREQ must overlap at least one bank M-cycle");
}

#[path = "x32_input.rs"]
mod input_grid;

#[test]
fn cooperative_observer_attaches_to_both_live_sh_cpus() {
    let mut system = cold_start_probe(MdOptions::default(), false);
    run(&mut system, &mut Play, 1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut system, &mut trace, 60_000);
    assert!(system.machine.sys.slot.island.cooperative.active);
    assert_eq!(trace.obs.sh_seen, [true; 2]);
}

#[path = "../../../../testroms/x32/palette_bank.rs"]
mod palette_bank;

#[test]
fn palette_wait_precedes_the_banked_z80_byte() {
    // crates/top-core/src/md/board.rs, 32X palette waits. Single-source (ares) PEN blocking,
    // single-source (BlastEm) byte budget on Tower's sound clock grid.
    let make = || {
        let (cart, firmware) = palette_bank::cartridge();
        System::<S32x>::load_cartridge(
            Board::EARLY_NTSC,
            cart,
            Box::default(),
            MdOptions::default(),
            firmware,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let observe = |table| {
        Inspect::trace(
            Trace {
                all_grants: true,
                ..Trace::default()
            },
            table,
        )
    };
    let z = u64::from(top_time::Z80_TICKS);
    for table in [TableKind::Fast, TableKind::Exact] {
        let mut machine = make();
        let mut trace = observe(table);
        let limit = 160_000;
        run(&mut machine, &mut bounded::Bounded::new(&mut trace), limit);
        assert_eq!(
            machine.machine.sys.slot.island.cooperative.active,
            table == TableKind::Fast
        );
        let Event::Cycle {
            addr: 0x8100,
            data: 0x5a,
            request,
            grant,
            effect,
            end,
            ..
        } = trace.obs.bank_cycles[0]
        else {
            panic!("expected the banked cartridge byte")
        };
        let release = trace
            .obs
            .cycles
            .iter()
            .find_map(|&(master, cycle)| match (master, cycle) {
                (
                    0,
                    Event::Cycle {
                        addr: 0xa1_5204,
                        kind: CycleKind::Write,
                        grant,
                        end,
                        ..
                    },
                ) if grant < request && request + 6 * z < end => Some(end),
                _ => None,
            })
            .expect("PEN must block for longer than the entire normal byte");
        assert_eq!(grant, release.div_ceil(z) * z);
        assert!(grant < effect && effect < end);
        assert_eq!(end - grant, 6 * z);

        let mut replay = make();
        let mut split = observe(table);
        let mut slot = replay.slot();
        for cut in [
            request + 1,
            release,
            release + 1,
            grant,
            grant + 1,
            effect,
            end,
        ] {
            run(&mut replay, &mut bounded::Bounded::new(&mut split), cut);
            replay.save(&mut slot).unwrap();
            replay.load(&mut slot).unwrap();
        }
        run(&mut replay, &mut bounded::Bounded::new(&mut split), limit);
        assert_eq!(trace.obs.bank_cycles, split.obs.bank_cycles);
        assert_eq!(hash(&mut machine), hash(&mut replay));
    }
}

/// Only the authored SH programs write these nine words. Never use a Tower
/// recording as the expected value for the reference timing gate.
#[test]
#[ignore = "build testroms/x32/boundary and set TOP_X32_TIMING_FIXTURE"]
fn play_timing_cartridge_signatures() {
    let dir = std::path::PathBuf::from(std::env::var_os("TOP_X32_TIMING_FIXTURE").unwrap());
    let mut failures = 0;
    for row in include_str!("../../../../testroms/x32/boundary/timing-interpreter.txt")
        .lines()
        .skip(1)
    {
        let mut cols = row.split_whitespace();
        let name = cols.next().unwrap();
        let image = |file: &str| {
            std::fs::read(dir.join(name).join(file))
                .unwrap()
                .into_boxed_slice()
        };
        let mut machine = System::<S32x>::load_cartridge(
            Board::EARLY_NTSC,
            Image::from_raw(image("probe.32x")),
            Box::default(),
            MdOptions::default(),
            S32xFirmware {
                overlay: Box::new([0; 256]),
                master: image("master.bin").try_into().unwrap(),
                slave: image("slave.bin").try_into().unwrap(),
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        run(&mut machine, &mut Play, 300_000);
        let expected: Vec<u16> = cols.map(|v| v.parse().unwrap()).collect();
        let observed: [u16; 9] = core::array::from_fn(|i| {
            let at = 0x2600_3e00 + 2 * u32::try_from(i).unwrap();
            u16::from_be_bytes([at, at + 1].map(|a| machine.debug_sh_byte(3, a).unwrap()))
        });
        if expected != observed {
            std::println!("{name}: observed {observed:?}, expected {expected:?}");
            failures += 1;
        }
    }
    assert_eq!(failures, 0, "guest timing divergences");
}
