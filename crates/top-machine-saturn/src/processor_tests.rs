// SPDX-License-Identifier: MPL-2.0
//! The conversion at its edges, and a program that runs across clock changes.

use alloc::{boxed::Box, vec, vec::Vec};

use top_sh7604::{
    Config, Sh7604,
    isa::{IsaHypotheses, Registers},
};
use top_state::{Pod, Put, Stateful, file};
use top_time::{
    DomainId, Epoch, SaturnClock, SaturnStandard, SaturnTimebase, SwitchError, SwitchedClock, Time,
};

use crate::processor::{
    Answer, Board, ClockOrigin, Line, LocalTime, Pins, Request, SystemClock, drive_nmi, reached,
    run,
};
use crate::state::{BOARD_CHUNK, BOARD_VERSION, BoardScalars};

const NTSC: SaturnTimebase = SaturnTimebase::new(SaturnStandard::Ntsc);
const PAL: SaturnTimebase = SaturnTimebase::new(SaturnStandard::Pal);
const SLOW: SaturnClock = SaturnClock::Dots320;
const FAST: SaturnClock = SaturnClock::Dots352;

const fn clocks(n: u64) -> LocalTime {
    LocalTime::from_clocks(n)
}

#[test]
fn a_clock_edge_converts_without_a_remainder() {
    for time in [NTSC, PAL] {
        let mut origin = ClockOrigin::power_on(time, SLOW);
        let edge = origin.change(time, FAST, [clocks(1_000), clocks(990)], clocks(0));
        assert_eq!(edge, Some(clocks(1_000)));
        let (slow, fast) = (time.system_clock(SLOW), time.system_clock(FAST));
        assert_eq!(origin.time_of(clocks(1_000)), Time::saturn(1_000 * slow));
        for n in [1_000, 1_001, 1_007, 123_456_789] {
            let at = origin.time_of(clocks(n));
            assert_eq!(at.edge, 1_000 * slow + (n - 1_000) * fast);
            assert_eq!(origin.clock_at(at), clocks(n));
        }
    }
}

#[test]
fn an_instant_between_edges_is_seen_at_the_next_edge() {
    for (time, setting, worst) in [
        (NTSC, FAST, 20_190),
        (NTSC, SLOW, 21_514),
        (PAL, FAST, 45_078),
        (PAL, SLOW, 48_034),
    ] {
        let origin = ClockOrigin::power_on(time, setting);
        let edge = origin.time_of(clocks(50)).edge;
        for late in [1, 2, worst] {
            let seen = origin.clock_at(Time::saturn(edge + late));
            assert_eq!(seen, clocks(51));
            let delay = origin.time_of(seen).edge - (edge + late);
            assert!(delay <= worst);
        }
        let delay = origin.time_of(clocks(51)).edge - (edge + 1);
        assert_eq!(delay, worst);
        // Sound samples keep their own time: only the delivery is rounded.
        for sample in 1..200 {
            let at = Time::saturn(sample * time.sound_sample());
            let seen = origin.time_of(origin.clock_at(at)).edge;
            assert!((at.edge..=at.edge + worst).contains(&seen));
        }
    }
    // The units of the processor crate, by the same rule.
    assert_eq!(LocalTime::from_units(7 * 9), clocks(9));
    assert_eq!(LocalTime::from_units(7 * 9 + 1), clocks(10));
}

