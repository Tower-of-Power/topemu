// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::vec::Vec;
use core::{cell::RefCell, convert::Infallible, num::NonZeroU32};

use top_bus::{Apply, Flow, Observer, Reservation};

use super::*;
use crate::md::MdPass;
use crate::x32::{
    S32x, S32xProfile,
    tests::{hash, run, serial_machine},
};
use crate::{Composition, Inspect, Play, Resource, Silent, System, TableKind, exec::SchedulerPath};

const CODE: [usize; 2] = [0x1000, 0x2000];
const SHARED: u32 = SDRAM_BASE + 0x3100;
const THROUGH: u32 = 0x2000_0000;
const MAIL: [u32; 2] = [SHARED + 16, SHARED + 32];
const ORIGINAL: u32 = 0x1122_3344;

#[test]
fn pair_board_layout_includes_the_received_nmi_record() {
    use top_state::file::{assert_locked_layout, layout};
    assert_locked_layout(*b"XBUS", 2, layout::<BoardState>());
}

#[test]
fn cpu_stamp_round_trips_at_the_32x_bus_boundary() {
    let local = ProcessorRequest {
        master: master(1),
        seq: 42,
        addr: SHARED,
        kind: CycleKind::Fetch,
        size: Size::Long,
        request: ProcessorTime { edge: 51 * TICK },
        ..ProcessorRequest::default()
    };
    let board = board_request(local);
    assert_eq!(board.request, top_time::Time::md(51 * TICK));
    assert_eq!(processor_request(board), local);
}

#[derive(Default)]
struct Program {
    words: Vec<u16>,
    literals: Vec<(usize, u32)>,
}

impl Program {
    fn emit(&mut self, op: u16) {
        self.words.push(op);
    }

    fn constant(&mut self, reg: u16, value: u32) {
        self.literals.push((self.words.len(), value));
        self.emit(0xd000 | reg << 8); // MOV.L @(disp,PC),Rn
    }

    fn load(&mut self, src: u16, dst: u16) {
        self.emit(0x6002 | dst << 8 | src << 4); // MOV.L @Rm,Rn
    }

    fn store(&mut self, src: u16, dst: u16) {
        self.emit(0x2002 | dst << 8 | src << 4); // MOV.L Rm,@Rn
    }

    fn write_register(&mut self, addr: u32, value: u32, size: Size) {
        self.constant(0, addr);
        self.constant(1, value);
        self.emit(match size {
            Size::Byte => 0x2010,
            Size::Word => 0x2011,
            Size::Long => 0x2012,
        });
    }

    fn enable_cache(&mut self) {
        self.write_register(0xffff_fe92, 1, Size::Byte);
    }

    fn wait_nonzero(&mut self, addr: u16, dst: u16) {
        self.load(addr, dst);
        self.emit(0x2008 | dst << 8 | dst << 4); // TST Rn,Rn
        self.emit(0x89fc); // BT to the load
    }

    fn sleep(&mut self) {
        self.emit(0x001b);
        self.emit(0x0009);
    }

    fn assemble(mut self, ram: &mut MemBlock, offset: usize) {
        assert_eq!(offset & 3, 0);
        if self.words.len() & 1 != 0 {
            self.emit(0x0009);
        }
        for (i, value) in self.literals {
            let literal = self.words.len() * 2;
            let pc = i * 2;
            let displacement = u8::try_from((literal - ((pc + 4) & !3)) / 4).unwrap();
            self.words[i] |= u16::from(displacement);
            let [a, b, c, d] = value.to_be_bytes();
            self.words
                .extend([u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d])]);
        }
        for (i, word) in self.words.into_iter().enumerate() {
            assert!(ram.set16(offset + 2 * i, word));
        }
    }
}

fn seed(programs: [Program; 2]) -> System<S32x> {
    seed_ranked(programs, false)
}

fn seed_ranked(programs: [Program; 2], reverse: bool) -> System<S32x> {
    seed_profile::<false>(programs, reverse)
}

fn seed_profile<const LINK: bool>(
    programs: [Program; 2],
    reverse: bool,
) -> System<S32xProfile<LINK>> {
    seed_serial::<LINK, false>(programs, reverse)
}

fn seed_serial<const LINK: bool, const PEER: bool>(
    programs: [Program; 2],
    reverse: bool,
) -> System<S32xProfile<LINK, true, PEER>> {
    let mut system = serial_machine(reverse, 1);
    let pair = &mut system.machine.sys.slot.island.pair;
    pair.released = true;
    pair.fixture = true;
    for (i, program) in programs.into_iter().enumerate() {
        let start = SDRAM_BASE + u32::try_from(CODE[i]).unwrap();
        assert!(pair.sdram.write(i * 8, &start.to_be_bytes()));
        assert!(pair.sdram.write(
            i * 8 + 4,
            &(SDRAM_BASE + 0x3e000 + u32::try_from(i).unwrap() * 0x1000).to_be_bytes()
        ));
        program.assemble(&mut pair.sdram, CODE[i]);
    }
    assert!(
        pair.sdram
            .write((SHARED - SDRAM_BASE) as usize, &ORIGINAL.to_be_bytes())
    );
    system
}

fn read(pair: &Sh2Pair, addr: u32) -> u32 {
    let offset = (addr - SDRAM_BASE) as usize;
    u32::from_be_bytes(pair.sdram.bytes()[offset..offset + 4].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BusTrace {
    Grant(Reservation),
    Effect(u16, Apply),
    End(u8, Event),
}

#[derive(Default, Debug, Clone)]
struct Trace(Vec<BusTrace>, Vec<ProbeEvent>);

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

    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        if resource == Resource::PairBus as u16 {
            self.0.push(BusTrace::Grant(*reservation));
        }
    }

    fn apply(&mut self, storage: u16, apply: &Apply) {
        if matches!(apply.source, top_bus::SourceId::Master(id) if id >= master(0)) {
            self.0.push(BusTrace::Effect(storage, *apply));
        }
    }

    fn event(&mut self, id: u8, event: &Event) {
        if id >= master(0) && matches!(event, Event::Cycle { .. }) {
            self.0.push(BusTrace::End(id, *event));
        }
    }

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Infallible> {
        if matches!(event, ProbeEvent::Before { master: id, .. } if *id >= master(0)) {
            self.1.push(*event);
        }
        Flow::Continue
    }
}

impl Trace {
    fn cycles(&self) -> impl Iterator<Item = (u8, Event)> + '_ {
        self.0.iter().filter_map(|event| match event {
            BusTrace::End(id, cycle) => Some((*id, *cycle)),
            _ => None,
        })
    }
}

/// Each role primes a private line, publishes a different longword, polls
/// the other role's mailbox, then reads the same data through both aliases.
fn mailbox(chip: usize) -> Program {
    let mut p = Program::default();
    p.enable_cache();
    p.constant(8, SHARED);
    p.constant(9, SHARED | THROUGH);
    p.constant(10, MAIL[chip] | THROUGH);
    p.constant(11, MAIL[chip ^ 1] | THROUGH);
    p.constant(1, 0x4567 + u32::try_from(chip).unwrap());
    p.load(8, 2);
    p.load(8, 3);
    p.store(1, 9);
    p.store(1, 10);
    p.wait_nonzero(11, 4);
    p.load(8, 5);
    p.load(9, 6);
    if chip == 0 {
        arm_dma(&mut p);
    }
    p.sleep();
    p
}

/// The second program exchanges flags with byte stores to different lanes
/// of the same word. Each role places its working value in a separate
/// mailbox and returns the peer's longword. Only one of the reads primes
/// the line, at a nonzero offset, so the fill begins with the rotated beat.
fn lanes(chip: usize) -> Program {
    let mut p = Program::default();
    p.enable_cache();
    p.constant(7, SHARED + 4);
    p.constant(8, (SHARED | THROUGH) + u32::try_from(chip).unwrap());
    p.constant(9, SHARED | THROUGH);
    p.constant(10, MAIL[chip] | THROUGH);
    p.constant(11, MAIL[chip ^ 1] | THROUGH);
    p.constant(1, if chip == 0 { 0x83 } else { 0x47 });
    p.load(7, 2);
    p.store(1, 10);
    p.emit(0x2810); // MOV.B R1,@R8
    p.wait_nonzero(11, 4);
    p.load(7, 5);
    p.load(9, 6);
    if chip == 1 {
        arm_dma(&mut p);
    }
    p.sleep();
    p
}

struct CountedPlay(RefCell<Vec<SchedulerPath>>);
impl Exec for CountedPlay {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = false;

    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }
    fn observer(&mut self) -> Option<&mut Self::Obs> {
        None
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
    fn path_hit(&self, path: SchedulerPath) {
        self.0.borrow_mut().push(path);
    }
}

fn compare<const LINK: bool>(
    init: impl Fn() -> System<S32xProfile<LINK>>,
    boundaries: &[u64],
    mut pins: impl FnMut(&mut Sh2Pair, u64),
) -> (System<S32xProfile<LINK>>, Trace, Vec<SchedulerPath>) {
    let (mut play, mut counted, mut fast, mut exact, mut audit, mut reload) =
        (init(), init(), init(), init(), init(), init());
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
    e.steps = NonZeroU32::MIN;
    let mut a = Inspect::trace(Trace::default(), TableKind::Audit);
    a.steps = NonZeroU32::MIN;
    let mut slot = reload.slot();
    let mut at = 0;
    let mut rng = 0x4d12_c0de_u32;
    for &end in boundaries {
        pins(&mut play.machine.sys.slot.island.pair, at);
        pins(&mut counted.machine.sys.slot.island.pair, at);
        pins(&mut fast.machine.sys.slot.island.pair, at);
        pins(&mut exact.machine.sys.slot.island.pair, at);
        pins(&mut audit.machine.sys.slot.island.pair, at);
        pins(&mut reload.machine.sys.slot.island.pair, at);
        while at < end {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            at = (at + u64::from(1 + rng % 173)).min(end);
            run(&mut play, &mut Play, at);
            run(&mut counted, &mut paths, at);
            run(&mut fast, &mut f, at);
            run(&mut exact, &mut e, at);
            run(&mut audit, &mut a, at);
            run(&mut reload, &mut Play, at);
            let expected = hash(&mut exact);
            assert_eq!(hash(&mut play), expected, "Play at {at}");
            assert_eq!(hash(&mut counted), expected, "counted Play at {at}");
            assert_eq!(hash(&mut fast), expected, "Fast at {at}");
            assert_eq!(hash(&mut audit), expected, "Audit at {at}");
            assert_eq!(hash(&mut reload), expected, "reload at {at}");
            assert_eq!(f.obs.0, e.obs.0, "Fast trace at {at}");
            assert_eq!(a.obs.0, e.obs.0, "Audit trace at {at}");
            reload.save(&mut slot).unwrap();
            reload.load(&mut slot).unwrap();
        }
    }
    let mut whole = init();
    let mut from = 0;
    for &end in boundaries {
        pins(&mut whole.machine.sys.slot.island.pair, from);
        run(&mut whole, &mut Play, end);
        from = end;
    }
    assert_eq!(hash(&mut whole), hash(&mut play));
    (play, e.obs, paths.0.into_inner())
}