#[test]
fn time_does_not_go_back_around_a_change() {
    for (from, to) in [(SLOW, FAST), (FAST, SLOW)] {
        let (old, new) = (NTSC.system_clock(from), NTSC.system_clock(to));
        let mut origin = ClockOrigin::power_on(NTSC, from);
        let before = origin;
        // One processor is a long access ahead. What it asked for before the
        // edge keeps its tick, and so do the clocks the other still has to do.
        let edge = origin.change(NTSC, to, [clocks(140), clocks(100)], clocks(0));
        assert_eq!(edge, Some(clocks(140)));
        for n in 100..=140 {
            assert_eq!(origin.time_of(clocks(n)), before.time_of(clocks(n)));
        }
        for n in 100..180 {
            let [this, next] = [n, n + 1].map(|n| origin.time_of(clocks(n)).edge);
            assert_eq!(next - this, if n < 140 { old } else { new });
            assert_eq!(origin.clock_at(Time::saturn(this)), clocks(n));
            assert_eq!(origin.clock_at(Time::saturn(this + 1)), clocks(n + 1));
        }
        // The next change waits for the processor behind.
        let held = origin;
        assert_eq!(
            origin.change(NTSC, from, [clocks(150), clocks(139)], clocks(0)),
            None
        );
        assert_eq!(origin, held);
        let edge = origin.change(NTSC, from, [clocks(150), clocks(140)], clocks(0));
        assert_eq!(edge, Some(clocks(150)));
    }
}

/// The saved origin is the case of ADR-0099 in which every edge is a whole tick.
#[test]
fn the_origin_follows_the_shared_contract() {
    for time in [NTSC, PAL] {
        let ratio = |setting| (time.system_clock(setting), 1);
        let (num, den) = ratio(SLOW);
        let mut origin = ClockOrigin::power_on(time, SLOW);
        let mut shared = SwitchedClock::power_on(Epoch::new(0, 0, num, den, 0).unwrap()).unwrap();
        for (step, setting) in [FAST, SLOW, FAST, FAST, SLOW].into_iter().enumerate() {
            let [behind, ahead] = [1_000, 1_037].map(|n| n + 1_003 * step as u64);
            let both = [clocks(behind), clocks(ahead)];
            assert_eq!(
                origin.change(time, setting, both, clocks(0)),
                Some(clocks(ahead))
            );
            assert_eq!(
                shared.switch(ahead, ratio(setting), &[behind, ahead]),
                Ok(())
            );
            // Neither makes another change while one processor is behind.
            assert_eq!(origin.change(time, SLOW, both, clocks(0)), None);
            assert_eq!(
                shared.switch(ahead, ratio(SLOW), &[behind, ahead]),
                Err(SwitchError::HistoryInUse)
            );
            for n in behind..ahead + 40 {
                let tick = origin.time_of(clocks(n)).edge;
                assert_eq!(shared.tick_ceiling(n), Some(tick));
                for at in [tick, tick + 1] {
                    let seen = origin.clock_at(Time::saturn(at)).clocks();
                    assert_eq!(shared.first_edge(Epoch::TICKS, at), Some(seen));
                }
            }
        }
    }
}

#[test]
fn conversions_saturate_at_the_sentinel() {
    let origin = ClockOrigin::power_on(PAL, SLOW);
    assert_eq!(origin.time_of(clocks(u64::MAX)).edge, u64::MAX);
    assert_eq!(clocks(u64::MAX).after(1), clocks(u64::MAX));
}

#[test]
fn a_saved_origin_is_checked_and_its_layout_is_registered() {
    file::assert_locked_layout(BOARD_CHUNK, BOARD_VERSION, file::layout::<BoardScalars>());
    let mut origin = ClockOrigin::power_on(NTSC, SLOW);
    assert!(origin.is_valid(NTSC) && !origin.is_valid(PAL));
    for (step, setting) in [FAST, SLOW, SLOW, FAST].into_iter().enumerate() {
        let at = clocks(5_000 * (step as u64 + 1));
        assert!(origin.change(NTSC, setting, [at; 2], clocks(0)).is_some());
        assert!(origin.is_valid(NTSC));
    }
    let (short, long) = (NTSC.system_clock(FAST), NTSC.system_clock(SLOW));
    let valid = |fields: [u64; 4]| {
        let mut origin = ClockOrigin::power_on(NTSC, SLOW);
        load(&fields, &mut origin);
        origin.is_valid(NTSC)
    };
    for tick in [2 * short, short + long, 2 * long] {
        assert!(valid([tick, 2, short, long]));
    }
    for fields in [
        // Between two reachable ticks, too early and too late.
        [short + 1, 1, short, short],
        [2 * short - (long - short), 2, short, short],
        [2 * long + (long - short), 2, short, short],
        // A clock of no length, or of another standard.
        [0, 0, 0, short],
        [0, 0, short, 0],
        [0, 0, short, PAL.system_clock(FAST)],
        // More clocks than the time can hold.
        [0, u64::MAX, short, short],
        [NTSC.horizon(), NTSC.horizon() / short, short, short],
    ] {
        assert!(!valid(fields), "{fields:?}");
    }
}

const CONFIG: Config = Config {
    master: 0,
    stopped_mac_reads: true,
    io_bus_wait: false,
    frt_access_clocks: [11; 4],
    standby_wake_clocks: [0; 8],
    isa: IsaHypotheses {
        reverse_mac_bus: false,
        macw_overflow_flag: false,
        untaken_slot: false,
    },
    load_source_stalls: false,
    early_mac: false,
    rte_id_stall: false,
    purge_resets_lru: false,
    purge_read: None,
    array_mirrors: false,
    prefetch: false,
    rte_overrun: false,
    no_branch_overrun: false,
    split_slot: false,
    squash_redirect_fetch: false,
    external_vectors: false,
    resample_vector: false,
    manual_reset: true,
    warm_restart_vectors: false,
    watchdog_pin: false,
    serial_link: true,
    external_break: false,
    odd_vectors: [64, 65, 66, 67, 68, 69, 70, 71],
    irl_samples: core::num::NonZeroU8::MIN,
    divide_floor: false,
    divide_partial: [0; 2],
};
const REGS: Registers = Registers {
    r: [0; 16],
    pc: 0,
    sr: 0,
    pr: 0,
    gbr: 0,
    vbr: 0,
    mach: 0,
    macl: 0,
};

const CODE: usize = 0x80;
const COUNT: usize = 0x200;
const LOW: usize = 0x204;
const HIGH: usize = 0x205;

/// Counts its rounds at `COUNT` and copies the free-running timer after it.
const PROGRAM: [u16; 14] = [
    0xE102, // mov #2, r1
    0x4118, // shll8 r1
    0xE2FE, // mov #-2, r2
    0x4218, // shll8 r2
    0x7212, // add #0x12, r2: the counter of the timer
    0xE300, // mov #0, r3
    0x6420, // mov.b @r2, r4: the high byte, which latches the low one
    0x8421, // mov.b @(1, r2), r0
    0x2132, // mov.l r3, @r1
    0x8014, // mov.b r0, @(4, r1)
    0x6043, // mov r4, r0
    0x7301, // add #1, r3
    0xAFF8, // bra to the seventh word
    0x8015, // mov.b r0, @(5, r1)
];

/// One access as the board saw it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Seen {
    master: u8,
    address: u32,
    data: u32,
    clock: LocalTime,
    grant: LocalTime,
    at: Time,
}

/// RAM for each processor on one bus that takes three clocks an access.
#[derive(Clone)]
struct Ram {
    bytes: [Vec<u8>; 2],
    free: LocalTime,
    seen: Vec<Seen>,
}

impl Board for Ram {
    fn access(&mut self, request: &Request) -> Option<Answer> {
        assert_eq!(request.at.domain, DomainId::Saturn);
        let grant = request.clock.max(self.free);
        self.free = grant.after(3);
        let len = request.size as usize;
        let start = request.address as usize & 0x3FF;
        let cells = &mut self.bytes[usize::from(request.master)][start..start + len];
        if request.kind.is_write() {
            cells.copy_from_slice(&request.data.to_be_bytes()[4 - len..]);
        }
        let data = cells
            .iter()
            .fold(0, |data, &byte| data << 8 | u32::from(byte));
        self.seen.push(Seen {
            master: request.master,
            address: request.address,
            data,
            clock: request.clock,
            grant,
            at: request.at,
        });
        Some(Answer {
            grant,
            end: self.free,
            data,
        })
    }