#[test]
fn mailbox_contends_then_exchanges_uncached_values() {
    let (play, trace, paths) = exchange(mailbox, 0);
    let pair = &play.machine.sys.slot.island.pair;
    check_exchange_dma(pair, &trace, 0, 0x4568);
    assert_eq!(pair.cpu[0].state().regs.r[4], 0x4568);
    assert_eq!(pair.cpu[1].state().regs.r[4], 0x4567);
    for cpu in &pair.cpu {
        assert_eq!(cpu.state().regs.r[2], ORIGINAL);
        assert_eq!(cpu.state().regs.r[3], ORIGINAL);
        assert_eq!(cpu.state().regs.r[5], ORIGINAL);
        assert_eq!(cpu.state().regs.r[6], read(pair, SHARED));
    }
    assert_eq!(read(pair, SHARED), 0x4568);
    let writes = shared_writes(&trace);
    assert_eq!(writes.len(), 2);
    assert_eq!(
        (writes[0].0, writes[0].4, writes[1].0, writes[1].4),
        (3, 0x4567, 4, 0x4568)
    );
    assert!(
        writes
            .iter()
            .all(|&(_, _, grant, effect, _)| effect - grant == 4 * TICK)
    );
    assert!(
        writes[1].1 < writes[0].3 && writes[0].3 <= writes[1].2,
        "{writes:?}"
    );
    for chip in 0..2 {
        let beats: Vec<_> = trace
            .cycles()
            .filter_map(|(id, event)| match event {
                Event::Cycle {
                    kind: CycleKind::Read,
                    addr,
                    grant,
                    effect,
                    ..
                } if id == master(chip) && (SHARED..SHARED + 16).contains(&addr) => {
                    Some((addr, grant, effect))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            beats.iter().map(|b| b.0).collect::<Vec<_>>(),
            [SHARED + 4, SHARED + 8, SHARED + 12, SHARED]
        );
        assert_eq!(beats[3].2 - beats[0].1, 12 * TICK);
        assert!(beats.windows(2).all(|pair| pair[0].2 == pair[1].1));
    }
    need(
        &paths,
        &[
            SchedulerPath::X32PairBatch,
            SchedulerPath::X32PairContend,
            SchedulerPath::X32PairRetain,
            SchedulerPath::X32PairPost,
            SchedulerPath::X32PairGrant,
            SchedulerPath::X32PairReceipt,
            SchedulerPath::X32PairRead,
            SchedulerPath::X32PairWrite,
            SchedulerPath::X32PairIo,
            SchedulerPath::X32PairDormant,
        ],
    );
}

#[test]
fn byte_lane_program_and_rotated_mid_fill_cuts_match() {
    let (play, trace, _) = exchange(lanes, 1);
    let pair = &play.machine.sys.slot.island.pair;
    check_exchange_dma(pair, &trace, 1, 0x8347_3344);
    assert_eq!(read(pair, SHARED), 0x8347_3344);
    assert_eq!(pair.cpu[0].state().regs.r[4], 0x47);
    assert_eq!(pair.cpu[1].state().regs.r[4], 0x83);
    for (chip, cpu) in pair.cpu.iter().enumerate() {
        assert_eq!(cpu.state().regs.r[5], 0);
        let beats = trace
            .cycles()
            .filter_map(|(id, event)| match event {
                Event::Cycle {
                    kind: CycleKind::Read,
                    addr,
                    ..
                } if id == master(chip) && (SHARED..SHARED + 16).contains(&addr) => Some(addr),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(beats, [SHARED + 8, SHARED + 12, SHARED, SHARED + 4]);
    }
    let writes = shared_writes(&trace);
    assert_eq!(writes.len(), 2);
    assert!(
        writes
            .iter()
            .all(|&(_, _, grant, effect, _)| effect - grant == 2 * TICK)
    );
    assert!(
        writes[1].1 < writes[0].3 && writes[0].3 <= writes[1].2,
        "{writes:?}"
    );
    let mut fill = seed([lanes(0), lanes(1)]);
    let mut slot = fill.slot();
    let grant = trace
        .cycles()
        .find_map(|(id, event)| match event {
            Event::Cycle { addr, grant, .. } if id == master(0) && addr == SHARED + 8 => {
                Some(grant)
            }
            _ => None,
        })
        .unwrap();
    // Every tick of the first fill, including effect and release equality.
    for at in grant..=grant + 12 * TICK + 1 {
        run(&mut fill, &mut Play, at);
        fill.save(&mut slot).unwrap();
        fill.load(&mut slot).unwrap();
    }
}

#[test]
fn rotated_fills_match_one_step_exact_at_every_tick() {
    for offset in [0, 4, 8, 12] {
        let init = || {
            let mut reader = Program::default();
            reader.enable_cache();
            reader.constant(8, SHARED + offset);
            reader.load(8, 1);
            reader.sleep();
            seed([reader, sleep_program()])
        };
        let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
        trace.steps = NonZeroU32::MIN;
        run_pair(&mut init(), &mut trace, 8400);
        let grants: Vec<_> = trace
            .obs
            .cycles()
            .filter_map(|(id, event)| match event {
                Event::Cycle { addr, grant, .. }
                    if id == master(0) && (SHARED..SHARED + 16).contains(&addr) =>
                {
                    Some((addr, grant))
                }
                _ => None,
            })
            .collect();
        assert_eq!(grants.len(), 4);
        let (addr, start) = grants[0];
        assert_eq!(addr, SHARED + ((offset + 4) & 15));
        let mut play = init();
        let mut reset = play.slot();
        play.save(&mut reset).unwrap();
        let (mut ps, mut pc) = play.hash_tools();
        let mut exact = init();
        let (mut es, mut ec) = exact.hash_tools();
        let mut reference = CountedExact(RefCell::new(Vec::new()));
        // Each candidate runs uninterrupted across all preceding beats.
        for cut in start..=start + 12 * TICK + 1 {
            play.load(&mut reset).unwrap();
            run_pair(&mut play, &mut Play, cut);
            run_pair(&mut exact, &mut reference, cut);
            assert_eq!(
                play.state_hash(&mut ps, &mut pc).unwrap(),
                exact.state_hash(&mut es, &mut ec).unwrap(),
                "offset {offset}, cut {cut}"
            );
        }
    }
}

#[test]
fn inline_sdram_holds_off_a_peer_select_until_release() {
    let init = || seed_profile::<true>([bus_loop(), sleep_program()], false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    run_pair(&mut init(), &mut trace, 8400);
    let (select, end) = trace
        .obs
        .cycles()
        .find_map(|(id, event)| match event {
            Event::Cycle {
                addr, grant, end, ..
            } if id == master(0) && grant > 2000 && addr == SHARED | THROUGH => Some((grant, end)),
            _ => None,
        })
        .unwrap();
    let mut play = init();
    let mut exact = init();
    let peer = select + 2 * TICK;
    for machine in [&mut play, &mut exact] {
        run_pair(machine, &mut Play, select - 1);
        assert!(machine.machine.sys.slot.island.pair.dormant[1]);
        start_peer_at(&mut machine.machine.sys.slot.island.pair, peer);
    }
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    let mut reference = CountedExact(RefCell::new(Vec::new()));
    // Cross both the competing select and the inline release in one call.
    run_pair(&mut play, &mut paths, end + 1);
    run_pair(&mut exact, &mut reference, end + 1);
    assert_eq!(hash(&mut play), hash(&mut exact));
    let record = &play.machine.sys.slot.island.pair.records[1];
    assert_eq!(record.req().request.edge, peer);
    assert_eq!(record.timing().grant, end);
    need(&paths.0.into_inner(), &[SchedulerPath::X32PairInline]);
    assert!(
        !reference
            .0
            .into_inner()
            .iter()
            .any(|p| matches!(p, SchedulerPath::X32PairInline))
    );
}

fn shared_writes(trace: &Trace) -> Vec<(u8, u64, u64, u64, u32)> {
    trace
        .cycles()
        .filter_map(|(id, event)| match event {
            Event::Cycle {
                kind: CycleKind::Write,
                addr,
                request,
                grant,
                effect,
                data,
                ..
            } if addr & !3 == SHARED | THROUGH => Some((id, request, grant, effect, data)),
            _ => None,
        })
        .collect()
}

fn check_exchange_dma(pair: &Sh2Pair, trace: &Trace, chip: usize, expected: u32) {
    let request = EXCHANGE_DREQ + 5 * TICK;
    assert_eq!(pair.cpu[chip].last_interrupt(), Some(request + 17 * TICK));
    assert_eq!(read(pair, IRQ_OUT), 0x5a);
    assert_eq!(read(pair, DMA_DEST), 0);
    assert_eq!(read(pair, DMA_DEST + 4), expected);
    let (id, cycle) = trace
        .cycles()
        .find(|&(id, _)| id == master(chip + CHIP))
        .unwrap();
    assert_eq!(id, master(chip + CHIP));
    assert!(
        matches!(cycle, Event::Cycle { addr, grant, effect, data, .. }
        if addr == SHARED | THROUGH && grant == request && effect == request + 12 * TICK && data == expected)
    );
}

fn need(paths: &[SchedulerPath], required: &[SchedulerPath]) {
    for &path in required {
        assert!(
            paths.iter().any(|&hit| hit as usize == path as usize),
            "missing path {}",
            path as usize
        );
    }
}

fn sleep_program() -> Program {
    let mut p = Program::default();
    p.sleep();
    p
}

const DREQ_AT: u64 = 8400;
const DMA_DEST: u32 = SHARED + 0x40;
const IRQ_OUT: u32 = SHARED + 0x50;

fn arm_dma(p: &mut Program) {
    p.constant(0, SDRAM_BASE + 0x600);
    p.emit(0x402e); // LDC R0,VBR
    p.emit(0xe000); // MOV #0,R0
    p.emit(0x400e); // LDC R0,SR
    for (i, control) in [0x801, 0x825].into_iter().enumerate() {
        let start = 0xffff_ff80 + u32::try_from(i).unwrap() * 16;
        p.write_register(start, SHARED | THROUGH, Size::Long);
        p.write_register(
            start + 4,
            (DMA_DEST + u32::try_from(i).unwrap() * 4) | THROUGH,
            Size::Long,
        );
        p.write_register(start + 8, 1, Size::Long);
        p.write_register(start + 12, control, Size::Long);
    }
    p.write_register(0xffff_ffa8, 0x55, Size::Long);
    p.write_register(0xffff_fee2, 0x0f00, Size::Word);
    p.write_register(0xffff_ffb0, 1, Size::Long);
}

fn dma_program() -> Program {
    let mut p = Program::default();
    arm_dma(&mut p);
    p.sleep();
    p
}

fn install_handler<const LINK: bool>(system: &mut System<S32xProfile<LINK>>) {
    let pair = &mut system.machine.sys.slot.island.pair;
    let handler = SDRAM_BASE + 0x1800;
    assert!(pair.sdram.write(0x600 + 0x55 * 4, &handler.to_be_bytes()));
    let mut code = Program::default();
    code.constant(8, IRQ_OUT | THROUGH);
    code.emit(0xe15a); // MOV #$5a,R1
    code.store(1, 8);
    code.sleep();
    code.assemble(&mut pair.sdram, 0x1800);
}

fn dma_fixture() -> System<S32x> {
    let mut system = seed([dma_program(), sleep_program()]);
    install_handler(&mut system);
    system
}

fn dma_pins_at(pair: &mut Sh2Pair, chip: usize, at: u64, trigger: u64) {
    let cpu = &mut pair.cpu[chip];
    match at {
        0 => cpu.sample_dreq(0, true, at),
        _ if at == trigger => cpu.sample_dreq(0, false, at),
        _ if at == trigger + TICK => cpu.sample_dreq(0, true, at),
        _ if at == trigger + 2 * TICK => cpu.sample_dreq(1, true, at),
        _ => {}
    }
}

fn dma_pins(pair: &mut Sh2Pair, at: u64) {
    dma_pins_at(pair, 0, at, DREQ_AT);
}

const EXCHANGE_DREQ: u64 = 12600;

fn exchange(
    init: impl Fn(usize) -> Program,
    chip: usize,
) -> (System<S32x>, Trace, Vec<SchedulerPath>) {
    compare(
        || {
            let mut system = seed([init(0), init(1)]);
            install_handler(&mut system);
            system
        },
        &[
            EXCHANGE_DREQ,
            EXCHANGE_DREQ + TICK,
            EXCHANGE_DREQ + 2 * TICK,
            EXCHANGE_DREQ + 1800,
        ],
        |pair, at| dma_pins_at(pair, chip, at, EXCHANGE_DREQ),
    )
}

#[test]
fn later_eligible_dreq_runs_in_its_own_slot_and_wakes_the_cpu() {
    let (play, trace, paths) = compare(
        dma_fixture,
        &[
            DREQ_AT,
            DREQ_AT + TICK,
            DREQ_AT + 2 * TICK,
            DREQ_AT + 5 * TICK,
            DREQ_AT + 5 * TICK + 1,
            DREQ_AT + 21 * TICK + 1, // DMA IRQ is pending at this cut.
            DREQ_AT + 1800,
        ],
        dma_pins,
    );
    let pair = &play.machine.sys.slot.island.pair;
    let dma: Vec<_> = trace
        .cycles()
        .filter_map(|(id, event)| match event {
            Event::Cycle {
                kind,
                addr,
                request,
                grant,
                effect,
                data,
                ..
            } if id == master(2) => Some((kind, addr, request, grant, effect, data)),
            _ => None,
        })
        .collect();
    let request = DREQ_AT + 5 * TICK;
    let read_end = request + 12 * TICK;
    let write_end = read_end + 4 * TICK;
    assert_eq!(
        dma,
        [
            (
                CycleKind::Read,
                SHARED | THROUGH,
                request,
                request,
                read_end,
                ORIGINAL
            ),
            (
                CycleKind::Write,
                (DMA_DEST + 4) | THROUGH,
                read_end,
                read_end,
                write_end,
                ORIGINAL
            ),
        ]
    );
    assert_eq!(read(pair, DMA_DEST), 0);
    assert_eq!(read(pair, DMA_DEST + 4), ORIGINAL);
    assert_eq!(pair.cpu[0].last_interrupt(), Some(write_end + TICK));
    assert_eq!(read(pair, IRQ_OUT), 0x5a);
    need(
        &paths,
        &[SchedulerPath::X32PairDma, SchedulerPath::X32PairWake],
    );
}

#[test]
fn exclusive_dma_cut_leaves_select_unposted() {
    let mut system = dma_fixture();
    for at in [0, DREQ_AT, DREQ_AT + TICK, DREQ_AT + 2 * TICK] {
        run(&mut system, &mut Play, at);
        dma_pins(&mut system.machine.sys.slot.island.pair, at);
    }
    let at = DREQ_AT + 5 * TICK;
    let floor = at + 2 * TICK;
    assert_eq!(
        system.machine.sys.slot.island.pair.dma_frontiers(floor)[0],
        floor
    );
    run(&mut system, &mut Play, at);
    assert_eq!(
        system.machine.sys.slot.island.pair.records[2].phase(),
        RecordPhase::Idle
    );
    run(&mut system, &mut Play, at + 1);
    let record = &system.machine.sys.slot.island.pair.records[2];
    assert_eq!(record.phase(), RecordPhase::Granted);
    assert_eq!(record.req().request.edge, at);
}

fn serial_program(chip: usize, source: usize) -> Program {
    let mut p = Program::default();
    if chip == source {
        // Leave the peer asleep with its receiver armed before the SSR select.
        for _ in 0..8 {
            p.emit(0x0009);
        }
    }
    p.write_register(0xffff_fe00, 0x80, Size::Byte);
    // The test sender uses a longer period so the peer is armed before the
    // first bit in both clock roles.
    p.write_register(0xffff_fe01, 7, Size::Byte);
    p.write_register(
        0xffff_fe02,
        if chip == source { 0x30 } else { 0x32 },
        Size::Byte,
    );
    p.write_register(0xffff_fe03, [0x93, 0x6a][chip], Size::Byte);
    p.constant(0, 0xffff_fe04);
    p.emit(0x6100); // MOV.B @R0,R1, arm SSR flag clear
    p.emit(0xe104); // MOV #4,R1
    p.emit(0x2010); // MOV.B R1,@R0
    p
}

fn serial_fixture(source: usize) -> System<S32xProfile<true>> {
    let programs = [0, 1].map(|chip| {
        let mut p = serial_program(chip, source);
        p.sleep();
        p
    });
    seed_profile(programs, false)
}

#[test]
fn sci_bit_at_the_private_window_edge() {
    // At SSR's write effect the shifter drives the first bit. Each SCK
    // thereafter samples both old TXD pins before either shifter advances.
    for source in 0..2 {
        let mut system = serial_fixture(source);
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        run_pair(&mut system, &mut reference, 12000);
        let (select, grant, effect) = reference
            .obs
            .cycles()
            .find_map(|(id, event)| match event {
                Event::Cycle {
                    kind: CycleKind::IoWrite,
                    addr: 0xffff_fe04,
                    request,
                    grant,
                    effect,
                    ..
                } if id == master(source) => Some((request, grant, effect)),
                _ => None,
            })
            .unwrap();
        let mut play = serial_fixture(source);
        run_pair(&mut play, &mut Play, select);
        let peer = source ^ 1;
        let table = S32xProfile::<true>::table(TableKind::Fast);
        let mut runner = Play;
        let exec = Execution::for_test(&mut runner, NEVER, table);
        let pair = &play.machine.sys.slot.island.pair;
        // An unseen uncontended select has exactly the grant-to-effect
        // interval available. A granted write has only its remaining time.
        assert_eq!(grant, select);
        assert_eq!(pair.cpu_frontiers()[source], select);
        assert_eq!(effect - grant, 11 * TICK);
        assert_eq!(
            pair.private_limit(&exec, peer, select, None, NEVER, NEVER),
            effect
        );
        run_pair(&mut play, &mut Play, effect);
        let pair = &play.machine.sys.slot.island.pair;
        assert!(pair.cpu[source].serial_txd());
        assert_eq!(
            pair.private_limit(&exec, peer, NEVER, pair.ready_retry(), NEVER, NEVER),
            effect
        );
        assert_eq!(pair.cpu[source].next_sci_edge(), None);
        run_pair(&mut play, &mut Play, effect + 1);
        assert_eq!(
            play.machine.sys.slot.island.pair.cpu[source].serial_txd(),
            source == 0
        );
        let period = 16 * (7 + 1) * TICK;
        let bit1 = effect + period;
        let bit8 = effect + 8 * period;
        assert_eq!(
            play.machine.sys.slot.island.pair.cpu[source].next_sci_edge(),
            Some(bit1)
        );
        run_pair(&mut play, &mut Play, bit8);
        let pair = &play.machine.sys.slot.island.pair;
        assert_eq!(pair.cpu[source].next_sci_edge(), Some(bit8));
        assert_eq!(pair.cpu[source].serial_txd(), source == 0);
        assert_eq!(
            pair.cpu[peer].state().peripherals.serial_register(4) & 0x40,
            0
        );
        run_pair(&mut play, &mut Play, bit8 + 1);
        let rx = &play.machine.sys.slot.island.pair.cpu[peer]
            .state()
            .peripherals;
        assert_eq!(rx.serial_register(4) & 0x40, 0x40);
        assert_eq!(rx.serial_register(5), [0x93, 0x6a][source]);
    }
}

#[test]
fn active_sci_profiles_match_at_seeded_cuts() {
    fn check<const LINK: bool>() {
        let init = || {
            let mut source = serial_program(0, 0);
            source.sleep();
            let mut receiver = serial_program(1, 0);
            receiver.enable_cache();
            receiver.emit(0x7201); // ADD #1,R2
            receiver.emit(0xaffd); // BRA to the ADD
            receiver.emit(0x0009);
            seed_profile::<LINK>([source, receiver], false)
        };
        let (play, _, paths) = compare(init, &[15_000], |_, _| {});
        let rx = &play.machine.sys.slot.island.pair.cpu[1].state().peripherals;
        assert_eq!(rx.serial_register(4) & 0x40 != 0, LINK);
        assert_eq!(rx.serial_register(5), if LINK { 0x93 } else { 0 });
        assert_eq!(
            paths
                .iter()
                .any(|p| matches!(p, SchedulerPath::X32PairSerial)),
            LINK
        );
    }
    check::<true>();
    check::<false>();
}

#[test]
fn peer_turns_preserve_the_optional_sci_wire() {
    fn check<const LINK: bool>() {
        let make = || {
            let programs = [0, 1].map(|chip| {
                let mut program = serial_program(chip, 0);
                program.sleep();
                program
            });
            seed_serial::<LINK, true>(programs, false)
        };
        let mut play = make();
        let mut exact = make();
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        run(&mut exact, &mut reference, 15_000);
        for cut in [349, 350, 351, 2_412, 6_003, 8_947, 15_000] {
            run(&mut play, &mut Play, cut);
        }
        let rx = &play.machine.sys.slot.island.pair.cpu[1].state().peripherals;
        assert_eq!(rx.serial_register(4) & 0x40 != 0, LINK);
        assert_eq!(rx.serial_register(5), if LINK { 0x93 } else { 0 });
        assert_eq!(hash(&mut play), hash(&mut exact));
    }
    check::<true>();
    check::<false>();
}

#[test]
fn sci_clocks_the_old_peer_bit_on_the_ssr_write_edge() {
    // All times are MD reference ticks (7 per S clock). The master arms
    // at 2520, BRR=7: its eighth SCK is 2520 + 8 * 128 * 7 = 9688.
    // Delay the slave's reset release so its SSR select is at 9611.
    const SCK: u64 = 9688;
    const SELECT: u64 = SCK - 11 * TICK;
    let mut system = serial_fixture(0);
    start_chip_at(&mut system.machine.sys.slot.island.pair, 1, 7532);
    run_pair(&mut system, &mut Play, SELECT);
    let pair = &system.machine.sys.slot.island.pair;
    let frontier = pair.cpu_frontiers()[1];
    let mut runner = Play;
    let exec = Execution::for_test(
        &mut runner,
        NEVER,
        S32xProfile::<true>::table(TableKind::Fast),
    );
    assert_eq!(frontier, SELECT);
    assert_eq!(pair.cpu[0].next_sci_edge(), Some(SCK));
    assert_eq!(
        pair.private_limit(&exec, 0, frontier, None, NEVER, NEVER),
        SCK
    );

    run_pair(&mut system, &mut Play, SCK);
    let pair = &system.machine.sys.slot.island.pair;
    let write = &pair.records[1];
    assert_eq!(
        (
            write.req().addr,
            write.timing().grant,
            write.timing().effect
        ),
        (0xffff_fe04, SELECT, Some(SCK))
    );
    assert!(pair.cpu[1].serial_txd());
    assert_eq!(pair.cpu[0].state().peripherals.serial_register(4) & 0x40, 0);

    // SCK samples idle high as bit 7 before the write drives 0x6a bit 0 low.
    run_pair(&mut system, &mut Play, SCK + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert!(!pair.cpu[1].serial_txd());
    assert_eq!(pair.cpu[0].state().peripherals.serial_register(5), 0xff);
    assert_ne!(pair.cpu[0].state().peripherals.serial_register(4) & 0x40, 0);
}

/// Clock source for the RXI fixtures: a synchronous frame at 128 S clocks
/// per bit. With `shorten`, cached code spins that many times and then
/// writes BRR = 0 inside the last bit, so the eighth SCK comes one S clock
/// after that write lands.
fn rxi_source(shorten: Option<u32>) -> Program {
    let mut p = Program::default();
    // Let the receiver arm before the first bit.
    for _ in 0..40 {
        p.emit(0x0009);
    }
    p.enable_cache();
    p.write_register(0xffff_fe00, 0x80, Size::Byte);
    p.write_register(0xffff_fe01, 7, Size::Byte);
    p.write_register(0xffff_fe02, 0x30, Size::Byte);
    p.write_register(0xffff_fe03, 0x93, Size::Byte);
    p.constant(3, shorten.unwrap_or(0));
    p.constant(2, 0xffff_fe01);
    p.constant(0, 0xffff_fe04);
    p.emit(0x6100); // MOV.B @R0,R1, arm SSR flag clear
    p.emit(0xe104); // MOV #4,R1
    p.emit(0x2010); // MOV.B R1,@R0, start the frame
    if shorten.is_none() {
        p.sleep();
        return p;
    }
    p.emit(0xe100); // MOV #0,R1
    // Keep the loop and the write in one cache line: the write's select
    // is then the first bus request after a run of bus-free phases.
    while p.words.len() % 8 != 0 {
        p.emit(0x0009);
    }
    p.emit(0x4310); // DT R3
    p.emit(0x8bfd); // BF to the DT
    p.emit(0x2210); // MOV.B R1,@R2
    p.emit(0xaffe); // BRA .
    p.emit(0x0009);
    p
}

/// Externally clocked receiver that enables RXI and then runs from cache.
fn rxi_receiver() -> Program {
    let mut p = Program::default();
    p.constant(0, SDRAM_BASE + 0x600);
    p.emit(0x402e); // LDC R0,VBR
    p.emit(0xe000); // MOV #0,R0
    p.emit(0x400e); // LDC R0,SR
    p.write_register(0xffff_fe62, 0x0055, Size::Word); // RXI vector
    p.write_register(0xffff_fe60, 0xf000, Size::Word); // SCI level 15
    p.write_register(0xffff_fe00, 0x80, Size::Byte);
    p.write_register(0xffff_fe02, 0x52, Size::Byte); // RIE, RE, external SCK
    p.enable_cache();
    for _ in 0..5 {
        p.emit(0x7201); // ADD #1,R2
    }
    p.emit(0xaff9); // BRA to the first ADD
    p.emit(0x0009);
    p
}

fn rxi_fixture(shorten: Option<u32>) -> System<S32xProfile<true>> {
    let mut system = seed_profile([rxi_source(shorten), rxi_receiver()], false);
    install_handler(&mut system);
    system
}

/// The peer's SCK is the only thing that can stop this receiver: the
/// source sleeps with its frame in flight, so it has no frontier. No cut
/// falls on the eighth SCK, so the private window has to stop there.
#[test]
fn cached_receiver_takes_rxi_on_the_peer_clock_edge() {
    const SCK: u64 = 13_027;
    let (mut play, mut exact) = (rxi_fixture(None), rxi_fixture(None));
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for cut in [12_500, 16_000] {
        run_pair(&mut play, &mut Play, cut);
        run_pair(&mut exact, &mut reference, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        let pair = &play.machine.sys.slot.island.pair;
        let receiver = pair.cpu[1].state();
        if cut < SCK {
            assert_eq!(pair.cpu[0].next_sci_edge(), Some(SCK));
            assert_eq!(receiver.peripherals.serial_register(4) & 0x40, 0);
            assert_eq!(pair.cpu[1].last_interrupt(), None);
        } else {
            assert_eq!(receiver.peripherals.serial_register(5), 0x93);
            // The request has no timestamp. The ID sample taken one S clock
            // before the SCK accepts it (U-0331).
            assert_eq!(pair.cpu[1].last_interrupt(), Some(SCK - TICK));
        }
    }
    assert_eq!(read(&play.machine.sys.slot.island.pair, IRQ_OUT), 0x5a);
}

/// A window may pass the peer's frontier by the SCI lead and no further.
/// Here the peer's write lands 11 S clocks after its select and the SCK
/// it causes follows one S clock later and completes the receiver's byte.
/// A lead of 13 S clocks takes the receiver past that SCK at 231 spins.
#[test]
fn sck_one_clock_after_a_peer_write_meets_the_receiver_in_time() {
    for spins in 222..232 {
        let (mut play, mut exact) = (rxi_fixture(Some(spins)), rxi_fixture(Some(spins)));
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        for cut in [12_000, 14_000] {
            run_pair(&mut play, &mut Play, cut);
            run_pair(&mut exact, &mut reference, cut);
            assert_eq!(
                hash(&mut play),
                hash(&mut exact),
                "{spins} spins, cut {cut}"
            );
        }
        let (select, effect) = reference
            .obs
            .cycles()
            .filter_map(|(id, event)| match event {
                Event::Cycle {
                    kind: CycleKind::IoWrite,
                    addr: 0xffff_fe01,
                    request,
                    effect,
                    ..
                } if id == master(0) => Some((request, effect)),
                _ => None,
            })
            .nth(1)
            .unwrap();
        assert_eq!(effect - select, 11 * TICK);
        // SCK at effect + 1 S clock, accepted by the ID sample before it.
        let receiver = &play.machine.sys.slot.island.pair.cpu[1];
        assert_eq!(receiver.last_interrupt(), Some(effect), "{spins} spins");
        let receiver = receiver.state();
        assert_ne!(receiver.peripherals.serial_register(4) & 0x40, 0);
    }
}

#[test]
fn either_chip_can_clock_the_synchronous_pair() {
    for source in 0..2 {
        let mut system = serial_fixture(source);
        let mut paths = CountedPlay(RefCell::new(Vec::new()));
        run(&mut system, &mut paths, 12000);
        let pair = &system.machine.sys.slot.island.pair;
        for (cpu, byte) in pair.cpu.iter().zip([0x6a, 0x93]) {
            assert_eq!(cpu.state().peripherals.serial_register(4) & 0x64, 0x44);
            assert_eq!(cpu.state().peripherals.serial_register(5), byte);
        }
        let paths = paths.0.into_inner();
        need(&paths, &[SchedulerPath::X32PairSerial]);
        assert_eq!(
            paths
                .iter()
                .filter(|path| matches!(path, SchedulerPath::X32PairSerial))
                .count(),
            8
        );
    }
}

#[test]
fn fti_capture_and_external_frt_clock_are_distinct_on_either_chip() {
    for chip in 0..2 {
        let frt = || {
            let mut p = Program::default();
            p.write_register(0xffff_fe16, 0x83, Size::Byte);
            p.sleep();
            p
        };
        let mut system = seed([frt(), frt()]);
        run(&mut system, &mut Play, 1800);
        let before = system
            .machine
            .sys
            .slot
            .island
            .pair
            .cpu
            .each_ref()
            .map(|cpu| cpu.state().peripherals.frt_count_capture());
        for (at, capture) in [
            (1800, None),
            (1807, Some(false)),
            (1814, Some(true)),
            (1821, None),
        ] {
            run(&mut system, &mut Play, at);
            let cpu = &mut system.machine.sys.slot.island.pair.cpu[chip];
            if let Some(rising) = capture {
                cpu.frt_capture(rising, at);
            } else {
                cpu.frt_clock(at);
            }
        }
        let pair = &system.machine.sys.slot.island.pair;
        assert_eq!(
            pair.cpu[chip].state().peripherals.frt_count_capture(),
            (before[chip].0 + 2, before[chip].0 + 1)
        );
        assert_eq!(
            pair.cpu[chip ^ 1].state().peripherals.frt_count_capture(),
            before[chip ^ 1]
        );
    }
}

#[test]
fn simultaneous_select_and_same_edge_handover_follow_wired_priority() {
    // At 0 both reset-PC requests are visible. With one 12-S SDRAM
    // transaction at a time, the older survivor gets the bus at 84.
    // The first CPU's SP request is exposed at 84, and waits until 168.
    for reverse in [false, true] {
        let mut system = seed_ranked([sleep_program(), sleep_program()], reverse);
        let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
        run(&mut system, &mut audit, 336);
        let cycles = audit
            .obs
            .cycles()
            .map(|(id, event)| match event {
                Event::Cycle {
                    addr,
                    request,
                    grant,
                    effect,
                    end,
                    ..
                } => (id, addr, request, grant, effect, end),
                _ => unreachable!(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            cycles,
            [
                (3, 0, 0, 0, 84, 84),
                (4, 0, 0, 84, 168, 168),
                (3, 4, 84, 168, 252, 252),
            ]
        );
        assert_eq!(
            system.machine.sys.slot.island.pair.records[1].pending_effect(),
            Some(336)
        );
    }
}

#[test]
fn pair_image_checks_posted_tokens_and_occupancy() {
    let mut system = seed([sleep_program(), sleep_program()]);
    run(&mut system, &mut Play, 1);
    let valid = system.machine.sys.slot.island.pair.state();
    assert_eq!(Sh2Pair::validate(&valid), Ok(()));
    let mut tampered = valid;
    tampered.edge = 0;
    assert_eq!(Sh2Pair::validate(&tampered), Err(StateError::InvalidScalar));
    let mut tampered = valid;
    tampered.records[1] = tampered.records[0];
    assert_eq!(Sh2Pair::validate(&tampered), Err(StateError::InvalidScalar));
    let pair = &mut system.machine.sys.slot.island.pair;
    let req = *pair.records[1].req();
    let timing = pair_timing(&req, None, 0);
    assert!(pair.records[1].grant(Storage::X32Sdram as u16, timing, 1));
    let mut play = Play;
    let mut exec = Execution::for_test(&mut play, 1, S32x::table(TableKind::Fast));
    pair.run_slot(
        1,
        Some(Receipt::Grant(Retry::new(&req, 0), timing)),
        0,
        1,
        &mut exec,
    );
    assert_eq!(
        Sh2Pair::validate(&pair.state()),
        Err(StateError::InvalidScalar)
    );
    let mut tampered = valid;
    tampered.wake[0] = Some(TICK);
    assert_eq!(Sh2Pair::validate(&tampered), Err(StateError::InvalidScalar));
}

#[test]
fn unmapped_pair_read_does_not_wrap_the_sdram() {
    let mut p = Program::default();
    p.constant(9, (SDRAM_BASE + SDRAM_LEN) | THROUGH);
    p.load(9, 6);
    p.emit(0x8491); // MOV.B @(1,R9),R0
    p.sleep();
    let mut system = seed([p, sleep_program()]);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run_pair(&mut system, &mut trace, 3000);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.cpu[0].state().regs.r[6], u32::MAX);
    assert_eq!(pair.cpu[0].state().regs.r[0], u32::MAX);
    assert_eq!(read(pair, SHARED), ORIGINAL);
    assert!(trace.obs.cycles().any(|(id, event)| {
        id == master(0)
            && matches!(event, Event::Cycle { addr, status: CycleStatus::OpenBus, .. }
                if addr == (SDRAM_BASE + SDRAM_LEN) | THROUGH)
    }));
    // The record of a byte cycle carries one byte lane, not a longword.
    assert!(trace.obs.cycles().any(|(id, event)| {
        id == master(0)
            && matches!(event, Event::Cycle { addr, data: 0xff, status: CycleStatus::OpenBus, .. }
                if addr == (SDRAM_BASE + SDRAM_LEN + 1) | THROUGH)
    }));
    assert!(trace.obs.cycles().any(|(id, event)| {
        id == master(0)
            && matches!(
                event,
                Event::Cycle {
                    addr: 0,
                    status: CycleStatus::Ok,
                    ..
                }
            )
    }));
}

fn bus_loop() -> Program {
    let mut p = Program::default();
    p.constant(8, SHARED | THROUGH);
    p.load(8, 1);
    p.emit(0xaffd); // BRA to the load
    p.emit(0x0009); // delay slot
    p
}

fn cached_loop() -> Program {
    let mut p = Program::default();
    p.enable_cache();
    for _ in 0..6 {
        p.emit(0x7101); // ADD #1,R1
    }
    p.emit(0xaff8); // BRA to the first ADD
    p.emit(0x0009);
    p
}

#[test]
fn private_windows_follow_the_active_cpu_rows() {
    use crate::ResourceTable;
    use crate::x32::{FAST, X_MASK};

    const PEERS: ResourceTable = ResourceTable {
        touchers: &{
            let mut rows = [0; Resource::COUNT];
            let mut i = 0;
            while i < rows.len() {
                rows[i] = FAST.touchers[i];
                i += 1;
            }
            rows[Resource::MasterSh2Private as usize] = X_MASK;
            rows[Resource::SlaveSh2Private as usize] = X_MASK;
            rows
        },
        ..FAST
    };
    let run = |table| {
        let mut system = seed([cached_loop(), cached_loop()]);
        run_pair(&mut system, &mut Play, 8400);
        let mut paths = CountedPlay(RefCell::new(Vec::new()));
        let mut exec = Execution::for_test(&mut paths, 16800, table);
        system.machine.sys.slot.island.pair.run(&mut exec, 16800);
        let paths = paths.0.into_inner();
        let batches = paths
            .iter()
            .filter(|p| matches!(p, SchedulerPath::X32PairBatch))
            .count();
        (hash(&mut system), batches)
    };
    let (state, batches) = run(&FAST);
    let (coupled_state, coupled_batches) = run(&PEERS);
    assert_eq!(state, coupled_state);
    // Warm lines, no selects or device events: each CPU needs one entry.
    assert_eq!(batches, 2);
    assert_ne!(coupled_batches, batches);
}

#[test]
fn private_window_stops_for_dma_on_the_chip_that_samples_its_irq() {
    let mut system = dma_fixture();
    let grant = DREQ_AT + 5 * TICK;
    for cut in [DREQ_AT, DREQ_AT + TICK, DREQ_AT + 2 * TICK, grant + 1] {
        run_pair(&mut system, &mut Play, cut);
        dma_pins(&mut system.machine.sys.slot.island.pair, cut);
    }
    let pair = &mut system.machine.sys.slot.island.pair;
    let retry = pair.ready_retry().unwrap();
    assert_eq!(retry.slot(), CHIP);
    let cut = retry.at + 20 * TICK;
    let mut play = Play;
    let exec = Execution::for_test(&mut play, cut, S32x::table(TableKind::Fast));
    assert_eq!(
        pair.private_limit(&exec, 0, NEVER, Some(retry), NEVER, cut),
        retry.at
    );
    assert_eq!(
        pair.private_limit(&exec, 1, NEVER, Some(retry), NEVER, cut),
        cut
    );

    {
        let mut runner = Play;
        let wired = Execution::for_test(
            &mut runner,
            cut,
            S32xProfile::<true>::table(TableKind::Fast),
        );
        assert_eq!(
            pair.private_limit(&wired, 1, NEVER, Some(retry), NEVER, cut),
            retry.at
        );
    }

    // If the slave DMAC posts behind that read, its earliest possible
    // grant is the master's release. Its CPU must re-evaluate there.
    let mut waiting = *pair.records[CHIP].req();
    waiting.master = master(CHIP + 1);
    pair.records[CHIP + 1] = Transaction::posted(waiting);
    assert_eq!(
        pair.private_limit(&exec, 1, NEVER, Some(retry), NEVER, cut),
        retry.at
    );

    // Mirror the same grant and wait across the two private resource rows.
    let mut granted = *pair.records[CHIP].req();
    granted.master = master(CHIP + 1);
    let timing = pair.records[CHIP].timing();
    let target = pair.records[CHIP].target();
    pair.records[CHIP + 1] = Transaction::posted(granted);
    assert!(pair.records[CHIP + 1].grant(target, timing, 1));
    waiting.master = master(CHIP);
    pair.records[CHIP] = Transaction::posted(waiting);
    let retry = pair.ready_retry().unwrap();
    assert_eq!(
        pair.private_limit(&exec, 0, NEVER, Some(retry), NEVER, cut),
        retry.at
    );
}

#[test]
fn private_window_respects_a_linked_peer_that_can_arm_its_serial_clock() {
    let mut system = seed([cached_loop(), cached_loop()]);
    let pair = &mut system.machine.sys.slot.island.pair;
    let mut play = Play;
    let exec = Execution::for_test(&mut play, 100, S32x::table(TableKind::Fast));
    let req = CycleReq {
        master: master(1),
        addr: SDRAM_BASE,
        kind: CycleKind::Write,
        size: Size::Word,
        request: top_time::Time::md(TICK),
        ..CycleReq::default()
    };
    let timing = pair_timing(&req, None, TICK);
    pair.records[1] = Transaction::posted(req);
    assert!(pair.records[1].grant(Storage::X32Sdram as u16, timing, 1));
    let peer = pair.ready_retry().unwrap();
    assert_eq!(
        pair.private_limit(&exec, 0, NEVER, Some(peer), NEVER, 100),
        100
    );
    // A select waiting on a free bus is not a CPU frontier. Only a
    // coupled window has to stop for it.
    assert_eq!(pair.private_limit(&exec, 0, NEVER, None, 34, 100), 100);
    assert_eq!(pair.private_limit(&exec, 0, 1, None, NEVER, 100), 100);
    let exec = Execution::for_test(&mut play, 100, S32xProfile::<true>::table(TableKind::Fast));
    assert_eq!(
        pair.private_limit(&exec, 0, NEVER, Some(peer), NEVER, 100),
        21 + SCI_ACCESS_CLOCKS * TICK
    );
    assert_eq!(pair.private_limit(&exec, 0, NEVER, None, 34, 100), 34);
}

/// A cached loop with one cache-through read per pass.
fn reader(adds: u16) -> Program {
    let mut p = Program::default();
    p.enable_cache();
    p.constant(8, SHARED | THROUGH);
    for _ in 0..adds {
        p.emit(0x7201); // ADD #1,R2
    }
    p.load(8, 1);
    p.emit(0xa000 | (0x1000 - (adds + 3))); // BRA to the first ADD
    p.emit(0x0009);
    p
}

/// Two mostly cached CPUs reach the bus at drifting offsets. A select
/// found in a private window waits while the peer is still behind it. The
/// peer may then stay off the bus past that edge, or post an older or a
/// younger select of its own.
#[test]
fn deferred_selects_between_cached_readers_match_one_step_exact() {
    deferred_selects::<false>();
    // Wired, each window also ends at the peer's frontier plus the SCI
    // lead, and an observer still gets the request probes in time order.
    deferred_selects::<true>();
}

fn deferred_selects<const LINK: bool>() {
    const END: u64 = 8400;
    let init = || seed_profile::<LINK>([reader(14), reader(20)], false);
    let (_, exact, paths) = compare(init, &[END], |_, _| {});
    need(
        &paths,
        &[SchedulerPath::X32PairBatch, SchedulerPath::X32PairContend],
    );
    // One bus and no retained unit after the first line fills: a cycle
    // starts on its select edge, or when the previous cycle releases.
    let cycles: Vec<_> = exact
        .cycles()
        .map(|(id, event)| {
            let Event::Cycle {
                request,
                grant,
                end,
                ..
            } = event
            else {
                unreachable!()
            };
            (id, request, grant, end)
        })
        .collect();
    assert!(cycles.len() > 100);
    let mut waited = [0; CHIP];
    for pair in cycles.windows(2) {
        let (_, _, _, release) = pair[0];
        let (id, request, grant, _) = pair[1];
        assert_eq!(grant, request.max(release), "{pair:?}");
        if grant > request {
            waited[usize::from(id - master(0))] += 1;
        }
    }
    assert!(waited.iter().all(|&count| count > 0), "{waited:?}");

    // An observer sees the request probes of both CPUs in reference order.
    let (mut fast, mut reference) = (init(), init());
    let mut f = Inspect::trace(Trace::default(), TableKind::Fast);
    let mut e = Inspect::trace(Trace::default(), TableKind::Exact);
    e.steps = NonZeroU32::MIN;
    run_pair(&mut fast, &mut f, END);
    run_pair(&mut reference, &mut e, END);
    assert!(e.obs.1.len() > 100);
    assert_eq!(f.obs.1, e.obs.1);
}

/// The CPU that takes the transfer-end interrupt runs cached code through
/// its own DMAC's start, both beats and the interrupt.
#[test]
fn private_window_stops_at_its_own_dma_start_and_takes_the_irq() {
    let init = || {
        let mut p = Program::default();
        p.enable_cache();
        arm_dma(&mut p);
        for _ in 0..6 {
            p.emit(0x7201); // ADD #1,R2
        }
        p.emit(0xaff8); // BRA to the first ADD
        p.emit(0x0009);
        let mut system = seed([p, sleep_program()]);
        install_handler(&mut system);
        system
    };
    let request = DREQ_AT + 5 * TICK;
    let read_end = request + 12 * TICK;
    let write_end = read_end + 4 * TICK;
    let (play, trace, paths) = compare(
        init,
        // No cut is forced on the start or on either beat. The uncut
        // run inside `compare` crosses all of them in one call.
        &[DREQ_AT, DREQ_AT + TICK, DREQ_AT + 2 * TICK, DREQ_AT + 1800],
        dma_pins,
    );
    let dma: Vec<_> = trace
        .cycles()
        .filter_map(|(id, event)| match event {
            Event::Cycle {
                kind,
                request,
                grant,
                effect,
                ..
            } if id == master(2) => Some((kind, request, grant, effect)),
            _ => None,
        })
        .collect();
    // The CPU is in its warm loop, so the bus is free for both beats.
    assert_eq!(
        dma,
        [
            (CycleKind::Read, request, request, read_end),
            (CycleKind::Write, read_end, read_end, write_end),
        ]
    );
    let pair = &play.machine.sys.slot.island.pair;
    assert_eq!(read(pair, DMA_DEST + 4), ORIGINAL);
    assert_eq!(read(pair, IRQ_OUT), 0x5a);
    need(
        &paths,
        &[SchedulerPath::X32PairBatch, SchedulerPath::X32PairDma],
    );
}

/// A running CPU cannot carry cached work past its own watchdog reset.
#[test]
fn private_window_stops_at_its_own_watchdog_reset() {
    let init = || {
        let mut p = Program::default();
        p.enable_cache();
        p.write_register(0xffff_fe82, 0x5a40, Size::Word);
        p.write_register(0xffff_fe80, 0x5aff, Size::Word);
        p.write_register(0xffff_fe80, 0xa563, Size::Word); // watchdog mode, P/256
        for _ in 0..6 {
            p.emit(0x7201); // ADD #1,R2
        }
        p.emit(0xaff8); // BRA to the first ADD
        p.emit(0x0009);
        seed([p, sleep_program()])
    };
    let mut armed = init();
    let mut cut = 0;
    let wrap = loop {
        cut += 16 * TICK;
        run_pair(&mut armed, &mut Play, cut);
        if let Some(wrap) = armed.machine.sys.slot.island.pair.cpu[0].next_watchdog_event() {
            break wrap;
        }
    };
    // The loop has been warm for most of the count when it overflows.
    assert!(wrap > cut + 128 * TICK);
    // No cut is forced on the overflow. The uncut run inside `compare`
    // crosses the reset, its hold and the restart in one call.
    let (_, _, paths) = compare(init, &[wrap + 600 * TICK], |_, _| {});
    need(
        &paths,
        &[SchedulerPath::X32PairBatch, SchedulerPath::X32PairWatchdog],
    );
}

#[test]
fn private_cached_windows_match_one_step_exact_and_audit_at_seeded_cuts() {
    seeded_windows::<false>();
    seeded_windows::<true>();
}

fn seeded_windows<const LINK: bool>() {
    for peer in [cached_loop, bus_loop] {
        let init = || seed_profile::<LINK>([cached_loop(), peer()], false);
        let (mut play, mut exact, mut audit) = (init(), init(), init());
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let mut checked = Inspect::trace(Silent, TableKind::Audit);
        checked.steps = NonZeroU32::MIN;
        let mut rng = 0x4d22_u32;
        let mut cut = 0;
        for _ in 0..32 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            cut += 1 + u64::from(rng % 997);
            run_pair(&mut play, &mut Play, cut);
            run_pair(&mut exact, &mut reference, cut);
            run_pair(&mut audit, &mut checked, cut);
            let expected = hash(&mut exact);
            assert_eq!(hash(&mut play), expected, "Play at {cut}");
            assert_eq!(hash(&mut audit), expected, "Audit at {cut}");
        }
    }
}

#[test]
#[ignore = "profiling host only; see tools/sh2-pair-bench.py"]
fn bench_pair_external_cycles() {
    match std::env::var("TOP_PAIR_PROFILE").as_deref() {
        Ok("wired") => bench_profile::<true>(),
        Ok("unwired") | Err(_) => bench_profile::<false>(),
        Ok(other) => panic!("unknown profile {other}"),
    }
}

fn bench_profile<const LINK: bool>() {
    use crate::ArbiterId;
    use std::io::{self, Write as _};

    // Warm up both SH-2s. The measured interval runs only the pair loop
    // with the shipping Play specialization. The MD island is outside it.
    const WARM: u64 = 840_000;
    const END: u64 = WARM + 33_600_000;
    let workload = std::env::var("TOP_PAIR_ROW").unwrap_or_else(|_| "both-uncached".into());
    let mut system = seed_profile::<LINK>(
        match workload.as_str() {
            "both-uncached" => [bus_loop(), bus_loop()],
            "uncached-asleep" => [bus_loop(), sleep_program()],
            "uncached-cached" => [bus_loop(), cached_loop()],
            "both-cached" => [cached_loop(), cached_loop()],
            "cached-asleep" => [cached_loop(), sleep_program()],
            _ => panic!("unknown pair workload {workload}"),
        },
        false,
    );
    let pair = &mut system.machine.sys.slot.island.pair;
    let fast = S32xProfile::<LINK>::table(TableKind::Fast);
    pair.run(&mut Execution::for_test(&mut Play, WARM, fast), WARM);
    if std::env::var_os("TOP_PAIR_MEASURE").is_none() {
        let before = pair.cpu.each_ref().map(top_sh7604::Sh7604::retired);
        let exact = S32xProfile::<LINK>::table(TableKind::Exact);
        let mut count = Inspect::trace(Silent, TableKind::Exact);
        count.steps = NonZeroU32::MIN;
        pair.run(&mut Execution::for_test(&mut count, END, exact), END);
        std::println!(
            "CYCLES {}",
            count.counters.buses[ArbiterId::Pair as usize].grants
        );
        let instructions: u64 = pair
            .cpu
            .iter()
            .zip(before)
            .map(|(cpu, start)| cpu.retired() - start)
            .sum();
        std::println!("RETIRED {instructions}");
        std::println!("STATE {}", hash(&mut system));
        return;
    }
    let handshake = || {
        let mut line = alloc::string::String::new();
        assert_ne!(io::stdin().read_line(&mut line).unwrap(), 0);
    };
    let thread = std::fs::read_link("/proc/thread-self").unwrap();
    let tid = thread.file_name().unwrap().to_str().unwrap();
    std::println!("READY {tid}");
    io::stdout().flush().unwrap();
    handshake();
    let start = std::time::Instant::now();
    pair.run(&mut Execution::for_test(&mut Play, END, fast), END);
    let elapsed = start.elapsed().as_nanos();
    std::hint::black_box(pair);
    std::println!("DONE {elapsed}");
    io::stdout().flush().unwrap();
    handshake();
    std::println!("STATE {}", hash(&mut system));
}

#[test]
fn grant_is_in_the_blocked_cpu_continuation_at_g_plus_one() {
    // At 84 the master finishes reset-PC and the waiting slave wins.
    let g = 12 * TICK;
    let init = || seed([sleep_program(), sleep_program()]);
    let mut play = init();
    let mut exact = init();
    let mut reload = init();
    let mut observer = Inspect::trace(Trace::default(), TableKind::Exact);
    observer.steps = NonZeroU32::MIN;
    let mut slot = reload.slot();
    let mut pending = None;
    for at in [g, g + 1, 2 * g, 2 * g + 1, 1000] {
        run(&mut play, &mut Play, at);
        run(&mut exact, &mut observer, at);
        run(&mut reload, &mut Play, at);
        let canonical = hash(&mut exact);
        assert_eq!(hash(&mut play), canonical);
        assert_eq!(hash(&mut reload), canonical);
        reload.save(&mut slot).unwrap();
        reload.load(&mut slot).unwrap();
        let pair = &reload.machine.sys.slot.island.pair;
        let chip = pair.cpu[1].state();
        let transfer = chip.pending_transfers()[0];
        let record = &pair.records[1];
        if at == g {
            let tx = transfer.unwrap();
            assert!(!tx.granted);
            assert_eq!(tx.next, 0);
            assert_eq!(record.phase(), RecordPhase::Posted);
            assert_eq!(pair.ready_retry().unwrap().master, master(0));
            pending = Some(*chip);
        } else if at == g + 1 || at == 2 * g {
            let tx = transfer.unwrap();
            assert_eq!(record.phase(), RecordPhase::Granted);
            assert_eq!(*record.req(), board_request(tx.req));
            assert_eq!(record.timing().grant, g);
            assert_eq!(record.timing().sample, SampleAt::None);
            assert_eq!(record.charged(), 1);
            assert!(tx.granted);
            assert_eq!(tx.next, 2 * g);
            assert_eq!(
                pair.ready_retry(),
                Some(Retry {
                    master: master(1),
                    seq: tx.req.seq,
                    at: 2 * g
                })
            );
            let mut undelivered = pair.state();
            undelivered.cpu[1] = pending.unwrap();
            assert_eq!(
                Sh2Pair::validate(&undelivered),
                Err(StateError::InvalidScalar)
            );
        }
    }
    let selects = observer.obs.0.iter().filter(|event| matches!(event, BusTrace::Grant(r) if r.master == master(1) && r.grant.edge == g)).count();
    assert_eq!(selects, 1);
    let probes = observer
        .obs
        .1
        .iter()
        .filter(|probe| {
            matches!(probe, ProbeEvent::Before { master: id, at: 0, .. } if *id == master(1))
        })
        .count();
    // The slave's reset-PC select posts once and retries with the same key.
    assert_eq!(probes, 1);
}

#[test]
fn grant_is_in_the_dmac_continuation_at_g_plus_one() {
    let g = DREQ_AT + 5 * TICK;
    let mut play = dma_fixture();
    let mut exact = dma_fixture();
    let mut audit = Inspect::trace(Trace::default(), TableKind::Exact);
    audit.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    for at in [
        0,
        DREQ_AT,
        DREQ_AT + TICK,
        DREQ_AT + 2 * TICK,
        g,
        g + 1,
        g + 12 * TICK + 1,
    ] {
        run(&mut play, &mut Play, at);
        run(&mut exact, &mut audit, at);
        assert_eq!(hash(&mut play), hash(&mut exact));
        dma_pins(&mut play.machine.sys.slot.island.pair, at);
        dma_pins(&mut exact.machine.sys.slot.island.pair, at);
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        let pair = &play.machine.sys.slot.island.pair;
        let pending = pair.cpu[0].state().pending_transfers()[1];
        if at == g {
            assert!(pending.is_none());
            assert_eq!(pair.records[2].phase(), RecordPhase::Idle);
        } else if at == g + 1 {
            let transfer = pending.unwrap();
            assert!(transfer.granted);
            assert_eq!(transfer.next, g + 12 * TICK);
            assert_eq!(pair.records[2].req(), &board_request(transfer.req));
            assert_eq!(
                pair.ready_retry(),
                Some(Retry::new(&board_request(transfer.req), transfer.next))
            );
        }
    }
}

#[test]
fn watchdog_deadline_survives_internal_reset_with_a_bus_cycle_pending() {
    check_watchdog_deadlines(false);
    check_watchdog_deadlines(true);
}

fn check_watchdog_deadlines(pending_cycle: bool) {
    let init = || {
        let mut p = Program::default();
        p.write_register(0xffff_fe82, 0x5a40, Size::Word);
        p.write_register(0xffff_fe80, 0x5aff, Size::Word);
        p.write_register(0xffff_fe80, 0xa560, Size::Word);
        if pending_cycle {
            p.constant(8, SHARED | THROUGH);
            p.load(8, 1);
        }
        p.sleep();
        seed([p, sleep_program()])
    };

    let mut discovery = init();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Audit);
    run(&mut discovery, &mut trace, 2500);
    let arm = trace
        .obs
        .cycles()
        .filter_map(|(id, event)| match event {
            Event::Cycle {
                addr: 0xffff_fe80,
                kind: CycleKind::IoWrite,
                effect,
                ..
            } if id == master(0) => Some(effect),
            _ => None,
        })
        .nth(1)
        .unwrap();
    let rise = arm + 2 * TICK;
    let fall = rise + 128 * TICK;
    let release = rise + 512 * TICK;
    let mut play = init();
    let mut exact = init();
    let mut inspect = Inspect::trace(Trace::default(), TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    let mut slot = play.slot();
    for at in [rise, rise + 1, fall, fall + 1, release, release + 1] {
        run(&mut play, &mut paths, at);
        run(&mut exact, &mut inspect, at);
        assert_eq!(hash(&mut play), hash(&mut exact), "watchdog cut {at}");
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        let pair = &play.machine.sys.slot.island.pair;
        assert_eq!(
            pair.cpu[0].watchdog_pin(),
            at > rise && at <= fall,
            "at {at}, rise {rise}, fall {fall}, release {release}, next {:?}, cpu {}",
            pair.cpu[0].next_watchdog_event(),
            pair.cpu[0].now()
        );
        assert!(!pair.cpu[1].watchdog_pin());
        if at > rise && at <= release {
            assert_eq!(pair.cpu[0].now(), release);
        }
        if at == rise + 1 {
            assert_eq!(pair.records[0].is_abandoned(), pending_cycle);
        } else if at == release + 1 {
            assert_eq!(pair.records[0].req().addr, 0);
            assert_eq!(pair.records[0].timing().grant, release);
        }
    }
    let paths = paths.0.into_inner();
    assert_eq!(
        paths
            .iter()
            .filter(|p| matches!(p, SchedulerPath::X32PairWatchdog))
            .count(),
        2
    );
}

fn rxi_program(chip: usize, spin: bool) -> Program {
    let mut p = Program::default();
    p.constant(0, SDRAM_BASE + 0x600);
    p.emit(0x402e); // LDC R0,VBR
    p.emit(0xe000); // MOV #0,R0
    p.emit(0x400e); // LDC R0,SR
    p.write_register(0xffff_fe62, 0x0055, Size::Word); // RXI vector
    p.write_register(0xffff_fe60, 0xf000, Size::Word); // SCI level 15
    p.write_register(0xffff_fe00, 0x80, Size::Byte);
    p.write_register(0xffff_fe01, 7, Size::Byte);
    p.write_register(0xffff_fe02, if chip == 0 { 0x30 } else { 0x72 }, Size::Byte);
    p.write_register(0xffff_fe03, [0x93, 0x6a][chip], Size::Byte);
    p.constant(0, 0xffff_fe04);
    p.emit(0x6100);
    p.emit(0xe104);
    p.emit(0x2010);
    if chip == 1 && spin {
        p.emit(0xaffe); // BRA .
        p.emit(0x0009);
    }
    p.sleep();
    p
}

#[test]
fn external_clock_rxi_wakes_a_sleeping_receiver() {
    for (spin, accepted) in [(true, 13_216), (false, 13_167)] {
        let init = || {
            let mut system =
                seed_profile::<true>([rxi_program(0, spin), rxi_program(1, spin)], false);
            install_handler(&mut system);
            system
        };
        let (mut play, mut exact) = (init(), init());
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        for at in [13_167, 13_168, 13_500, 20_000] {
            run(&mut play, &mut Play, at);
            run(&mut exact, &mut reference, at);
            assert_eq!(hash(&mut play), hash(&mut exact), "RXI cut {at}");
        }
        let sci_accesses = reference
            .obs
            .cycles()
            .filter_map(|(_, event)| match event {
                Event::Cycle {
                    addr: 0xffff_fe00..=0xffff_fe05,
                    grant,
                    effect,
                    ..
                } => Some(effect - grant),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(!sci_accesses.is_empty());
        assert!(sci_accesses.iter().all(|&clocks| clocks == 11 * TICK));
        let pair = &play.machine.sys.slot.island.pair;
        assert_ne!(pair.cpu[1].state().peripherals.serial_register(4) & 0x40, 0);
        // U-0331 pins the sleeping case to the pair's same-edge SCI ordering.
        assert_eq!(pair.cpu[1].last_interrupt(), Some(accepted));
        assert_eq!(read(pair, IRQ_OUT), 0x5a);
    }
}

#[test]
fn pair_image_rejects_bad_wake_select_and_grant_continuations() {
    let g = 12 * TICK;
    let mut system = seed([sleep_program(), sleep_program()]);
    let mut image = system.machine.sys.slot.island.pair.state();
    run(&mut system, &mut Play, g);
    let at_grant = system.machine.sys.slot.island.pair.state();

    // Isolate the waiting slave's select so no other grant can reject
    // this image on an earlier predicate.
    image.edge = g;
    image.cpu[1] = at_grant.cpu[1];
    image.records[1] = at_grant.records[1];
    image.cpu[0].now = g;
    assert_eq!(Sh2Pair::validate(&image), Err(StateError::InvalidScalar));
    image.records[0] = at_grant.records[0];
    image.cpu[0] = at_grant.cpu[0];
    assert_eq!(Sh2Pair::validate(&image), Ok(()));
    let invalid = |bad| assert_eq!(Sh2Pair::validate(&bad), Err(StateError::InvalidScalar));
    let mut bad = image;
    bad.edge = 0;
    invalid(bad);

    let mut bad = image;
    bad.dormant[0] = true;
    bad.wake[0] = Some(g - TICK);
    invalid(bad);

    run(&mut system, &mut Play, g + 1);
    let granted = system.machine.sys.slot.island.pair.state();
    image = granted;
    assert_eq!(Sh2Pair::validate(&image), Ok(()));

    let mut bad = image;
    bad.edge = g;
    invalid(bad);

    let record = image.records[1];
    let mut bad = image;
    bad.records[1] = Transaction::posted(*record.req());
    invalid(bad);

    let mut bad = image;
    bad.records[1] = Transaction::posted(*record.req());
    assert!(bad.records[1].grant(record.target(), record.timing(), 2));
    invalid(bad);

    let mut bad = image;
    bad.cpu[1].now += TICK;
    invalid(bad);
}

fn run_pair<const LINK: bool, X: Exec>(
    system: &mut System<S32xProfile<LINK>>,
    runner: &mut X,
    cut: u64,
) where
    X::Obs: crate::Rewind,
{
    let table = S32xProfile::<LINK>::table(runner.table_kind());
    system
        .machine
        .sys
        .slot
        .island
        .pair
        .run(&mut Execution::for_test(runner, cut, table), cut);
}

fn start_peer_at(pair: &mut Sh2Pair, at: u64) {
    start_chip_at(pair, 1, at);
}

fn start_chip_at(pair: &mut Sh2Pair, chip: usize, at: u64) {
    let mut fresh = *Sh2Pair::new(false, CartridgeSlot::Inserted).cpu[chip].state();
    fresh.now = at;
    pair.cpu[chip].load_scalars(&fresh);
    pair.dormant[chip] = false;
    pair.wake[chip] = None;
}

#[test]
fn batch_cannot_overtake_a_peer_select() {
    const CUT: u64 = 1050;
    const PEER: u64 = CUT + TICK;

    fn init() -> System<S32x> {
        let mut p = Program::default();
        p.enable_cache();
        for _ in 0..32 {
            p.emit(0x0009);
        }
        p.sleep();
        seed([p, sleep_program()])
    }

    // A cached instruction stream has a gap before its next line fill.
    // Place the peer's reset-PC request inside that gap.
    let mut play = init();
    let mut exact = init();
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for system in [&mut play, &mut exact] {
        run_pair(system, &mut Play, CUT);
        let pair = &mut system.machine.sys.slot.island.pair;
        assert!(pair.records.iter().all(|r| r.phase() == RecordPhase::Idle));
        assert_eq!(pair.cpu[0].now(), CUT);
        start_peer_at(pair, PEER);
    }
    let mut uncut = init();
    run_pair(&mut uncut, &mut Play, CUT);
    start_peer_at(&mut uncut.machine.sys.slot.island.pair, PEER);
    run_pair(&mut uncut, &mut Play, CUT + 32 * TICK);
    let select = CUT + 6 * TICK;
    run_pair(&mut play, &mut Play, select + 1);
    let pair = &play.machine.sys.slot.island.pair;
    assert_eq!(pair.records[0].phase(), RecordPhase::Posted);
    assert_eq!(pair.records[0].req().request.edge, select);
    assert_eq!(pair.records[1].phase(), RecordPhase::Granted);
    assert_eq!(pair.records[1].timing().grant, PEER);
    run_pair(&mut play, &mut Play, CUT + 32 * TICK);
    run_pair(&mut exact, &mut reference, CUT + 32 * TICK);
    assert_eq!(hash(&mut play), hash(&mut exact));
    assert_eq!(hash(&mut play), hash(&mut uncut));
    // The master reaches its next line fill six S clocks after CUT.
    // The peer selected five clocks earlier and owns SDRAM for 12 clocks.
    // Even if Fast discovers the fill first, it must wait for that read.
    let first_two: Vec<_> = reference
        .obs
        .cycles()
        .take(2)
        .map(|(id, event)| {
            let Event::Cycle {
                request,
                grant,
                end,
                ..
            } = event
            else {
                unreachable!()
            };
            (id, request, grant, end)
        })
        .collect();
    assert_eq!(
        first_two,
        [
            (master(1), PEER, PEER, PEER + 12 * TICK),
            (
                master(0),
                CUT + 6 * TICK,
                PEER + 12 * TICK,
                PEER + 15 * TICK
            ),
        ]
    );
}

#[test]
fn a_future_post_is_ineligible_even_on_an_idle_bus() {
    let mut system = seed([sleep_program(), sleep_program()]);
    let pair = &mut system.machine.sys.slot.island.pair;
    let select = 3 * TICK;
    start_chip_at(pair, 0, select);
    start_chip_at(pair, 1, select + TICK);
    let mut play = Play;
    let mut exec = Execution::for_test(&mut play, select + 1, S32x::table(TableKind::Fast));
    pair.run_slot(0, None, select, select + 1, &mut exec);
    assert_eq!(pair.first_select(), select);
    assert_eq!(pair.frontier(), select);
    assert_eq!(pair.grant_frontier(select - 1, None), None);
    assert_eq!(
        pair.grant_frontier(select, None),
        Some(Retry::new(pair.records[0].req(), select))
    );
}

/// A slave may discover a select at the master's frontier. The arbiter
/// must collect the master's same-edge select before choosing a winner.
#[test]
fn simultaneous_peer_select_preserves_wired_priority() {
    fn init() -> System<S32x> {
        let mut p = Program::default();
        p.enable_cache();
        for _ in 0..32 {
            p.emit(0x0009);
        }
        p.sleep();
        seed([sleep_program(), p])
    }
    fn cycles(trace: &Trace, id: u8) -> Vec<(u64, u64)> {
        trace
            .cycles()
            .filter_map(|(owner, event)| match event {
                Event::Cycle { grant, effect, .. } if owner == id => Some((grant, effect)),
                _ => None,
            })
            .collect()
    }

    // Find a cached gap of the slave after the master has gone to sleep,
    // and the uncontended select that ends it.
    let mut probe = init();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run_pair(&mut probe, &mut trace, 4000);
    let asleep = cycles(&trace.obs, master(0)).last().unwrap().1;
    let (cut, select) = cycles(&trace.obs, master(1))
        .windows(2)
        .find_map(|beats| {
            (beats[0].1 > asleep && beats[1].0 >= beats[0].1 + 2 * TICK)
                .then_some((beats[0].1 + 1, beats[1].0))
        })
        .unwrap();

    let mut play = init();
    let mut exact = init();
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for system in [&mut play, &mut exact] {
        run_pair(system, &mut Play, cut);
        let pair = &mut system.machine.sys.slot.island.pair;
        assert!(pair.records.iter().all(|r| r.phase() == RecordPhase::Idle));
        assert!(pair.dormant[0]);
        // The master's reset-PC select lands on the slave's select edge.
        start_chip_at(pair, 0, select);
    }
    run_pair(&mut play, &mut Play, select + 1);
    run_pair(&mut exact, &mut reference, select + 1);
    assert_eq!(hash(&mut play), hash(&mut exact));
    let pair = &exact.machine.sys.slot.island.pair;
    assert_eq!(pair.records[0].phase(), RecordPhase::Granted);
    assert_eq!(pair.records[0].timing().grant, select);
    assert_eq!(pair.records[1].phase(), RecordPhase::Posted);
    assert_eq!(pair.records[1].req().request.edge, select);
    run_pair(&mut play, &mut Play, select + 32 * TICK);
    run_pair(&mut exact, &mut reference, select + 32 * TICK);
    assert_eq!(hash(&mut play), hash(&mut exact));
}

/// A slave cache-through read selects on the edge where the master starts.
/// The wired master wins that edge, so the slave's beat must not complete
/// inside its private window. The run crosses the select in one call.
#[test]
fn inline_sdram_yields_an_equal_edge_select_to_the_master() {
    equal_edge_inline::<false>();
    equal_edge_inline::<true>();
}

fn equal_edge_inline<const LINK: bool>() {
    let init = || seed_profile::<LINK>([sleep_program(), reader(8)], false);
    let slave_reads = |trace: &Trace| -> Vec<(u64, u64, u64)> {
        trace
            .cycles()
            .filter_map(|(id, event)| match event {
                Event::Cycle {
                    addr,
                    request,
                    grant,
                    end,
                    ..
                } if id == master(1) && addr == SHARED | THROUGH => Some((request, grant, end)),
                _ => None,
            })
            .collect()
    };
    let mut probe = init();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    trace.steps = NonZeroU32::MIN;
    run_pair(&mut probe, &mut trace, 8400);
    // A through read after the cached loop has filled, well clear of
    // the previous one.
    let (cut, select) = slave_reads(&trace.obs)
        .windows(2)
        .skip(4)
        .find_map(|reads| {
            (reads[1].1 >= reads[0].2 + 4 * TICK).then_some((reads[0].2 + 1, reads[1].1))
        })
        .unwrap();

    let mut play = init();
    let mut exact = init();
    for system in [&mut play, &mut exact] {
        run_pair(system, &mut Play, cut);
        let pair = &mut system.machine.sys.slot.island.pair;
        assert!(pair.records.iter().all(|r| r.phase() == RecordPhase::Idle));
        assert!(pair.dormant[0]);
        // The master's reset-PC select lands on the slave's select edge.
        start_chip_at(pair, 0, select);
    }
    let end = select + 400 * TICK;
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    run_pair(&mut play, &mut paths, end);
    run_pair(&mut exact, &mut reference, end);
    assert_eq!(hash(&mut play), hash(&mut exact));
    // The master's first beat is granted on the shared edge and the
    // slave's read waits for its release.
    let first = reference
        .obs
        .cycles()
        .find_map(|(id, event)| match event {
            Event::Cycle { grant, end, .. } if id == master(0) => Some((grant, end)),
            _ => None,
        })
        .unwrap();
    assert_eq!(first.0, select);
    let held = slave_reads(&reference.obs)
        .into_iter()
        .find(|&(request, _, _)| request == select)
        .unwrap();
    assert_eq!(held.1, first.1);
    need(&paths.0.into_inner(), &[SchedulerPath::X32PairInline]);
}

/// An uncached master against a slave that leaves its cached loop for one
/// cache-through read, over several relative start offsets. Wired, the
/// slave stops at the master's beat release plus the SCI lead, the master's
/// next beats complete inline, and the slave often selects while one is
/// still in flight. Each run crosses every select and release in one call.
#[test]
fn inline_beats_match_one_step_exact_at_drifting_offsets() {
    const END: u64 = 20000;
    let init = |offset: u64| {
        let mut system = seed_profile::<true>([bus_loop(), reader(40)], false);
        start_chip_at(&mut system.machine.sys.slot.island.pair, 1, offset);
        system
    };
    let mut inline = 0;
    for offset in (0..12).map(|i| i * TICK / 3) {
        let (mut play, mut exact) = (init(offset), init(offset));
        let mut paths = CountedPlay(RefCell::new(Vec::new()));
        let mut reference = CountedExact(RefCell::new(Vec::new()));
        run_pair(&mut play, &mut paths, END);
        run_pair(&mut exact, &mut reference, END);
        assert_eq!(hash(&mut play), hash(&mut exact), "offset {offset}");
        inline += paths
            .0
            .into_inner()
            .iter()
            .filter(|&&p| p == SchedulerPath::X32PairInline)
            .count();
    }
    assert!(inline > 300, "{inline}");
}

/// The master's DMAC selects while the master's cache-through read is in
/// flight. On the read's release the DMA select is still waiting, so the
/// receipt takes the general path and the master's next beat cannot
/// complete inline ahead of the DMA.
#[test]
fn waiting_dma_select_keeps_a_receipt_off_the_inline_path() {
    let (_, trace, paths) = compare(
        || {
            let mut p = Program::default();
            arm_dma(&mut p);
            p.constant(8, SHARED | THROUGH);
            p.load(8, 1);
            p.emit(0xaffd); // BRA to the load
            p.emit(0x0009);
            let mut system = seed([p, sleep_program()]);
            install_handler(&mut system);
            system
        },
        &[DREQ_AT, DREQ_AT + TICK, DREQ_AT + 2 * TICK, DREQ_AT + 1800],
        dma_pins,
    );
    need(
        &paths,
        &[SchedulerPath::X32PairDma, SchedulerPath::X32PairInline],
    );
    assert!(trace.cycles().any(|(id, event)| matches!(
        event,
        Event::Cycle { request, grant, .. } if id == master(2) && grant > request
    )));
}

/// Inline beats beside a sleeping peer, cut at every tick. Each Play run
/// starts from the same saved state. A beat that releases on the cut keeps
/// its granted record, as in one-step Exact.
#[test]
fn inline_beats_match_one_step_exact_at_every_cut() {
    const START: u64 = 4000;
    let init = || seed([bus_loop(), sleep_program()]);
    let mut play = init();
    run_pair(&mut play, &mut Play, START);
    let mut reset = play.slot();
    play.save(&mut reset).unwrap();
    let (mut ps, mut pc) = play.hash_tools();
    let mut exact = init();
    let (mut es, mut ec) = exact.hash_tools();
    let mut reference = CountedExact(RefCell::new(Vec::new()));
    run_pair(&mut exact, &mut reference, START);
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    for cut in START + 1..=START + 40 * TICK {
        play.load(&mut reset).unwrap();
        run_pair(&mut play, &mut paths, cut);
        run_pair(&mut exact, &mut reference, cut);
        assert_eq!(
            play.state_hash(&mut ps, &mut pc).unwrap(),
            exact.state_hash(&mut es, &mut ec).unwrap(),
            "cut {cut}"
        );
    }
    need(&paths.0.into_inner(), &[SchedulerPath::X32PairInline]);
}

/// Externally clocked receiver that enables RXI, then runs a cached loop
/// with one cache-through read. Each read's receipt starts a merged window
/// of cached work. `pad` shifts its phase against the source.
fn rxi_through_receiver(pad: usize) -> Program {
    let mut p = Program::default();
    for _ in 0..pad {
        p.emit(0x0009);
    }
    p.constant(0, SDRAM_BASE + 0x600);
    p.emit(0x402e); // LDC R0,VBR
    p.emit(0xe000); // MOV #0,R0
    p.emit(0x400e); // LDC R0,SR
    p.write_register(0xffff_fe62, 0x0055, Size::Word); // RXI vector
    p.write_register(0xffff_fe60, 0xf000, Size::Word); // SCI level 15
    p.write_register(0xffff_fe00, 0x80, Size::Byte);
    p.write_register(0xffff_fe02, 0x52, Size::Byte); // RIE, RE, external SCK
    p.enable_cache();
    p.constant(8, SHARED | THROUGH);
    for _ in 0..60 {
        p.emit(0x7201); // ADD #1,R2
    }
    p.load(8, 1);
    p.emit(0xafc1); // BRA to the first ADD
    p.emit(0x0009);
    p
}

/// As above, with a receiver whose windows also start on a read's receipt.
/// Such a window may pass the peer's frontier by the SCI lead and no
/// further, or it runs past the SCK that completes the byte. Neither cut
/// is near that SCK.
#[test]
fn sck_one_clock_after_a_peer_write_meets_a_receiver_window_from_a_receipt() {
    let mut paths = CountedPlay(RefCell::new(Vec::new()));
    for (spins, pad) in (222..232).flat_map(|s| [26, 28, 30].map(move |p| (s, p))) {
        let init = || {
            let mut system =
                seed_profile::<true>([rxi_source(Some(spins)), rxi_through_receiver(pad)], false);
            install_handler(&mut system);
            system
        };
        let (mut play, mut exact) = (init(), init());
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        for cut in [12_000, 14_000] {
            run_pair(&mut play, &mut paths, cut);
            run_pair(&mut exact, &mut reference, cut);
            assert_eq!(
                hash(&mut play),
                hash(&mut exact),
                "{spins} spins, pad {pad}, cut {cut}"
            );
        }
        let receiver = play.machine.sys.slot.island.pair.cpu[1].state();
        assert_ne!(receiver.peripherals.serial_register(4) & 0x40, 0);
        assert_eq!(read(&play.machine.sys.slot.island.pair, IRQ_OUT), 0x5a);
    }
    need(&paths.0.into_inner(), &[SchedulerPath::X32PairInline]);
}

/// One-step Exact without an observer, recording the scheduler paths.
struct CountedExact(RefCell<Vec<SchedulerPath>>);
impl Exec for CountedExact {
    fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
        Some(core::any::TypeId::of::<Self>())
    }
    type Obs = Silent;
    const STEPPED: bool = true;

    fn table_kind(&self) -> TableKind {
        TableKind::Exact
    }
    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MIN
    }
    fn observer(&mut self) -> Option<&mut Self::Obs> {
        None
    }
    fn stopping(&self) -> bool {
        false
    }
    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
    fn path_hit(&self, path: SchedulerPath) {
        self.0.borrow_mut().push(path);
    }
}

/// Every Play-against-Exact check assumes the reference steps one edge at
/// a time. The same programs batch in Play, so the check is not vacuous.
#[test]
fn exact_reference_never_takes_the_batch_path() {
    const END: u64 = 12_000;
    let batches = |paths: &[SchedulerPath]| {
        paths
            .iter()
            .filter(|path| matches!(path, SchedulerPath::X32PairBatch))
            .count()
    };
    for init in [mailbox, lanes] {
        let mut play = seed([init(0), init(1)]);
        let mut exact = seed([init(0), init(1)]);
        let mut fast = CountedPlay(RefCell::new(Vec::new()));
        let mut reference = CountedExact(RefCell::new(Vec::new()));
        run_pair(&mut play, &mut fast, END);
        run_pair(&mut exact, &mut reference, END);
        assert_eq!(hash(&mut play), hash(&mut exact));
        assert_ne!(batches(&fast.0.into_inner()), 0);
        let reference = reference.0.into_inner();
        assert_eq!(batches(&reference), 0);
        need(&reference, &[SchedulerPath::X32PairGrant]);
    }
}

#[test]
fn batch_cannot_grant_a_cpu_ahead_of_a_due_dma_start() {
    for chip in 0..CHIP {
        let mut programs = [dma_program(), sleep_program()];
        programs.swap(0, chip);
        let mut system = seed(programs);
        run_pair(&mut system, &mut Play, DREQ_AT);
        let at = DREQ_AT + 5 * TICK;
        let pair = &mut system.machine.sys.slot.island.pair;
        pair.cpu[chip].sample_dreq(1, true, at - 3 * TICK);
        assert_eq!(pair.dma_frontiers(DREQ_AT)[chip], at);
        assert_eq!(pair.frontier(), at);
        start_chip_at(pair, chip ^ 1, at);
        let mut paths = CountedPlay(RefCell::new(Vec::new()));
        run_pair(&mut system, &mut paths, at + 2);
        let paths = paths.0.into_inner();
        let start = paths
            .iter()
            .position(|p| matches!(p, SchedulerPath::X32PairDma))
            .unwrap();
        assert!(
            !paths[..start]
                .iter()
                .any(|p| matches!(p, SchedulerPath::X32PairBatch))
        );
        let pair = &system.machine.sys.slot.island.pair;
        let (winner, waiter) = if chip == 0 { (2, 1) } else { (0, 3) };
        assert_eq!(pair.records[winner].phase(), RecordPhase::Granted);
        assert_eq!(pair.records[winner].timing().grant, at);
        assert_eq!(pair.records[waiter].phase(), RecordPhase::Posted);
    }
}

#[test]
fn batch_cannot_grant_a_cpu_before_a_due_watchdog_event() {
    let mut program = Program::default();
    program.write_register(0xffff_fe82, 0x5a40, Size::Word);
    program.write_register(0xffff_fe80, 0x5aff, Size::Word);
    program.write_register(0xffff_fe80, 0xa566, Size::Word);
    program.sleep();
    let mut system = seed([program, sleep_program()]);
    run_pair(&mut system, &mut Play, 5000);
    let pair = &mut system.machine.sys.slot.island.pair;
    let wrap = pair.cpu[0].next_watchdog_event().unwrap();
    assert!(wrap > pair.edge);
    assert!(pair.dormant[0]);

    run_pair(&mut system, &mut Play, wrap + 1);
    let pair = &mut system.machine.sys.slot.island.pair;
    assert!(!pair.dormant[0]);
    let fall = wrap + 128 * TICK;
    assert!(pair.cpu[0].watchdog_pin());
    assert_eq!(pair.cpu[0].next_watchdog_event(), Some(fall));
    // The WDTOVF release precedes the CPU's reset release, so the other
    // CPU frontier cannot also enforce this device deadline.
    assert!(pair.cpu_frontiers()[0] > fall);
    assert_eq!(pair.frontier(), fall);
    start_peer_at(pair, fall);

    let mut counted = CountedPlay(RefCell::new(Vec::new()));
    run_pair(&mut system, &mut counted, fall + 2);
    assert!(!system.machine.sys.slot.island.pair.cpu[0].watchdog_pin());
    let paths = counted.0.into_inner();
    let win = paths
        .iter()
        .position(|path| matches!(path, SchedulerPath::X32PairGrant))
        .unwrap();
    let release = paths
        .iter()
        .position(|path| matches!(path, SchedulerPath::X32PairWatchdog))
        .unwrap();
    assert!(release < win);
    assert!(
        !paths[..release]
            .iter()
            .any(|p| matches!(p, SchedulerPath::X32PairBatch))
    );
}

#[test]
fn dma_unit_retains_the_bus_between_read_and_write() {
    let mut system = dma_fixture();
    run_pair(&mut system, &mut Play, DREQ_AT);
    let at = DREQ_AT + 5 * TICK;
    let write = at + 12 * TICK;
    let pair = &mut system.machine.sys.slot.island.pair;
    pair.cpu[0].sample_dreq(1, true, at - 3 * TICK);
    start_peer_at(pair, at + TICK);

    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run_pair(&mut system, &mut trace, write + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[1].phase(), RecordPhase::Posted);
    assert_eq!(pair.records[2].phase(), RecordPhase::Granted);
    assert_eq!(pair.records[2].timing().grant, write);
    assert_eq!(pair.records[2].req().addr, (DMA_DEST + 4) | THROUGH);
}

#[test]
fn dma_respects_the_pair_cut_as_its_floor() {
    let mut system = dma_fixture();
    run_pair(&mut system, &mut Play, DREQ_AT);
    let pair = &mut system.machine.sys.slot.island.pair;
    // The line is eligible before the pair's next runnable edge.
    pair.cpu[0].sample_dreq(1, true, DREQ_AT - 4 * TICK);
    assert_eq!(pair.dma_frontiers(0)[0], DREQ_AT - TICK);
    run_pair(&mut system, &mut Play, DREQ_AT + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[2].req().request.edge, DREQ_AT);
    assert_eq!(pair.records[2].timing().grant, DREQ_AT);
}

#[test]
fn dma_discovery_runs_after_the_cpu_effect_on_the_same_edge() {
    let init = || {
        let mut system = dma_fixture();
        system.machine.sys.slot.island.pair.cpu[0].sample_dreq(1, true, 0);
        system
    };
    let mut discovery = init();
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run_pair(&mut discovery, &mut trace, DREQ_AT);
    let enabled = trace
        .obs
        .cycles()
        .find_map(|(id, event)| match event {
            Event::Cycle {
                addr: 0xffff_ffb0,
                kind: CycleKind::IoWrite,
                effect,
                ..
            } if id == master(0) => Some(effect),
            _ => None,
        })
        .unwrap();

    let mut system = init();
    run_pair(&mut system, &mut Play, enabled);
    let pair = &mut system.machine.sys.slot.island.pair;
    assert!(pair.dormant[1]);
    start_peer_at(pair, enabled);
    run_pair(&mut system, &mut Play, enabled + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[1].phase(), RecordPhase::Posted);
    assert_eq!(pair.records[2].phase(), RecordPhase::Granted);
    assert_eq!(pair.records[2].timing().grant, enabled);
}

#[test]
fn watchdog_wins_over_the_cpu_at_the_same_edge() {
    fn init(count: u32) -> System<S32x> {
        let mut program = Program::default();
        program.write_register(0xffff_fe82, 0x5a40, Size::Word);
        program.write_register(0xffff_fe80, 0x5a00 | count, Size::Word);
        program.write_register(0xffff_fe80, 0xa560, Size::Word);
        program.constant(8, SHARED | THROUGH);
        program.load(8, 1);
        program.sleep();
        seed([program, sleep_program()])
    }

    let mut discovery = init(0);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run_pair(&mut discovery, &mut trace, 2500);
    let writes = trace.obs.cycles().filter_map(|(id, event)| match event {
        Event::Cycle {
            addr: 0xffff_fe80,
            kind: CycleKind::IoWrite,
            effect,
            ..
        } if id == master(0) => Some(effect),
        _ => None,
    });
    let arm = writes.last().unwrap();
    let (wrap, count) = trace
        .obs
        .cycles()
        .find_map(|(id, event)| match event {
            Event::Cycle {
                kind: CycleKind::Read | CycleKind::Fetch,
                effect,
                ..
            } if id == master(0) && effect > arm && (effect - arm) % (2 * TICK) == 0 => Some((
                effect,
                256 - u32::try_from((effect - arm) / (2 * TICK)).unwrap(),
            )),
            _ => None,
        })
        .unwrap();
    let mut system = init(count);
    run_pair(&mut system, &mut Play, wrap);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[0].pending_effect(), Some(wrap));
    assert_eq!(pair.cpu[0].next_watchdog_event(), Some(wrap));

    run_pair(&mut system, &mut Play, wrap + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert!(pair.cpu[0].watchdog_pin());
    assert_eq!(pair.cpu[0].now(), wrap + 512 * TICK);
    assert_eq!(pair.records[0].phase(), RecordPhase::Idle);
}

#[test]
fn dormant_cut_advances_the_running_frt_to_the_last_clock() {
    let mut system = seed([sleep_program(), sleep_program()]);
    run_pair(&mut system, &mut Play, 1000);
    let at = 1000 + 8 * TICK;
    let pair = &system.machine.sys.slot.island.pair;
    assert!(pair.dormant[0]);
    let frc = pair.cpu[0].state().peripherals.frt_count_capture().0;
    run_pair(&mut system, &mut Play, at);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(
        pair.cpu[0].state().peripherals.frt_count_capture().0,
        frc + 1
    );
}

#[test]
fn external_input_frontier_includes_dormant_and_posted_slots() {
    // At cut 1 the master owns pair and the slave reset-vector read is Posted.
    let mut system = seed([Program::default(), Program::default()]);
    run(&mut system, &mut Play, 1);
    let pair = &mut system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[1].phase(), RecordPhase::Posted);
    let at = TICK;
    let mut lines = Lines::from(pair.lines[1]);
    lines.nmi = Received {
        level: 0,
        since: at,
        edge_id: 1,
    };
    lines.irl = Received {
        level: 6,
        edge_id: 1,
        since: at,
    };
    lines.reset = AsyncIn {
        level: 1,
        edge_id: 1,
        since: at,
        released: None,
    };
    pair.schedule_lines(1, at, lines);
    assert_eq!(pair.frontier(), at);
    let mut paths = crate::x32::tests::CountPlay::default();
    run(&mut system, &mut paths, at + 1);
    let pair = &mut system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[1].phase(), RecordPhase::Idle);
    assert!(pair.dormant[1]);
    assert_eq!(pair.lines[1].irl.level, 6);
    assert_eq!(pair.lines[1].nmi.level, 0);
    lines.reset.level = 0;
    lines.reset.released = Some(2 * at);
    pair.schedule_lines(1, 2 * at, lines);
    assert_eq!(pair.frontier(), 2 * at);
    run(&mut system, &mut paths, 2 * at + 1);
    assert!(!system.machine.sys.slot.island.pair.dormant[1]);
    assert!(paths.0.borrow().contains(&SchedulerPath::X32ExternalInput));
}

#[test]
fn pair_image_checks_queued_and_received_nmi_times() {
    let mut system = seed([sleep_program(), sleep_program()]);
    let at = 1000 * TICK;
    run_pair(&mut system, &mut Play, at);
    let pair = &mut system.machine.sys.slot.island.pair;
    // A real IRQ can change at this clock. NMI must still be high since zero.
    pair.drive_irq_at([0, 1], at).unwrap();
    let queued = pair.state();
    assert_eq!(Sh2Pair::validate(&queued), Ok(()));
    let mut restored = Sh2Pair::new(queued.sci_link, CartridgeSlot::Inserted);
    restored.load(&queued);
    assert_eq!(restored.lines, pair.lines);
    assert_eq!(restored.input_frontier(), at);
    for since in [at - 1, at, at + TICK] {
        let mut bad = queued;
        bad.inputs[1].as_mut().unwrap().lines.nmi.since = since;
        assert_eq!(Sh2Pair::validate(&bad), Err(StateError::InvalidScalar));
    }

    run_pair(&mut system, &mut Play, at + 1);
    let pair = &system.machine.sys.slot.island.pair;
    let delivered = pair.state();
    assert_eq!(Sh2Pair::validate(&delivered), Ok(()));
    restored.load(&delivered);
    assert_eq!(restored.lines, pair.lines);
    assert_eq!(restored.lines[1].irl.level, 14);
    assert_eq!(restored.lines[1].external_break, Inputs::BREAK_LOW);
    for since in [at - 1, at, at + TICK] {
        let mut bad = delivered;
        bad.lines[1].nmi.since = since;
        assert_eq!(Sh2Pair::validate(&bad), Err(StateError::InvalidScalar));
    }
}

#[test]
fn both_32x_restore_paths_reject_nmi_even_when_the_cpu_agrees() {
    let turns = crate::x32::turn::Turns::default();
    let reject = |image: &PairState| {
        assert_eq!(Sh2Pair::validate(image), Err(StateError::InvalidScalar));
        assert_eq!(
            image.validate_direct(&turns),
            Err(StateError::InvalidScalar)
        );
    };
    for chip in 0..CHIP {
        let mut pair = Sh2Pair::new(false, CartridgeSlot::Inserted);
        let clean = pair.state();
        assert_eq!(Sh2Pair::validate(&clean), Ok(()));
        assert_eq!(clean.validate_direct(&turns), Ok(()));
        for nmi in [
            Received {
                level: 0,
                ..Inputs::NMI_HIGH
            },
            Received {
                edge_id: 1,
                ..Inputs::NMI_HIGH
            },
        ] {
            let lines = Lines {
                nmi,
                ..Lines::QUIET
            };
            let mut image = clean;
            image.inputs[chip] = Some(InputChange { at: TICK, lines });
            reject(&image);
            image.inputs[chip] = None;
            image.lines[chip] = lines;
            reject(&image);
        }

        // A completed pulse would leave the pin high but the edge pending.
        // Neither the CPU alone nor a matching board record can supply it.
        for edge_id in [1, u64::MAX] {
            let mut pins = QUIET;
            pins.nmi.edge_id = edge_id;
            pair.cpu[chip].observe_pins_at(&pins, 0);
            let mut image = pair.state();
            assert_eq!(image.cpu[chip].nmi_seen(), edge_id);
            reject(&image);
            image.lines[chip].nmi = pins.nmi;
            reject(&image);
        }
    }
}

#[test]
fn external_input_frontier_times_a_sleeping_nmi_from_delivery() {
    // Inject an edge only to exercise the scheduler. No 32X source drives it.
    let mut system = seed([sleep_program(), sleep_program()]);
    let at = 7000;
    run_pair(&mut system, &mut Play, at);
    let pair = &mut system.machine.sys.slot.island.pair;
    assert!(pair.dormant[1]);
    let mut lines = Lines::from(pair.lines[1]);
    lines.nmi = Received {
        level: 0,
        since: at,
        edge_id: 1,
    };
    pair.schedule_lines(1, at, lines);
    run_pair(&mut system, &mut Play, at + 1);
    let due = at + 2 * TICK;
    assert_eq!(system.machine.sys.slot.island.pair.frontier(), due);
    run_pair(&mut system, &mut Play, due + 1);
    assert_eq!(
        system.machine.sys.slot.island.pair.cpu[1].last_interrupt(),
        Some(due)
    );
}

#[test]
fn adapter_peer_frontier_includes_the_serial_clock_between_cpu_phases() {
    let mut sender = serial_program(0, 0);
    // Keep fetching on the bus during the transfer. A sleeping sender
    // also advertises its next SCI edge as a dormant wake deadline.
    sender.emit(0xaffe); // BRA to itself
    sender.emit(0x0009);
    let mut system = seed_profile::<true>([sender, sleep_program()], false);
    for cut in (1..12000).step_by(7) {
        run_pair(&mut system, &mut Play, cut);
        let pair = &system.machine.sys.slot.island.pair;
        let edge = pair.sci_deadlines()[0];
        let other = pair
            .cpu_frontiers()
            .into_iter()
            .chain(pair.dma_frontiers(cut))
            .chain(pair.watchdog_deadlines())
            .fold(pair.ready_retry().map_or(NEVER, |r| r.at), u64::min);
        if edge < other {
            assert_eq!(pair.frontier(), edge);
            return;
        }
    }
    panic!("SCI did not independently limit the MD window");
}

#[test]
fn reset_preserves_only_irrevocable_pair_occupancy() {
    let at = 7;
    let mut play = Play;
    let mut exec = Execution::for_test(&mut play, 100, S32x::table(TableKind::Fast));
    for (kind, granted, end, free) in [
        (CycleKind::Read, false, None, at),
        (CycleKind::Read, true, None, at),
        (CycleKind::Pin, true, Some(21), at),
        (CycleKind::Write, true, Some(21), 21),
    ] {
        let req = CycleReq {
            master: master(0),
            kind,
            ..CycleReq::default()
        };
        let mut records = [Transaction::default(); SLOTS];
        records[0] = Transaction::posted(req);
        if granted {
            let timing = Timing {
                grant: 0,
                effect: end,
                end,
                sample: SampleAt::None,
            };
            assert!(records[0].grant(0, timing, 1));
        }
        let mut port = Port {
            cooperative: false,
            debug_lead: &mut crate::x32::debugger::PeerLead::default(),
            #[cfg(feature = "x32-bench")]
            calls: 0,
            #[cfg(feature = "serial-measurement")]
            slot: 0,
            records: &mut records,
            inline: None,
            receipt: None,
            at,
            bound: at + 1,
            exec: &mut exec,
        };
        assert_eq!(port.abandon(req.master, at), free);
        if free > at {
            assert!(records[0].is_abandoned());
            assert!(records[0].apply_effect(0x55, CycleStatus::Ok));
        }
        assert_eq!(records[0], Transaction::default());
    }
}

#[test]
fn reset_at_dma_effect_discards_the_dma_receipt() {
    let mut system = dma_fixture();
    run_pair(&mut system, &mut Play, DREQ_AT);
    let at = DREQ_AT + 5 * TICK;
    let pair = &mut system.machine.sys.slot.island.pair;
    pair.cpu[0].sample_dreq(1, true, at - 3 * TICK);
    run_pair(&mut system, &mut Play, at + 1);
    let pair = &mut system.machine.sys.slot.island.pair;
    let due = pair.records[CHIP].pending_effect().unwrap();
    let mut lines = Lines::from(pair.lines[0]);
    lines.reset = AsyncIn {
        level: 1,
        since: due,
        edge_id: 1,
        released: None,
    };
    pair.schedule_lines(0, due, lines);
    run_pair(&mut system, &mut Play, due + 1);
    let pair = &system.machine.sys.slot.island.pair;
    assert_eq!(pair.records[CHIP], Transaction::default());
    assert!(pair.cpu[0].state().pending_transfers()[1].is_none());
}

#[test]
fn reset_preserves_a_granted_on_chip_register_write() {
    let mut writer = Program::default();
    writer.write_register(0xffff_fe01, 7, Size::Byte);
    writer.sleep();
    let mut system = seed([writer, sleep_program()]);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    for cut in (1..5000).step_by(7) {
        run_pair(&mut system, &mut trace, cut);
        let pair = &mut system.machine.sys.slot.island.pair;
        let record = pair.records[0];
        if record.req().addr != 0xffff_fe01 || record.phase() != RecordPhase::Granted {
            continue;
        }
        let due = record.pending_effect().unwrap();
        let at = due - TICK;
        let mut lines = Lines::from(pair.lines[0]);
        lines.reset = AsyncIn {
            level: 1,
            since: at,
            edge_id: 1,
            released: None,
        };
        pair.schedule_lines(0, at, lines);
        run_pair(&mut system, &mut trace, due + 1);
        let pair = &system.machine.sys.slot.island.pair;
        assert_eq!(pair.cpu[0].state().peripherals.serial_register(1), 7);
        assert!(pair.cpu[0].state().pending_transfers()[0].is_none());
        return;
    }
    panic!("missing SCI bit-rate write");
}

#[test]
fn abandoned_sci_write_bounds_the_wired_peer_until_its_effect() {
    let edge = 4 * TICK;
    let mut pair = Sh2Pair::new(true, CartridgeSlot::Inserted);
    let req = CycleReq {
        master: master(0),
        addr: 0xffff_fe01,
        kind: CycleKind::IoWrite,
        size: Size::Byte,
        request: top_time::Time::md(edge),
        data: 7,
        ..CycleReq::default()
    };
    let timing = target_timing(&req, None, edge, Storage::X32Sh2Io);
    let effect = timing.effect.unwrap();
    let record = &mut pair.records[0];
    *record = Transaction::posted(req);
    assert!(record.grant(Storage::X32Sh2Io as u16, timing, 1));
    assert_eq!(record.abandon(), timing.end);

    let mut play = Play;
    let cut = effect + TICK;
    let mut exec = Execution::for_test(&mut play, cut, S32xProfile::<true>::table(TableKind::Fast));
    let ready = pair.ready_retry();
    assert_eq!(ready, Some(Retry::new(&req, effect)));
    assert_eq!(
        pair.private_limit(&exec, 1, NEVER, ready, NEVER, cut),
        effect
    );
    assert_eq!(pair.cpu[0].state().peripherals.serial_register(1), 0xff);
    assert!(pair.settle(ready.unwrap(), &mut exec).is_none());
    assert_eq!(pair.cpu[0].state().peripherals.serial_register(1), 7);
    assert_eq!(pair.records[0], Transaction::default());
}

#[test]
fn outward_comm_select_stays_posted_and_bounds_the_wired_peer() {
    let edge = 4 * TICK;
    let mut pair = Sh2Pair::new(true, CartridgeSlot::Inserted);
    pair.install([Box::new([0]), Box::default()], [&[]; 2], [&[]; 2]);
    let req = CycleReq {
        master: master(0),
        addr: 0x2000_4023,
        kind: CycleKind::Write,
        size: Size::Byte,
        request: top_time::Time::md(edge),
        ..CycleReq::default()
    };
    pair.records[0] = Transaction::posted(req);
    let cut = edge + SCI_ACCESS_CLOCKS * TICK;
    let mut play = Play;
    let mut exec = Execution::for_test(&mut play, cut, S32xProfile::<true>::table(TableKind::Fast));
    pair.grant(edge, None, &mut exec);
    assert_eq!(pair.take_post(), Some(req));
    assert_eq!(pair.records[0].phase(), RecordPhase::Posted);
    assert_eq!(pair.ready_retry(), None);
    assert_eq!(pair.first_select(), edge);
    assert_eq!(
        pair.private_limit(&exec, 1, NEVER, None, pair.first_select(), cut),
        edge
    );
}

#[test]
#[ignore = "requires the pinned cross-assembled images"]
fn boot_comm_uncontested_grant_is_in_the_cpu_at_the_next_cut() {
    use crate::x32::tests::boot_machine;

    let mut system = boot_machine(1);
    // Hold the slave at reset so the master's real COMM select has no wait.
    let pair = &mut system.machine.sys.slot.island.pair;
    let mut lines = Lines::from(pair.lines[1]);
    lines.reset = AsyncIn {
        level: 1,
        since: 0,
        edge_id: 1,
        released: None,
    };
    pair.schedule_lines(1, 0, lines);
    let mut audit = Inspect::trace(Trace::default(), TableKind::Audit);
    for clock in 0..300 {
        let grant = clock * TICK;
        run(&mut system, &mut audit, grant + 1);
        let pair = &system.machine.sys.slot.island.pair;
        let record = pair.records[0];
        if record.phase() != RecordPhase::Granted || record.target() != Storage::X32Comm as u16 {
            continue;
        }
        let req = *record.req();
        assert_eq!((req.request.edge, record.timing().grant), (grant, grant));
        let end = grant + 3 * TICK;
        let pending = pair.cpu[0].state().pending_transfers()[0].unwrap();
        assert_eq!(board_request(pending.req), req);
        assert!(pending.granted);
        assert_eq!(pending.next, end);
        let observed = Reservation {
            master: master(0),
            seq: req.seq,
            grant: top_time::Time::md(grant),
            end: Some(top_time::Time::md(end)),
        };
        assert_eq!(
            audit
                .obs
                .0
                .iter()
                .filter(|e| **e == BusTrace::Grant(observed))
                .count(),
            1
        );
        return;
    }
    panic!("master did not reach COMM");
}

#[test]
fn private_window_stops_at_a_pending_external_input() {
    // The peer sleeps with no deadline, so on either board nothing but
    // the pending input bounds this window.
    pending_external_input::<false>();
    pending_external_input::<true>();
}

fn pending_external_input<const LINK: bool>() {
    // The cached CPU batches while its peer sleeps. A RES edge scheduled
    // inside that window still reaches both chips on its own SH clock.
    let assert_at = DREQ_AT + 40 * TICK;
    let release_at = assert_at + 60 * TICK;
    let (_, _, paths) = compare(
        || seed_profile::<LINK>([cached_loop(), sleep_program()], false),
        &[DREQ_AT, release_at, release_at + 600 * TICK],
        |pair, at| {
            if at == DREQ_AT {
                pair.drive_reset(false, assert_at).unwrap();
            } else if at == release_at {
                pair.drive_reset(true, release_at).unwrap();
            }
        },
    );
    need(
        &paths,
        &[SchedulerPath::X32PairBatch, SchedulerPath::X32ExternalInput],
    );
}

#[test]
fn live_cart_hold_defers_peer_internal_io() {
    check_cart_hold_and_internal_io::<false>();
}

#[test]
fn peer_internal_io_completes_during_a_live_cart_hold() {
    check_cart_hold_and_internal_io::<true>();
}

fn check_cart_hold_and_internal_io<const PEER: bool>() {
    let make = || {
        let mut master = Program::default();
        master.constant(0, 0x2200_0100);
        master.load(0, 1);
        master.sleep();
        let mut slave = Program::default();
        if PEER {
            for _ in 0..10 {
                slave.emit(0x0009); // Issue the FRT load after the cartridge select.
            }
        }
        slave.constant(0, 0xffff_fe10);
        slave.emit(0x6100); // MOV.B @R0,R1 (FRT)
        slave.sleep();
        let mut system = seed_serial::<false, PEER>([master, slave], false);
        system.machine.sys.slot.harness.fixture_endpoints = false;
        system.machine.sys.slot.link.map.aden = true;
        system.machine.sys.slot.link.map.rv = true;
        system
    };
    let mut play = make();
    let mut exact = make();
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut overlaps = false;
    let mut completed = false;
    for cut in (1..=1800).step_by(21) {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut reference, cut);
        let pair = &play.machine.sys.slot.island.pair;
        let peer = &pair.records[1];
        let held = pair
            .cart_cycle()
            .is_some_and(|r| r.timing().effect.is_none());
        let expected = if PEER {
            RecordPhase::Granted
        } else {
            RecordPhase::Posted
        };
        overlaps |= held && peer.phase() == expected && io(peer.req());
        completed |= held && pair.dormant[1];
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
    }
    assert!(overlaps);
    assert_eq!(completed, PEER);
}

#[test]
fn live_cart_fill_and_dma_beats_match_exact_and_reload() {
    const DEST: u32 = SHARED + 0x80;
    // RV holds the first DMA beat open until this cut.
    const RV_CLEAR: u64 = 1701;
    let make = || {
        let mut master = Program::default();
        master.enable_cache();
        // Auto-request DMA of two longwords from the cartridge.
        master.write_register(0xffff_ff80, 0x2200_0100, Size::Long);
        master.write_register(0xffff_ff84, DEST | THROUGH, Size::Long);
        master.write_register(0xffff_ff88, 2, Size::Long);
        master.write_register(0xffff_ff8c, 0x4a01, Size::Long);
        master.write_register(0xffff_ffb0, 1, Size::Long);
        master.constant(2, 0x0200_0100);
        master.load(2, 3); // Miss: the line fill takes four cartridge beats.
        master.load(2, 4); // Hit: no select.
        master.sleep();
        let mut slave = Program::default();
        slave.constant(2, 0x2200_0100);
        for _ in 0..6 {
            slave.load(2, 3);
        }
        slave.sleep();
        let mut system = seed([master, slave]);
        system.machine.sys.slot.harness.fixture_endpoints = false;
        system.machine.sys.slot.link.map.aden = true;
        system.machine.sys.slot.link.map.rv = true;
        system
    };
    let mut play = make();
    let mut exact = make();
    let mut continuous = make();
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    let mut slot = play.slot();
    let (mut fill, mut dma, mut dma_open) = (0, 0, false);
    let mut last = None;
    let cuts = (1..=8000).step_by(17);
    run(&mut continuous, &mut Play, RV_CLEAR);
    continuous.machine.sys.slot.link.map.rv = false;
    run(&mut continuous, &mut Play, cuts.clone().last().unwrap());
    for cut in cuts {
        run(&mut play, &mut Play, cut);
        run(&mut exact, &mut reference, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "cut {cut}");
        play.save(&mut slot).unwrap();
        play.load(&mut slot).unwrap();
        if cut == RV_CLEAR {
            play.machine.sys.slot.link.map.rv = false;
            exact.machine.sys.slot.link.map.rv = false;
        }
        let pair = &play.machine.sys.slot.island.pair;
        if let Some(record) = pair.cart_cycle() {
            let req = record.req();
            dma_open |= req.master == master(2) && record.timing().end.is_none();
            if last != Some((req.master, req.seq)) {
                last = Some((req.master, req.seq));
                fill += u32::from(req.master == master(0) && req.addr >> 28 == 0);
                dma += u32::from(req.master == master(2));
            }
        }
    }
    assert_eq!(hash(&mut continuous), hash(&mut play));
    let pair = &play.machine.sys.slot.island.pair;
    assert!(dma_open && fill > 1 && dma > 0, "fill {fill}, DMA {dma}");
    assert_eq!(pair.chip_regs(0).r[3], 0x60fe_0000);
    assert_eq!(pair.chip_regs(0).r[4], 0x60fe_0000);
    assert_eq!(pair.chip_regs(1).r[3], 0x60fe_0000);
    assert_eq!([read(pair, DEST), read(pair, DEST + 4)], [0x60fe_0000; 2]);
}

// A live M cart reader plus two sleeping CPUs. DMAC0 is independently
// clocked by external DREQ1 and streams cart ROM into SDRAM while M waits.
fn sleeping_cart_dma_fixture() -> System<S32x> {
    let mut program = Program::default();
    program.write_register(0xffff_ff90, 0x2200_0100, Size::Long);
    program.write_register(0xffff_ff94, (SHARED + 0x80) | THROUGH, Size::Long);
    program.write_register(0xffff_ff98, 16, Size::Long);
    program.write_register(0xffff_ff9c, 0x5821, Size::Long);
    program.write_register(0xffff_ffb0, 1, Size::Long);
    program.sleep();
    let mut system = seed([program, sleep_program()]);
    system.machine.sys.slot.harness.fixture_endpoints = false;
    system.machine.sys.slot.link.map.aden = true;
    system.machine.sys.slot.link.map.rv = false;
    system.machine.sys.md.seed_writer(
        &[0x00, 0xff, 0xff, 0xf0, 0x00, 0xff, 0x10, 0x00],
        &[0x30, 0x39, 0x00, 0x88, 0x01, 0x00, 0x60, 0xf8],
    );
    system
}

#[derive(Clone, Default)]
struct SleepingDmaTrace {
    cycles: Vec<(u8, Event)>,
    cart: Vec<Reservation>,
}
impl crate::Rewind for SleepingDmaTrace {
    type Mark = Self;
    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, mark: &Self) {
        self.clone_from(mark);
    }
}
impl Observer for SleepingDmaTrace {
    type Reason = Infallible;
    const ENABLED: bool = true;
    const MD_EVENTS: bool = true;
    fn event(&mut self, master: u8, event: &Event) {
        if matches!(event, Event::Cycle { .. }) {
            self.cycles.push((master, *event));
        }
    }
    fn reserve(&mut self, resource: u16, reservation: &Reservation) {
        if resource == Resource::Cartridge as u16 {
            self.cart.push(*reservation);
        }
    }
    fn apply(&mut self, _: u16, _: &Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<Infallible> {
        Flow::Continue
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn sleeping_cpu_dma_cart_floor_matches_actual_selects_at_every_cut() {
    let mut scout = sleeping_cart_dma_fixture();
    run(&mut scout, &mut Play, DREQ_AT);
    assert!(
        scout
            .machine
            .sys
            .slot
            .island
            .pair
            .dormant
            .iter()
            .all(|&d| d)
    );
    // Find a real future M select without using any X floor query. Align the
    // independent DREQ synchronizer so the first DMAC select ties this select.
    let tied_at = (DREQ_AT + 1..DREQ_AT + 1000)
        .find_map(|cut| {
            run(&mut scout, &mut Play, cut);
            scout
                .machine
                .sys
                .md
                .cart_cycle()
                .filter(|r| r.timing().grant >= DREQ_AT + 3 * TICK)
                .map(|r| r.timing().grant)
        })
        .expect("M selects the live cartridge");
    let input = tied_at - 3 * TICK;
    let end = tied_at + 4000;
    let make = || {
        let mut system = sleeping_cart_dma_fixture();
        run(&mut system, &mut Play, input);
        assert!(
            system
                .machine
                .sys
                .slot
                .island
                .pair
                .dormant
                .iter()
                .all(|&d| d)
        );
        system.machine.sys.slot.island.pair.cpu[0].sample_dreq(1, true, input);
        assert_eq!(
            system.machine.sys.slot.island.pair.cpu[0].next_dma_start(input),
            Some(tied_at)
        );
        system
    };
    let mut oracle = make();
    let mut exact = Inspect::trace(SleepingDmaTrace::default(), TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    run(&mut oracle, &mut exact, end);
    let selects: Vec<_> = exact
        .obs
        .cycles
        .iter()
        .filter_map(|&(id, event)| match event {
            Event::Cycle {
                target, grant, seq, ..
            } if id == master(CHIP) && target == Storage::X32Cartridge as u16 => Some((grant, seq)),
            _ => None,
        })
        .collect();
    assert_eq!(selects.len(), 16, "DMAC streams all cart reads");
    assert_eq!(selects[0].0, tied_at, "M/DMAC selects really tie");
    assert!(
        exact.obs.cycles.iter().any(|&(id, event)| matches!(event,
            Event::Cycle { addr: 0x88_0100, grant, .. }
            if id == 0 && grant == tied_at
        )),
        "the in-flight M select has the same original grant edge"
    );
    let sh = exact
        .obs
        .cart
        .iter()
        .position(|r| r.master == master(CHIP))
        .unwrap();
    let md = exact
        .obs
        .cart
        .iter()
        .position(|r| r.master == 0 && r.grant.edge >= tied_at)
        .unwrap();
    assert!(sh < md, "SH wins the tied cartridge select");

    let (mut candidate, mut stepped) = (make(), make());
    let mut step = Inspect::trace(Silent, TableKind::Exact);
    step.steps = NonZeroU32::MIN;
    let (mut checked, mut overlap) = (0, false);
    for cut in input..=end {
        run(&mut candidate, &mut Play, cut);
        let pair = &candidate.machine.sys.slot.island.pair;
        let mut play = Play;
        let exec = Execution::new(&mut play, end, S32x::table(TableKind::Fast));
        if let Some(&(actual, _)) = selects.iter().find(|&&(at, _)| at >= cut) {
            let promise = pair.cart_floor(&exec, cut);
            assert!(
                promise <= actual,
                "cart promise {promise} skips first actual DMAC cart select {actual} at decision cut {cut}"
            );
            checked += 1;
            overlap |= pair.dormant[0] && candidate.machine.sys.md.cart_cycle().is_some();
        }
        run(&mut stepped, &mut step, cut);
        assert_eq!(
            hash(&mut candidate),
            hash(&mut stepped),
            "sleeping DMAC at {cut}"
        );
    }
    assert!(
        checked > 0 && overlap,
        "sleeping DMAC and in-flight M select audited"
    );
}

/// The opt-in hooks watch Play. They must not steer it, and a folded
/// drain must report the phases that one-step Exact runs one by one.
#[cfg(feature = "serial-measurement")]
mod measured {
    use super::*;
    use crate::measurement::{Mark, Measurement};

    #[derive(Default)]
    struct Sink {
        events: Vec<Measurement>,
        paths: RefCell<Vec<SchedulerPath>>,
    }

    struct Measured<const EXACT: bool>(Sink);
    impl<const EXACT: bool> Exec for Measured<EXACT> {
        fn calendar_policy_id(&self) -> Option<core::any::TypeId> {
            Some(core::any::TypeId::of::<Self>())
        }
        type Obs = Silent;
        const STEPPED: bool = EXACT;
        const MEASURE: bool = true;

        fn measurement(&mut self, event: Measurement) {
            self.0.events.push(event);
        }
        fn table_kind(&self) -> TableKind {
            if EXACT {
                TableKind::Exact
            } else {
                TableKind::Fast
            }
        }
        fn steps(&self) -> NonZeroU32 {
            if EXACT {
                NonZeroU32::MIN
            } else {
                NonZeroU32::MAX
            }
        }
        fn observer(&mut self) -> Option<&mut Self::Obs> {
            None
        }
        fn stopping(&self) -> bool {
            false
        }
        fn resumed(&self, _: &ProbeEvent) -> bool {
            false
        }
        fn path_hit(&self, path: SchedulerPath) {
            self.0.paths.borrow_mut().push(path);
        }
    }

    /// Phase steps, pair-bus grants off the chip and retired instructions,
    /// for the two CPUs and then the two DMACs.
    fn work(events: &[Measurement]) -> [[u64; 3]; SLOTS] {
        let mut work = [[0; 3]; SLOTS];
        let slot = |id: u8| usize::from(id - master(0));
        for event in events {
            match event.mark {
                Mark::Step(id) => work[slot(id)][0] += 1,
                Mark::External(id) => work[slot(id)][1] += 1,
                Mark::Retired { master, count } => work[slot(master)][2] += count,
                _ => {}
            }
        }
        work
    }

    /// Stores to a cached line, which the store drain folds.
    fn store_loop() -> Program {
        let mut p = Program::default();
        p.enable_cache();
        p.constant(8, SHARED);
        p.load(8, 1);
        for _ in 0..3 {
            p.store(1, 8);
            p.emit(0x7101); // ADD #1,R1
        }
        p.emit(0xaff8); // BRA to the first store
        p.emit(0x0009);
        p
    }

    #[test]
    fn hooks_leave_play_alone_and_count_folded_phases() {
        type Case = (&'static str, fn() -> System<S32x>);
        let cases: [Case; 8] = [
            ("cached loops", || seed([cached_loop(), cached_loop()])),
            ("cached stores", || seed([store_loop(), cached_loop()])),
            ("cached and bus loop", || seed([cached_loop(), bus_loop()])),
            ("cached readers", || seed([reader(14), reader(20)])),
            ("mailbox", || seed([mailbox(0), mailbox(1)])),
            ("byte lanes", || seed([lanes(0), lanes(1)])),
            ("sleep", || seed([sleep_program(), cached_loop()])),
            ("dma", dma_fixture),
        ];
        let (mut batched, mut dma_beats) = (0, 0);
        for (name, init) in cases {
            let (b, d) = check_hooks(name, init);
            batched += b;
            dma_beats += d;
        }
        // The wired SCI profile (reference 249) has its own machine type.
        let (b, d) = check_hooks("serial", || serial_fixture(0));
        batched += b;
        dma_beats += d;
        // The comparison needs folded drains on the measured side.
        assert_ne!(batched, 0);
        assert_ne!(dma_beats, 0);
    }

    /// One fixture of `hooks_leave_play_alone_and_count_folded_phases`:
    /// returns its folded batches and DMA beats.
    fn check_hooks<const LINK: bool>(
        name: &str,
        init: impl Fn() -> System<S32xProfile<LINK>>,
    ) -> (usize, u64) {
        let (mut batched, mut dma_beats) = (0, 0);
        let (mut plain, mut play, mut exact, mut seen) = (init(), init(), init(), init());
        let mut unmeasured = CountedPlay(RefCell::new(Vec::new()));
        let mut folded = Measured::<false>(Sink::default());
        let mut stepped = Measured::<true>(Sink::default());
        let mut observed = Inspect::trace(Trace::default(), TableKind::Exact);
        observed.steps = NonZeroU32::MIN;
        let mut rng = 0x4d22_u32;
        let mut cut = 0;
        for _ in 0..32 {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            cut += 1 + u64::from(rng % 997);
            run_pair(&mut plain, &mut unmeasured, cut);
            run_pair(&mut play, &mut folded, cut);
            run_pair(&mut exact, &mut stepped, cut);
            run_pair(&mut seen, &mut observed, cut);
            let expected = hash(&mut plain);
            assert_eq!(hash(&mut play), expected, "{name}: measured Play at {cut}");
            assert_eq!(
                hash(&mut exact),
                expected,
                "{name}: measured Exact at {cut}"
            );
            assert_eq!(hash(&mut seen), expected, "{name}: observed Exact at {cut}");
            // Same branches in the same order: the hooks changed no bound.
            assert_eq!(
                *folded.0.paths.borrow(),
                *unmeasured.0.borrow(),
                "{name}: scheduler paths at {cut}"
            );
            assert_eq!(
                work(&folded.0.events),
                work(&stepped.0.events),
                "{name}: folded and stepped work at {cut}"
            );
        }
        let counted = work(&folded.0.events);
        assert_ne!(counted[0][0] + counted[1][0], 0, "{name}: no CPU step");
        // The observer's own stream gives the cycles that ended. At most
        // one granted cycle per slot is still open at the cut.
        let mut ended = [0; SLOTS];
        for (id, event) in observed.obs.cycles() {
            let Event::Cycle { kind, .. } = event else {
                unreachable!()
            };
            if !matches!(kind, CycleKind::IoRead | CycleKind::IoWrite) {
                ended[usize::from(id - master(0))] += 1;
            }
        }
        for slot in 0..SLOTS {
            let granted = counted[slot][1];
            assert!(
                granted == ended[slot] || granted == ended[slot] + 1,
                "{name}: slot {slot} granted {granted}, ended {}",
                ended[slot]
            );
        }
        // A DMAC spends a phase to post each beat and one to take it.
        for dmac in CHIP..SLOTS {
            dma_beats += ended[dmac];
            assert_eq!(counted[dmac][0], 2 * ended[dmac], "{name}: DMAC {dmac}");
        }
        batched += folded
            .0
            .paths
            .borrow()
            .iter()
            .filter(|path| matches!(path, SchedulerPath::X32PairBatch))
            .count();
        assert!(
            !stepped
                .0
                .paths
                .borrow()
                .iter()
                .any(|path| matches!(path, SchedulerPath::X32PairBatch)),
            "{name}: the stepped reference batched"
        );
        (batched, dma_beats)
    }
}

/// The full adapter, including repeated MD borrows, must see an SCI rewrite
/// and later external clocks without discarding every X leaf on re-entry.
#[test]
fn adapter_calendar_retains_hits_across_a_mid_window_sci_rearm() {
    fn case<const LINK: bool>(reverse: bool) {
        let init = || {
            let mut system =
                seed_profile::<LINK>([rxi_source(Some(226)), rxi_through_receiver(28)], reverse);
            install_handler(&mut system);
            system
        };
        let (mut play, mut exact, mut continuous) = (init(), init(), init());
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let mut image = play.slot();
        for cut in (1..=192)
            .chain((193..13_100).step_by(113))
            .chain(13_100..=13_350)
            .chain([14_000])
        {
            run(&mut play, &mut Play, cut);
            run(&mut exact, &mut reference, cut);
            assert_eq!(
                hash(&mut play),
                hash(&mut exact),
                "SCI link {LINK}, reverse {reverse}, cut {cut}"
            );
            if cut % 47 == 0 {
                play.save(&mut image).unwrap();
                play.load(&mut image).unwrap();
            }
        }
        run(&mut continuous, &mut Play, 14_000);
        assert_eq!(hash(&mut play), hash(&mut continuous));
        if LINK {
            assert_eq!(read(&play.machine.sys.slot.island.pair, IRQ_OUT), 0x5a);
        }
    }
    for reverse in [false, true] {
        case::<false>(reverse);
        case::<true>(reverse);
    }
}

#[test]
fn earliest_sh_input_clips_the_outward_certificate_at_every_prefix_cut() {
    fn initial() -> Sh2Pair {
        let mut pair = Sh2Pair::new(false, CartridgeSlot::Inserted);
        pair.released = true;
        start_chip_at(&mut pair, 0, 1000);
        start_chip_at(&mut pair, 1, 1000);
        let mut lines = Lines::QUIET;
        lines.reset = AsyncIn {
            level: 1,
            edge_id: 1,
            since: 21,
            released: None,
        };
        pair.schedule_lines(0, 21, lines);
        pair
    }
    let pair = initial();
    let mut play = Play;
    let query = Execution::for_test(&mut play, 1001, &crate::x32::FAST);
    let promised = pair.outward_floor(&query, 0);
    let mut first_actual = None;
    for cut in 0..=23 {
        let mut reference = initial();
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        reference.run(
            &mut Execution::for_test(&mut exact, cut, &crate::x32::EXACT),
            cut,
        );
        if reference.inputs[0].is_none() {
            first_actual.get_or_insert(cut - 1);
        }
        if cut <= 21 {
            assert!(reference.inputs[0].is_some());
        }
    }
    let actual = first_actual.expect("independent exact receiver delivered the input");
    assert_eq!(actual, 21);
    assert!(
        promised <= actual,
        "omitted SH input: promised {promised}, first actual input {actual}"
    );
}

#[test]
fn owner_milestone_bounds_every_private_cached_prefix_cut() {
    struct Device {
        due: u64,
        stopped: bool,
    }
    impl LocalTargets<Play> for Device {
        const ENABLED: bool = true;
        fn milestone(&self, _: u64) -> u64 {
            if self.stopped { u64::MAX } else { self.due }
        }
        fn service(&mut self, at: u64, _: &mut Execution<'_, Play>) -> Option<(CycleReq, u64)> {
            assert_eq!(at, self.due);
            self.stopped = true;
            None
        }
        fn limit(&mut self, offered: u64, _: [u64; 2], _: &Execution<'_, Play>, _: u64) -> u64 {
            if self.stopped {
                offered.min(self.due + 1)
            } else {
                offered
            }
        }
        fn grant(
            &mut self,
            _: CycleReq,
            _: Storage,
            _: u64,
            _: &Execution<'_, Play>,
        ) -> Option<Timing> {
            unreachable!("cached private prefix has no outward grant")
        }
        fn can_effect(&self, _: &CycleReq, _: Storage, _: u64, _: &Execution<'_, Play>) -> bool {
            false
        }
        fn effect(
            &mut self,
            _: CycleReq,
            _: Storage,
            _: u64,
            _: &mut Comm,
            _: &mut Execution<'_, Play>,
        ) -> (u32, CycleStatus) {
            unreachable!("cached private prefix has no outward effect")
        }
    }
    const WARM: u64 = 10_000;
    for offset in 1..=70 {
        let (mut owner, mut reference) = (
            seed([cached_loop(), sleep_program()]),
            seed([cached_loop(), sleep_program()]),
        );
        run_pair(&mut owner, &mut Play, WARM);
        let due = WARM + offset;
        let mut device = Device {
            due,
            stopped: false,
        };
        let end = owner.machine.sys.slot.island.pair.run_owned(
            &mut Execution::for_test(&mut Play, WARM + 1000, S32x::table(TableKind::Fast)),
            WARM + 1000,
            &mut device,
        );
        assert_eq!(end, due + 1);
        assert!(device.stopped);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        run_pair(&mut reference, &mut exact, due + 1);
        assert_eq!(
            hash(&mut owner),
            hash(&mut reference),
            "private prefix crossed device milestone at {due}"
        );
    }
}

fn play_lead_spinner() -> Program {
    let mut p = Program::default();
    p.enable_cache();
    p.emit(0x7001);
    p.emit(0xaffd);
    p.emit(0x0009);
    p
}
fn play_lead_fixture() -> System<S32x> {
    let mut sys = seed_profile::<false>([play_lead_spinner(), play_lead_spinner()], false);
    sys.machine.sys.slot.harness.fixture_endpoints = false;
    sys.machine.sys.md.seed_writer(
        &[0, 0xff, 0xff, 0xf0, 0, 0xff, 0x10, 0],
        &[0x4e, 0x72, 0x27, 0],
    );
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    run(&mut sys, &mut exact, 4001);
    sys.machine.sys.slot.island.pair.fixture = false;
    sys
}
#[test]
#[ignore = "B1: requires the equalized cell driver; B0 loop is disabled"]
fn play_lead_cached_pair_matches_exact_at_every_tick() {
    let mut play = play_lead_fixture();
    let mut exact = play_lead_fixture();
    let mut policy = CountedPlay(RefCell::new(Vec::new()));
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;
    for cut in 4002..4602 {
        run(&mut play, &mut policy, cut);
        run(&mut exact, &mut reference, cut);
        assert_eq!(hash(&mut play), hash(&mut exact), "lead cut {cut}");
    }
    let mut continuous = play_lead_fixture();
    run(&mut continuous, &mut Play, 4601);
    assert_eq!(
        hash(&mut continuous),
        hash(&mut exact),
        "uninterrupted lead"
    );
    need(&policy.0.into_inner(), &[SchedulerPath::X32PlayWindow]);
}

#[test]
#[ignore = "B1: requires the equalized cell driver; B0 loop is disabled"]
fn play_lead_sdram_fills_io_and_dma_match_seeded_exact_cuts() {
    let make = |dma: bool| {
        let mut sys = seed_profile::<false>(
            [bus_loop(), if dma { dma_program() } else { bus_loop() }],
            false,
        );
        sys.machine.sys.slot.harness.fixture_endpoints = false;
        sys.machine.sys.md.seed_writer(
            &[0, 0xff, 0xff, 0xf0, 0, 0xff, 0x10, 0],
            &[0x4e, 0x72, 0x27, 0],
        );
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        run(&mut sys, &mut exact, 501);
        assert!(
            sys.machine
                .sys
                .slot
                .island
                .pair
                .records
                .iter()
                .all(|r| r.phase() == RecordPhase::Idle || r.req().addr >= 8)
        );
        sys.machine.sys.slot.island.pair.fixture = false;
        sys
    };
    for dma in [false, true] {
        let mut play = make(dma);
        let mut exact = make(dma);
        let mut one = Inspect::trace(Silent, TableKind::Exact);
        one.steps = NonZeroU32::MIN;
        let mut seed = 0x9e37_79b9u32;
        let mut cut = 501;
        let mut slot = play.slot();
        for _ in 0..100 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            cut += 1 + u64::from(seed % 499);
            run(&mut play, &mut Play, cut);
            run(&mut exact, &mut one, cut);
            assert_eq!(
                hash(&mut play),
                hash(&mut exact),
                "SDRAM/IO/DMA lead {dma}, cut {cut}"
            );
            play.save(&mut slot).unwrap();
            play.load(&mut slot).unwrap();
        }
        let mut continuous = make(dma);
        run(&mut continuous, &mut Play, cut);
        assert_eq!(
            hash(&mut continuous),
            hash(&mut exact),
            "continuous SDRAM/IO/DMA {dma}"
        );
    }
}

#[test]
fn peer_private_read_sees_the_leading_turn_across_every_tick_cut() {
    // At reset both programs load the through alias. The master runs first
    // and stores 0x5a later in its first ten-clock turn than the slave's load.
    let make = || {
        let mut master = Program::default();
        master.constant(1, THROUGH | SHARED);
        master.emit(0xe05a); // MOV #0x5a,R0
        master.emit(0x0009);
        master.store(0, 1);
        master.sleep();
        let mut slave = Program::default();
        slave.constant(1, THROUGH | SHARED);
        slave.load(1, 2);
        slave.sleep();
        seed_serial::<false, true>([master, slave], false)
    };
    let mut uncut = make();
    let mut ticked = make();
    run(&mut uncut, &mut Play, 140);
    let mut slot = ticked.slot();
    for cut in 1..=140 {
        assert!(matches!(
            ticked.run_until(&mut Play, top_time::Time::md(cut), &mut slot),
            crate::RunOutcome::Reached(_)
        ));
    }
    assert_eq!(uncut.machine.sys.slot.island.pair.chip_regs(1).r[2], 0x5a);
    assert_eq!(ticked.machine.sys.slot.island.pair.chip_regs(1).r[2], 0x5a);
    assert_eq!(hash(&mut uncut), hash(&mut ticked));
}

#[test]
fn peer_line_fill_costs_twelve_clocks_and_through_read_has_no_wait() {
    let mut master = Program::default();
    master.enable_cache();
    master.constant(1, SHARED);
    master.load(1, 2);
    master.load(1, 3); // local hit
    master.constant(1, THROUGH | SHARED);
    master.load(1, 4);
    master.sleep();
    let mut slave = Program::default();
    slave.sleep();
    let mut system = seed_serial::<false, true>([master, slave], false);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Exact);
    run(&mut system, &mut trace, 2500);
    let reads: Vec<_> = trace
        .obs
        .cycles()
        .filter_map(|(id, event)| match event {
            Event::Cycle {
                kind: CycleKind::Read,
                addr,
                request,
                grant,
                effect,
                ..
            } if id == 3 && (SHARED..SHARED + 16).contains(&(addr & !THROUGH)) => {
                Some((addr, grant - request, effect - grant))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        reads,
        [
            (SHARED + 4, 0, 84),
            (SHARED + 8, 0, 0),
            (SHARED + 12, 0, 0),
            (SHARED, 0, 0),
            (THROUGH | SHARED, 0, 0)
        ]
    );
    assert_eq!(
        system.machine.sys.slot.island.pair.chip_regs(0).r[2..5],
        [ORIGINAL; 3]
    );
}

struct NoMd;
impl crate::x32::cooperative::Host for NoMd {
    fn cart(&mut self, _: &CycleReq, _: u32, _: u64) -> u32 {
        panic!("unexpected cartridge access")
    }
    fn pwm_config(&mut self, _: u64, _: u16, _: [i16; 2], _: Option<u64>) {}
    fn pwm_sample(&mut self, _: u64, _: u16, _: [i16; 2]) {}
}

fn release_cooperative_pair(machine: &mut crate::x32::S32xMachine<false, true, false>) {
    let x = &mut machine.slot.island;
    let vectors = core::array::from_fn(|i| x.pair.sdram.bytes()[8 * i..8 * i + 8].into());
    x.pair.cold_boot(vectors);
    machine.slot.link.map.aden = true;
    machine.slot.link.map.released = true;
}

#[test]
fn cooperative_clear_before_rte_counts_each_pwm_interrupt_once() {
    for chip in 0..2 {
        let mut main = Program::default();
        main.constant(0, SDRAM_BASE + 0x600);
        main.emit(0x402e); // LDC R0,VBR
        main.write_register(THROUGH | 0x4000, 1, Size::Word); // enable PWM
        main.constant(1, THROUGH | IRQ_OUT);
        main.constant(2, THROUGH | 0x401c);
        main.emit(0xe000); // MOV #0,R0
        main.emit(0x400e); // LDC R0,SR
        main.sleep();
        main.emit(0xaffc); // BRA back to SLEEP
        main.emit(0x0009);

        let mut programs = [main, sleep_program()];
        programs.swap(0, chip);
        let mut system = seed(programs);
        let machine = &mut system.machine.sys;
        let mut handler = Program::default();
        handler.load(1, 3);
        handler.emit(0x7301); // ADD #1,R3
        handler.store(3, 1);
        handler.emit(0x2201); // MOV.W R0,@R2 (clear PWM)
        handler.emit(0x002b); // RTE
        handler.emit(0x0009); // NOP
        let ram = &mut machine.slot.island.pair.sdram;
        handler.assemble(ram, 0x800);
        assert!(ram.write(0x600 + 67 * 4, &(SDRAM_BASE + 0x800).to_be_bytes()));
        release_cooperative_pair(machine);

        // Wake a sleeping SH one clock later in each ten-clock peer period.
        let x = &mut machine.slot.island;
        for phase in 0..10 {
            let at = (200 * (phase + 1) + phase) * TICK;
            x.catch_up(&mut machine.slot.link.map, &mut NoMd, at, (), &mut ());
            assert!(!machine.slot.link.map.irq.raise(1)[chip]);
            x.catch_up(
                &mut machine.slot.link.map,
                &mut NoMd,
                at + 100 * TICK,
                (),
                &mut (),
            );
            assert_eq!(
                u64::from(read(&x.pair, IRQ_OUT)),
                phase + 1,
                "chip {chip}, phase {phase}"
            );
        }
    }
}

#[test]
fn cooperative_edge_requested_dma_drains_a_prefilled_fifo_while_cpu_sleeps() {
    let mut program = Program::default();
    for (register, value) in [
        (0xffff_ff80, 0x2000_4012),
        (0xffff_ff84, DMA_DEST | THROUGH),
        (0xffff_ff88, 8),
        (0xffff_ff8c, 0x44e1),
        (0xffff_ffb0, 1),
    ] {
        program.write_register(register, value, Size::Long);
    }
    program.sleep();
    let mut system = seed([program, sleep_program()]);
    let machine = &mut system.machine.sys;
    release_cooperative_pair(machine);
    let x = &mut machine.slot.island;
    x.catch_up(&mut machine.slot.link.map, &mut NoMd, DREQ_AT, (), &mut ());
    for (addr, data) in [(0xa1_5110, 8), (0xa1_5106, 4)]
        .into_iter()
        .chain((1..=8).map(|word| (0xa1_5112, 0x1200 + word)))
    {
        let q = CycleReq {
            addr,
            data,
            size: Size::Word,
            kind: CycleKind::Write,
            ..CycleReq::default()
        };
        assert!(
            x.md_access((), &mut machine.slot.link.map, &mut NoMd, &q, DREQ_AT)
                .is_some()
        );
    }
    let view = x.cooperative.devices.inspect();
    assert!(view.pin && view.programmed && !view.armed);
    assert_eq!((view.ready, view.count), (3, 0));
    assert_eq!(read(&x.pair, DMA_DEST), 0);
    x.catch_up(
        &mut machine.slot.link.map,
        &mut NoMd,
        DREQ_AT * 2,
        (),
        &mut (),
    );
    assert_eq!(read(&x.pair, DMA_DEST), 0x1201_1202);
    assert_eq!(read(&x.pair, DMA_DEST + 4), 0x1203_1204);
    assert_eq!(read(&x.pair, DMA_DEST + 8), 0x1205_1206);
    assert_eq!(read(&x.pair, DMA_DEST + 12), 0x1207_1208);
}

#[test]
fn intc_word_and_byte_accesses_agree_across_grants_and_cuts() {
    let (play, _, _) = compare(
        || {
            let mut p = Program::default();
            p.write_register(0xffff_fe62, 0x1234, Size::Word);
            p.emit(0x6201); // mov.w @r0,r2
            p.write_register(0xffff_fe63, 0x55, Size::Byte);
            p.emit(0x6300); // mov.b @r0,r3
            p.write_register(0xffff_fe62, 0x67, Size::Byte);
            p.emit(0x6401); // mov.w @r0,r4
            p.sleep();
            seed([p, sleep_program()])
        },
        &[300 * TICK],
        |_, _| {},
    );
    let regs = &play.machine.sys.slot.island.pair.cpu[0].state().regs;
    assert_eq!(&regs.r[2..5], &[0x1234, 0x55, 0x6755]);
}