    fn reset(&mut self, _: u8, at: LocalTime) -> LocalTime {
        at.max(self.free)
    }
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

/// Read a value back from the saved bytes of `value`.
fn load<T: Pod, U: Pod>(value: &T, into: &mut U) {
    let mut bytes = Bytes(Vec::new());
    value.put(&mut bytes);
    into.get(&mut bytes.0.as_slice()).unwrap();
}

struct Pair {
    cpus: [Sh7604; 2],
    ram: Ram,
    clock: SystemClock,
    pins: [Pins; 2],
}

fn processor(master: u8) -> Sh7604 {
    let path = [1, master + 1, 0, 0];
    Sh7604::new(Config { master, ..CONFIG }, path, REGS)
}

impl Pair {
    fn new(time: SaturnTimebase, setting: SaturnClock) -> Self {
        let mut bytes = vec![0; 1024];
        bytes[..4].copy_from_slice(&0x80_u32.to_be_bytes());
        bytes[4..8].copy_from_slice(&0x400_u32.to_be_bytes());
        for (cell, word) in bytes[CODE..].chunks_exact_mut(2).zip(PROGRAM) {
            cell.copy_from_slice(&word.to_be_bytes());
        }
        Self {
            cpus: [processor(0), processor(1)],
            ram: Ram {
                bytes: [bytes.clone(), bytes],
                free: clocks(0),
                seen: Vec::new(),
            },
            clock: SystemClock::power_on(time, setting),
            pins: [Pins::IDLE; 2],
        }
    }

    /// Make a clock change now.
    fn change(&mut self, time: SaturnTimebase, setting: SaturnClock) -> Option<LocalTime> {
        self.clock.request(setting);
        self.clock.settle(time, self.reached(), true, clocks(0))
    }

    fn reached(&self) -> [LocalTime; 2] {
        [reached(&self.cpus[0]), reached(&self.cpus[1])]
    }

    /// One stop point of the processor that is behind; the first on a tie.
    fn step(&mut self) {
        let [first, second] = self.reached();
        self.step_one(usize::from(second < first), clocks(u64::MAX / 7));
    }

    fn step_one(&mut self, index: usize, until: LocalTime) {
        let origin = self.clock.origin();
        let pins = &self.pins[index];
        run(&mut self.cpus[index], &mut self.ram, origin, pins, until, 1);
    }

    /// The same machine, built again from saved bytes.
    fn restored(&self, time: SaturnTimebase) -> Self {
        let mut board = BoardScalars::power_on(SystemClock::power_on(time, SLOW));
        let saved = BoardScalars {
            nmi: self.pins[0].nmi,
            ..BoardScalars::power_on(self.clock)
        };
        load(&saved, &mut board);
        assert!(board.clock.is_valid(time));
        assert!(board.nmi.is_valid(time, board.clock.origin()));
        let cpus = [0, 1].map(|index: u8| {
            let old = &self.cpus[usize::from(index)];
            let mut image = Box::new(*old.state());
            old.save_scalars(&mut image);
            let mut cpu = processor(index);
            let mut read = Box::new(*cpu.state());
            load(&*image, &mut *read);
            Sh7604::validate(&read, old.config()).unwrap();
            cpu.load_scalars(&read);
            cpu.blocks_mut(|block| assert!(block.write(0, old.cache_data())));
            cpu
        });
        Self {
            cpus,
            ram: self.ram.clone(),
            clock: board.clock,
            pins: [
                Pins {
                    nmi: board.nmi,
                    ..Pins::IDLE
                },
                Pins::IDLE,
            ],
        }
    }

    fn same_as(&self, other: &Self) {
        assert_eq!(self.reached(), other.reached());
        assert_eq!(self.clock, other.clock);
        assert_eq!(self.pins, other.pins);
        assert_eq!(self.ram.seen, other.ram.seen);
        assert_eq!(self.ram.bytes, other.ram.bytes);
        for (cpu, peer) in self.cpus.iter().zip(&other.cpus) {
            assert_eq!(cpu.state().regs, peer.state().regs);
            assert_eq!(timer(cpu), timer(peer));
        }
    }
}

fn timer(cpu: &Sh7604) -> u16 {
    cpu.state().peripherals.frt_count_capture().0
}

const STEPS: usize = 6_000;

/// The pair after `STEPS`, and the edge of each change.
fn run_with_changes(
    time: SaturnTimebase,
    changes: &[(usize, SaturnClock)],
) -> (Pair, Vec<LocalTime>) {
    let mut pair = Pair::new(time, SLOW);
    let mut edges = Vec::new();
    for step in 0..STEPS {
        for &(at, setting) in changes {
            if at == step {
                edges.push(pair.change(time, setting).unwrap());
            }
        }
        pair.step();
    }
    (pair, edges)
}

#[test]
fn a_clock_change_adds_and_loses_no_clock() {
    for time in [NTSC, PAL] {
        let (plain, _) = run_with_changes(time, &[]);
        let (changed, edges) =
            run_with_changes(time, &[(1_001, FAST), (3_333, SLOW), (4_000, FAST)]);
        // In clocks nothing differs: accesses, waits, timers and results.
        assert_eq!(plain.reached(), changed.reached());
        assert_eq!(plain.ram.bytes, changed.ram.bytes);
        assert_eq!(plain.ram.seen.len(), changed.ram.seen.len());
        for (a, b) in plain.ram.seen.iter().zip(&changed.ram.seen) {
            assert_eq!((a.grant, a.data, a.address), (b.grant, b.data, b.address));
        }
        // The timers ran, and the program saw them.
        for (cpu, peer) in plain.cpus.iter().zip(&changed.cpus) {
            assert!(timer(cpu) > 100);
            assert_eq!(timer(cpu), timer(peer));
        }
        for ram in &changed.ram.bytes {
            let rounds = u32::from_be_bytes(ram[COUNT..COUNT + 4].try_into().unwrap());
            assert!(rounds > 100);
            assert!(ram[LOW] != 0 || ram[HIGH] != 0);
        }
        // The tick of each access is the sum of the clocks before it, each at
        // the length in force.
        for access in &changed.ram.seen {
            let n = access.clock.clocks();
            let mut expected = n * time.system_clock(SLOW);
            let gain = time.system_clock(SLOW) - time.system_clock(FAST);
            let fast = |from: LocalTime, to: u64| n.min(to).saturating_sub(from.clocks());
            expected -= gain * fast(edges[0], edges[1].clocks());
            expected -= gain * fast(edges[2], u64::MAX);
            assert_eq!(access.at.edge, expected);
        }
        // On the board the changed run is earlier, and time never goes back
        // for one processor.
        assert!(changed.ram.seen.last().unwrap().at.edge < plain.ram.seen.last().unwrap().at.edge);
        for master in [0, 1] {
            let own = changed.ram.seen.iter().filter(|s| s.master == master);
            assert!(own.map(|s| s.at.edge).is_sorted());
        }
    }
}

#[test]
fn both_processors_take_the_new_clock_at_the_same_edge() {
    let mut pair = Pair::new(NTSC, SLOW);
    for _ in 0..1_000 {
        pair.step();
    }
    let [first, second] = pair.reached();
    let edge = pair.change(NTSC, FAST).unwrap();
    assert_eq!(edge, first.max(second));
    // No request so far lies beyond the edge.
    assert!(pair.ram.seen.iter().all(|access| access.clock < edge));
    let seen = pair.ram.seen.len();
    for _ in 0..1_000 {
        pair.step();
    }
    let (slow, fast) = (NTSC.system_clock(SLOW), NTSC.system_clock(FAST));
    let start = edge.clocks() * slow;
    for master in [0, 1] {
        let mut after = 0;
        for access in &pair.ram.seen[seen..] {
            if access.master == master && access.clock >= edge {
                after += 1;
                let since = access.clock.clocks() - edge.clocks();
                assert_eq!(access.at.edge, start + since * fast);
            }
        }
        assert!(after > 50);
    }
}

#[test]
fn a_state_cut_around_a_change_goes_on_the_same() {
    const CHANGE: usize = 2_500;
    let (whole, _) = run_with_changes(NTSC, &[(CHANGE, FAST)]);
    // Just before the change, right after it before any step, and later.
    for (cut, changed) in [
        (CHANGE - 1, false),
        (CHANGE, false),
        (CHANGE, true),
        (CHANGE + 1, true),
        (CHANGE + 2, true),
    ] {
        let mut pair = Pair::new(NTSC, SLOW);
        for step in 0..STEPS {
            if step == cut && !changed {
                pair = pair.restored(NTSC);
            }
            if step == CHANGE {
                assert!(pair.change(NTSC, FAST).is_some());
            }
            if step == cut && changed {
                pair = pair.restored(NTSC);
            }
            pair.step();
        }
        pair.same_as(&whole);
    }
}

#[test]
fn an_interrupt_of_another_clock_is_taken_after_its_instant() {
    // The handler of level 15 counts at `COUNT` in place of the program.
    let mut pair = Pair::new(NTSC, FAST);
    let ram = &mut pair.ram.bytes[0];
    ram[4 * 71..4 * 71 + 4].copy_from_slice(&0x180_u32.to_be_bytes());
    ram[0x180..0x184].copy_from_slice(&[0xAF, 0xFE, 0x00, 0x09]); // bra self; nop
    // mov #0, r0; ldc r0, sr; bra self; nop: open the mask and wait.
    ram[CODE..CODE + 8].copy_from_slice(&[0xE0, 0x00, 0x40, 0x0E, 0xAF, 0xFE, 0x00, 0x09]);
    let at = Time::saturn(NTSC.sound_sample() + 1);
    let since = pair.clock.origin().clock_at(at);
    let irl = Line {
        level: 0,
        since,
        edge_id: 1,
    };
    let [cpu, _] = &mut pair.cpus;
    let origin = *pair.clock.origin();
    // Up to the edge the pin is idle.
    run(cpu, &mut pair.ram, &origin, &Pins::IDLE, since, u32::MAX);
    assert_eq!(cpu.last_interrupt(), None);
    let pins = Pins { irl, ..Pins::IDLE };
    run(
        cpu,
        &mut pair.ram,
        &origin,
        &pins,
        since.after(200),
        u32::MAX,
    );
    let taken = LocalTime::from_units(cpu.last_interrupt().unwrap());
    assert!(taken >= since && taken <= since.after(60));
    assert!(origin.time_of(taken).edge >= at.edge);
    assert!((0x180..0x188).contains(&cpu.state().regs.pc));
}

#[test]
fn a_second_change_waits_for_both_processors_and_is_then_made() {
    // The first processor is far ahead, as after one long access.
    let mut pair = Pair::new(NTSC, SLOW);
    for _ in 0..500 {
        pair.step_one(0, clocks(u64::MAX / 7));
    }
    let first = pair.change(NTSC, FAST).unwrap();
    assert_eq!(first, pair.reached()[0]);
    let short = *pair.clock.origin();
    // It is taken at once, and nothing refuses it.
    assert_eq!(pair.change(NTSC, SLOW), None);
    assert!(pair.clock.is_waiting() && pair.clock.is_valid(NTSC));
    assert_eq!(*pair.clock.origin(), short);
    // A state cut while it waits goes on the same.
    let mut cut = pair.restored(NTSC);
    let settle = |pair: &mut Pair| loop {
        let before = pair.reached();
        if let Some(edge) = pair.clock.settle(NTSC, before, true, clocks(0)) {
            return edge;
        }
        assert!(before[1] < first);
        pair.step();
    };
    let second = settle(&mut pair);
    assert_eq!(settle(&mut cut), second);
    assert!(!pair.clock.is_waiting());
    // Made at the first step at which both had passed the edge before.
    let [ahead, behind] = pair.reached();
    assert!(behind >= first);
    assert_eq!(second, ahead.max(behind));
    for _ in 0..500 {
        pair.step();
        cut.step();
    }
    cut.same_as(&pair);
    for master in [0, 1] {
        let own = pair.ram.seen.iter().filter(|seen| seen.master == master);
        assert!(own.map(|seen| seen.at.edge).is_sorted());
    }
}

#[test]
fn a_slave_that_is_off_holds_no_change_up() {
    let mut clock = SystemClock::power_on(NTSC, SLOW);
    // It stopped at clock 40 and the master goes on.
    for (master, setting) in [(1_000, FAST), (2_000, SLOW), (3_000, FAST)] {
        clock.request(setting);
        let edge = clock.settle(NTSC, [clocks(master), clocks(40)], false, clocks(0));
        assert_eq!(edge, Some(clocks(master)));
    }
    // What it asked for ahead of the master still lies before the edge.
    clock.request(SLOW);
    let edge = clock.settle(NTSC, [clocks(4_000), clocks(4_020)], false, clocks(0));
    assert_eq!(edge, Some(clocks(4_020)));
    clock.request(FAST);
    let reached = [clocks(4_019), clocks(4_020)];
    assert_eq!(clock.settle(NTSC, reached, false, clocks(0)), None);
}

const NMI_COUNT: usize = 0x208;
/// Counts at `NMI_COUNT` with registers that `PROGRAM` leaves alone.
const NMI_HANDLER: [u16; 7] = [
    0xE502, // mov #2, r5
    0x4518, // shll8 r5
    0x5652, // mov.l @(8, r5), r6
    0x7601, // add #1, r6
    0x1562, // mov.l r6, @(8, r5)
    0x002B, // rte
    0x0009, // nop
];

/// A pair whose master runs alone and counts its NMIs.
fn nmi_rig() -> Pair {
    let mut pair = Pair::new(NTSC, FAST);
    let ram = &mut pair.ram.bytes[0];
    ram[4 * 11..4 * 11 + 4].copy_from_slice(&0x180_u32.to_be_bytes());
    for (cell, word) in ram[0x180..].chunks_exact_mut(2).zip(NMI_HANDLER) {
        cell.copy_from_slice(&word.to_be_bytes());
    }
    pair
}

impl Pair {
    fn nmi_count(&self) -> u32 {
        let cell = &self.ram.bytes[0][NMI_COUNT..NMI_COUNT + 4];
        u32::from_be_bytes(cell.try_into().unwrap())
    }

    fn drive(&mut self, high: bool, at: LocalTime) {
        drive_nmi(&mut self.cpus[0], &mut self.pins[0], high, at);
    }

    fn master_until(&mut self, until: LocalTime) {
        while reached(&self.cpus[0]) < until {
            self.step_one(0, until);
        }
    }
}

#[test]
fn the_shortest_nmi_pulse_is_taken_exactly_once() {
    // Every phase of the loop, which is shorter than this.
    for fall in 1_000..1_100 {
        let mut pair = nmi_rig();
        pair.master_until(clocks(fall));
        pair.drive(false, clocks(fall));
        let rise = pair.pins[0].nmi.release_at().unwrap();
        // The shortest low time that the manual of the processor allows.
        assert_eq!(rise, clocks(fall + 3));
        pair.master_until(rise);
        pair.drive(true, rise);
        assert_eq!(pair.pins[0].nmi.release_at(), None);
        pair.master_until(clocks(3_000));
        assert_eq!(pair.nmi_count(), 1, "fall at clock {fall}");
        // One more pulse is one more NMI.
        pair.drive(false, clocks(3_000));
        pair.drive(true, clocks(3_003));
        pair.master_until(clocks(4_000));
        assert_eq!(pair.nmi_count(), 2);
    }
}

fn select_rising_nmi(cpu: &mut Sh7604) {
    let now = cpu.state().now;
    cpu.io_effect(
        top_sh7604::ProcessorRequest {
            addr: 0xffff_fee0,
            kind: top_bus::CycleKind::IoWrite,
            size: top_bus::Size::Word,
            data: 0x100,
            ..top_sh7604::ProcessorRequest::default()
        },
        0,
        now,
        now,
    );
    assert!(cpu.nmi_rising());
}

#[test]
fn nmi_receiver_counts_only_the_transition_selected_by_icr() {
    let mut pair = nmi_rig();
    pair.master_until(clocks(1_000));
    select_rising_nmi(&mut pair.cpus[0]);
    pair.drive(false, clocks(1_000));
    pair.master_until(clocks(1_100));
    assert_eq!(pair.cpus[0].state().nmi_seen(), 0);
    assert_eq!(pair.nmi_count(), 0);
    pair.drive(true, clocks(1_100));
    pair.drive(true, clocks(1_101));
    assert_eq!(pair.pins[0].nmi.edge_id(), 1);
    assert_eq!(pair.cpus[0].state().nmi_seen(), 1);
    pair.master_until(clocks(2_000));
    assert_eq!(pair.nmi_count(), 1);
}

#[test]
fn a_saved_pulse_can_count_both_edges_when_icr_changes() {
    let mut pair = nmi_rig();
    pair.drive(false, clocks(0));
    select_rising_nmi(&mut pair.cpus[0]);
    pair.drive(true, clocks(3));
    let pair = pair.restored(NTSC);
    assert_eq!(pair.pins[0].nmi.edge_id(), 2);
    assert_eq!(pair.cpus[0].state().nmi_seen(), 2);
}

#[test]
fn a_pulse_right_after_power_on_is_seen() {
    let mut pair = nmi_rig();
    pair.drive(false, clocks(0));
    pair.drive(true, clocks(3));
    pair.master_until(clocks(1_000));
    assert_eq!(pair.nmi_count(), 1);
}

#[test]
fn a_state_cut_inside_an_nmi_pulse_gives_one_nmi() {
    const FALL: LocalTime = clocks(1_000);
    const RISE: LocalTime = clocks(1_120);
    // A long pulse, so that the processor takes the NMI before the rise. The
    // state is cut `cut` steps after the fall.
    let go = |cut: Option<usize>| {
        let mut pair = nmi_rig();
        pair.master_until(FALL);
        pair.drive(false, FALL);
        let mut taken = None;
        let mut step = 0;
        while reached(&pair.cpus[0]) < RISE {
            if cut == Some(step) {
                taken = Some(pair.cpus[0].last_interrupt().is_some());
                pair = pair.restored(NTSC);
            }
            pair.step_one(0, RISE);
            step += 1;
        }
        pair.drive(true, RISE);
        if cut == Some(step) {
            pair = pair.restored(NTSC);
        }
        pair.master_until(clocks(2_000));
        (pair, taken, step)
    };
    let (whole, _, steps) = go(None);
    assert_eq!(whole.nmi_count(), 1);
    let mut before = 0;
    let mut after = 0;
    for cut in 0..=steps {
        let (pair, taken, _) = go(Some(cut));
        pair.same_as(&whole);
        match taken {
            Some(false) => before += 1,
            Some(true) => after += 1,
            None => {}
        }
    }
    // Cuts before the NMI was taken, and between that and the rise.
    assert!(before > 0 && after > 0);
}

#[test]
fn a_second_pulse_before_the_first_is_taken_adds_nothing() {
    // The processor is inside one long access during both pulses.
    let mut pair = nmi_rig();
    pair.master_until(clocks(1_000));
    for (high, at) in [(false, 0), (true, 3), (false, 6), (true, 9)] {
        pair.drive(high, clocks(1_000 + at));
        pair = pair.restored(NTSC);
    }
    pair.master_until(clocks(2_000));
    assert_eq!(pair.nmi_count(), 1);
}
