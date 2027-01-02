// SPDX-License-Identifier: MPL-2.0
//! The wait skip against the phase loop.
//!
//! One core skips wait loops, the other runs every step with all fast paths
//! off. Both stop at the same places, and their state, cache and memory must
//! be equal there. The number of bus cycles tells whether anything was
//! skipped, so each program also says if it is a loop that must be refused.
use super::*;
use top_bus::{Hold, Size, Stop};

/// The phase counters have no form for a skipped pass.
const AVAILABLE: bool = !cfg!(feature = "phase-measurement");
/// The cache-through alias.
const THROUGH: u32 = 0x2000_0000;
/// The bus repeats its memory from here on.
const MIRROR: u32 = 1024;
const LITERAL: u32 = 240;
const HANDLER: u32 = 320;
/// What the handler sets and the program clears after the wait.
const FLAG: u32 = 512;
/// Nonzero from `Board::change` on, without any stop of the board.
const PORT: u32 = 576;
const TABLE: u32 = 640;
const CELL: u32 = 768;

/// A bus that answers for its memory and for a port that follows the time.
#[derive(Clone)]
struct Board {
    ram: Ram,
    change: u64,
    until: u64,
    free: u64,
}
impl Board {
    fn port(&mut self, r: &ProcessorRequest) {
        if r.addr & 0x3fc == PORT {
            let value = u32::from(r.request.edge >= self.change) * 0x8080_8080;
            self.ram.bytes[PORT as usize..][..4].copy_from_slice(&value.to_be_bytes());
        }
        self.free = r.request.edge + 14;
    }
}
impl Bus<ProcessorTime> for Board {
    fn until(&self) -> u64 {
        self.until
    }
    fn charge(&mut self, n: u16) -> u32 {
        u32::from(n)
    }
    fn abandon(&mut self, master: u8, at: u64) -> u64 {
        self.ram.abandon(master, at)
    }
    fn dismiss(&mut self, _: u8, _: u64) {}
    fn granted(&self, master: u8, seq: u32) -> bool {
        self.ram.granted(master, seq)
    }
    fn cycle(&mut self, r: &ProcessorRequest) -> Access {
        self.port(r);
        self.ram.cycle(r)
    }
    fn finish(&mut self, master: u8, seq: u32) -> Finish {
        self.ram.finish(master, seq)
    }
    fn holds_until(&self, at: u64, addr: u32, _: Size, hold: Hold) -> u64 {
        match addr {
            _ if at < self.free => 0,
            MIRROR.. => 0,
            _ if addr & !3 != PORT => u64::MAX,
            _ if hold == Hold::Read && at < self.change => self.change,
            _ => 0,
        }
    }
}

/// A wait loop, and whether the skip has to take it.
struct Case {
    name: &'static str,
    body: &'static [u16],
    /// The closing branch without its displacement, and its slot.
    close: u16,
    slot: Option<u16>,
    /// What R13 points to, and what it holds first.
    cell: (u32, u32),
    /// What R11 points to.
    polled: u32,
    skips: bool,
}
const CASE: Case = Case {
    name: "a long counter and a cached flag",
    // MOV.L @R13,R1 / ADD #1,R1 / MOV.L R1,@R13 / MOV.L literal,R3 /
    // MOV.L @R3,R0 / TST R0,R0 / BT
    body: &[0x61d2, 0x7101, 0x2d12, 0xd300, 0x6032, 0x2008],
    close: 0x8900,
    slot: None,
    cell: (CELL, 0),
    polled: THROUGH | PORT,
    skips: true,
};
const TAKEN: &[Case] = &[
    CASE,
    Case {
        name: "a long counter that wraps",
        cell: (CELL, 0xffff_ffe8),
        ..CASE
    },
    Case {
        name: "a word counter that wraps",
        body: &[0x61d1, 0x7101, 0x2d11, 0xd300, 0x6032, 0x2008],
        cell: (CELL + 2, 0x7ff0_fff0),
        ..CASE
    },
    Case {
        name: "a byte counter that wraps, down by three",
        body: &[0x61d0, 0x71fd, 0x2d10, 0xd300, 0x6032, 0x2008],
        cell: (CELL + 1, 0x1234_5678),
        ..CASE
    },
    Case {
        name: "a counter copied before the store",
        // MOV.L @R13,R1 / MOV R1,R2 / ADD #2,R2 / MOV.L R2,@R13
        body: &[0x61d2, 0x6213, 0x7202, 0x2d22, 0xd300, 0x6032, 0x2008],
        ..CASE
    },
    Case {
        name: "a counter and a port",
        body: &[0x61d2, 0x7101, 0x2d12, 0x60b2, 0x2008],
        ..CASE
    },
    Case {
        name: "a port alone",
        body: &[0x60b2, 0x2008],
        ..CASE
    },
    Case {
        name: "a byte of a port, masked",
        // MOV.B @R11,R0 / TST #128,R0
        body: &[0x60b0, 0xc880],
        ..CASE
    },
    Case {
        name: "a port and the false branch",
        // MOV.L @R11,R0 / CMP/PZ R0 on a value with bit 31 / MOVT / TST
        body: &[0x60b2, 0x4011, 0x0229, 0x2228],
        close: 0x8b00,
        ..CASE
    },
    Case {
        name: "a counter stored in the slot of the branch",
        body: &[0x61d2, 0x7101, 0x60b2, 0x2008],
        close: 0x8d00,
        slot: Some(0x2d12),
        ..CASE
    },
];
const REFUSED: &[Case] = &[
    Case {
        name: "the counter reaches the branch",
        // TST R1,R1 / BF
        body: &[0x61d2, 0x7101, 0x2d12, 0x2118],
        close: 0x8b00,
        cell: (CELL, 0xffff_ff00),
        skips: false,
        ..CASE
    },
    Case {
        name: "the counter overlaps the polled byte",
        // MOV.B @(2,R13),R0 / TST #1,R0
        body: &[0x61d2, 0x7101, 0x2d12, 0x84d2, 0xc801],
        cell: (CELL, 0xff00),
        skips: false,
        ..CASE
    },
    Case {
        name: "the polled long is the counter around the cache",
        // MOV.L @R11,R0 / TST #128,R0
        body: &[0x61d2, 0x7101, 0x2d12, 0x60b2, 0xc880],
        polled: THROUGH | CELL,
        skips: false,
        ..CASE
    },
    Case {
        name: "the polled long is a mirror of the counter",
        body: &[0x61d2, 0x7101, 0x2d12, 0x60b2, 0xc880],
        polled: THROUGH | MIRROR | CELL,
        skips: false,
        ..CASE
    },
    Case {
        name: "the counter is not cached",
        cell: (THROUGH | CELL, 0),
        skips: false,
        ..CASE
    },
    Case {
        name: "the counter is a port",
        cell: (PORT, 0),
        skips: false,
        ..CASE
    },
    Case {
        name: "a register counts too",
        body: &[0x61d2, 0x7101, 0x2d12, 0x7201, 0x60b2, 0x2008],
        skips: false,
        ..CASE
    },
    Case {
        name: "a register counts down to the exit",
        // ADD #1,R2 / MOV.L R2,@R13 / DT R4 / BF
        body: &[0x2d22, 0x4410],
        close: 0x8b00,
        skips: false,
        ..CASE
    },
    Case {
        name: "two stores",
        body: &[0x61d2, 0x7101, 0x2d12, 0x2d12, 0x60b2, 0x2008],
        skips: false,
        ..CASE
    },
    Case {
        name: "the counter is an address",
        // MOV.L @R1,R0 before the store; bits above the RAM wrap around
        body: &[0x61d2, 0x7104, 0x6012, 0x2d12, 0x60b2, 0x2008],
        cell: (CELL, 0x380),
        skips: false,
        ..CASE
    },
    Case {
        name: "a push puts the counter where the pass reads it",
        // MOV.L @R13,R2 / ADD #1,R2 / MOV R13,R1 / ADD #4,R1 /
        // MOV.L R2,@-R1 / MOV.L @R1,R0 / TST #128,R0
        body: &[0x62d2, 0x7201, 0x61d3, 0x7104, 0x2126, 0x6012, 0xc880],
        skips: false,
        ..CASE
    },
];

/// The program of a case, `lead` words into the memory of the board:
/// LDC R14,SR, the wait, MOV.L R8,@R10 to clear the flag, and back.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
fn build(case: &Case, prelude: &[u16], lead: usize) -> (Sh7604, Board) {
    let mut words = vec![0x0009; lead];
    words.push(0x4e0e);
    words.extend(prelude);
    let head = words.len();
    for &word in case.body {
        let pc = 128 + 2 * words.len() as u32;
        words.push(if word == 0xd300 {
            word | ((LITERAL - ((pc + 4) & !3)) / 4) as u16
        } else {
            word
        });
    }
    let back = |at: usize| (head as i32 - at as i32 - 2) as u32;
    words.push(case.close | (back(words.len()) & 255) as u16);
    words.extend(case.slot);
    words.push(0x2a82);
    words.push(0xa000 | (back(words.len()) & 0xfff) as u16);
    words.push(0x0009);
    assert!(128 + 2 * words.len() <= LITERAL as usize);
    let mut ram = Ram::program(&words, false);
    let mut put = |at: u32, value: u32| {
        ram.bytes[(at & 0x3fc) as usize..][..4].copy_from_slice(&value.to_be_bytes());
    };
    put(LITERAL, FLAG);
    for vector in 64..73 {
        put(4 * vector, HANDLER);
    }
    // MOV.L R9,@R10 / MOV.B R8,@R7 (TIER) / RTE / NOP
    put(HANDLER, 0x2a92_2780);
    put(HANDLER + 4, 0x002b_0009);
    put(case.cell.0, case.cell.1);
    let mut cpu = chip(true);
    let mut s = *cpu.state();
    s.regs.r = [
        0,
        0,
        0,
        FLAG,
        400,
        0,
        0,
        0xffff_fe10,
        0,
        1,
        FLAG,
        case.polled,
        0,
        case.cell.0,
        0,
        1024,
    ];
    cpu.load_scalars(&s);
    let board = Board {
        ram,
        change: u64::MAX,
        until: u64::MAX,
        free: 0,
    };
    (cpu, board)
}

/// Both cores at the same place.
struct Pair {
    cpu: Sh7604,
    bus: Board,
    exact: Sh7604,
    peer: Board,
}
impl Pair {
    fn new(start: &Sh7604, bus: &Board) -> Self {
        let mut cpu = copy_chip(start);
        cpu.set_wait_skip(true);
        Self {
            cpu,
            bus: bus.clone(),
            exact: general_copy(start, None),
            peer: bus.clone(),
        }
    }
    /// Save both and load them again.
    fn reload(&mut self) {
        self.cpu = copy_chip(&self.cpu);
        self.cpu.set_wait_skip(true);
        self.exact = general_copy(&self.exact, None);
    }
    fn change(&mut self, at: u64) {
        self.bus.change = at;
        self.peer.change = at;
    }
    fn deadline(&mut self, at: u64) {
        self.bus.until = at;
        self.peer.until = at;
    }
    fn run(&mut self, inputs: &Inputs, limit: Limit, place: &dyn Fn() -> String) -> Stop {
        let before = (self.cpu.retired(), self.exact.retired());
        let stop = self.cpu.run(&mut self.bus, inputs, limit);
        let want = self.exact.run(&mut self.peer, inputs, limit);
        let (cpu, exact) = (&self.cpu, &self.exact);
        assert_eq!(stop, want, "{}", place());
        assert_eq!(cpu.now(), exact.now(), "{}", place());
        assert_eq!(cpu.state().regs, exact.state().regs, "{}", place());
        assert_eq!(hash(cpu), hash(exact), "{}", place());
        assert_eq!(cpu.cache_data(), exact.cache_data(), "{}", place());
        assert_eq!(
            cpu.retired() - before.0,
            exact.retired() - before.1,
            "{}",
            place()
        );
        assert_eq!(self.bus.ram.bytes, self.peer.ram.bytes, "{}", place());
        assert_eq!(self.bus.ram.pending, self.peer.ram.pending, "{}", place());
        assert_eq!(self.bus.free, self.peer.free, "{}", place());
        stop
    }
    /// Let the on-chip DMAC of both use the bus, as a board does.
    fn transfer(&mut self, from: u64, until: u64) {
        self.cpu.run_dma_at(&mut self.bus, 2, to(until), from);
        self.exact.run_dma_at(&mut self.peer, 2, to(until), from);
    }
    fn skipped(&self) -> usize {
        self.peer.ram.cycles - self.bus.ram.cycles
    }
}
fn to(until: u64) -> Limit {
    Limit {
        until,
        steps: u32::MAX,
    }
}
fn irl(level: u8, since: u64, edge_id: u64) -> Inputs {
    Inputs {
        irl: top_bus::Received {
            level,
            since,
            edge_id,
        },
        ..INPUTS
    }
}

#[test]
fn it_is_off_until_a_board_turns_it_on() {
    let (start, bus) = build(&CASE, &[], 0);
    assert!(!start.wait_skip());
    let mut pair = Pair::new(&start, &bus);
    pair.cpu.set_wait_skip(false);
    pair.run(&INPUTS, to(70_000), &String::new);
    assert_eq!(pair.skipped(), 0);
    // Accurate mode has no fast paths, and the switch alone does nothing.
    pair.cpu.set_wait_skip(true);
    pair.cpu.set_fast_paths(false);
    pair.run(&INPUTS, to(140_000), &String::new);
    assert_eq!(pair.skipped(), 0);
    pair.cpu.set_fast_paths(true);
    pair.run(&INPUTS, to(210_000), &String::new);
    assert_eq!(pair.skipped() != 0, AVAILABLE);
}

#[test]
fn a_bus_that_does_not_answer_gets_every_pass() {
    let (start, bus) = build(&CASE, &[], 0);
    let mut pair = Pair::new(&start, &bus);
    let (mut ram, mut peer) = (bus.ram.clone(), bus.ram);
    let stop = pair.cpu.run(&mut ram, &INPUTS, to(70_000));
    assert_eq!(pair.exact.run(&mut peer, &INPUTS, to(70_000)), stop);
    assert_eq!(hash(&pair.cpu), hash(&pair.exact));
    assert_eq!(ram.cycles, peer.cycles);
}

#[test]
fn each_loop_is_skipped_or_refused_as_it_must() {
    for case in TAKEN.iter().chain(REFUSED) {
        for lead in 0..2 {
            for defer in [false, true] {
                let (start, mut bus) = build(case, &[], lead);
                bus.ram.defer = defer;
                let mut pair = Pair::new(&start, &bus);
                let place = || format!("{} lead {lead} defer {defer}", case.name);
                pair.run(&INPUTS, to(70_000), &place);
                assert!(pair.peer.ram.cycles > 300, "{}", place());
                // The phase loop ends a deferred store in a slot.
                let skips = case.skips && !(defer && case.slot.is_some());
                let skipped = pair.skipped() * 10 > pair.peer.ram.cycles * 9;
                assert_eq!(skipped, skips && AVAILABLE, "{}", place());
                if !skips {
                    assert_eq!(pair.skipped(), 0, "{}", place());
                }
            }
        }
    }
}

/// A cut, an interrupt and a change of the port at each tick of two passes.
/// Each cut is also a saved state, and the wait goes on from it.
#[test]
fn each_tick_of_a_pass_can_end_the_wait() {
    for case in TAKEN {
        let (start, bus) = build(case, &[], 1);
        let mut warm = Pair::new(&start, &bus);
        warm.run(&INPUTS, to(7_000), &String::new);
        let from = warm.cpu.now() + 7_000;
        for tick in from..from + 300 {
            for what in 0..3 {
                let mut pair = Pair::new(&warm.cpu, &warm.bus);
                let place = || format!("{} tick {tick} what {what}", case.name);
                let mut inputs = INPUTS;
                match what {
                    0 => {
                        pair.run(&INPUTS, to(tick), &place);
                        pair.reload();
                    }
                    1 => inputs = irl(6, tick, 1),
                    _ => pair.change(tick),
                }
                pair.run(&inputs, to(from + 3_000), &place);
                // A storm of interrupts puts the loop to rest for a while.
                pair.run(&INPUTS, to(from + 14_000), &place);
                assert_eq!(pair.skipped() != 0, AVAILABLE, "{}", place());
            }
        }
    }
}

#[test]
fn a_step_budget_ends_at_the_same_step() {
    let (start, bus) = build(&CASE, &[], 0);
    let mut warm = Pair::new(&start, &bus);
    warm.run(&INPUTS, to(7_000), &String::new);
    for steps in 1..400 {
        let mut pair = Pair::new(&warm.cpu, &warm.bus);
        let place = || format!("{steps} steps");
        for _ in 0..3 {
            let limit = Limit {
                until: u64::MAX,
                steps,
            };
            pair.run(&INPUTS, limit, &place);
        }
    }
}

#[test]
fn a_miss_on_the_counter_is_refused() {
    let (start, bus) = build(&CASE, &[], 0);
    let mut warm = Pair::new(&start, &bus);
    warm.run(&INPUTS, to(7_000), &String::new);
    // Take the line out and let no operand bring it back.
    let mut s = *warm.cpu.state();
    warm.cpu.save_scalars(&mut s);
    s.cache.purge(CELL, false);
    s.cache.ccr |= 4;
    warm.cpu.load_scalars(&s);
    let mut pair = Pair::new(&warm.cpu, &warm.bus);
    pair.bus.ram.cycles = 0;
    pair.peer.ram.cycles = 0;
    pair.run(&INPUTS, to(70_000), &String::new);
    assert!(pair.peer.ram.cycles > 300);
    assert_eq!(pair.skipped(), 0);
}

/// The overflow of the free-running timer comes from inside the chip.
#[test]
fn an_on_chip_timer_ends_the_wait() {
    // IPRB and VCRD by word, TIER by byte, from a table of pairs.
    let prelude = [
        0x6546, 0x6646, 0x2561, 0x6546, 0x6646, 0x2561, 0x6546, 0x6646, 0x2560,
    ];
    for case in TAKEN {
        let (mut start, mut bus) = build(case, &prelude, 0);
        let mut s = *start.state();
        s.regs.r[4] = TABLE;
        start.load_scalars(&s);
        let table = [
            0xffff_fe60_u32,
            0x0800,
            0xffff_fe68,
            0x4800,
            0xffff_fe10,
            0x02,
        ];
        for (i, value) in table.iter().enumerate() {
            bus.ram.bytes[TABLE as usize + 4 * i..][..4].copy_from_slice(&value.to_be_bytes());
        }
        let mut pair = Pair::new(&start, &bus);
        let place = || case.name.to_string();
        let end = 65_536 * 8 * 7;
        pair.run(&INPUTS, to(end - 20_000), &place);
        assert_eq!(pair.cpu.last_interrupt(), None, "{}", place());
        pair.run(&INPUTS, to(end + 20_000), &place);
        assert!(pair.cpu.last_interrupt().is_some(), "{}", place());
        assert_eq!(pair.skipped() != 0, AVAILABLE, "{}", place());
    }
}

/// The on-chip DMAC writes the polled long while the bus promises it.
#[test]
fn an_on_chip_transfer_is_not_skipped() {
    let prelude = [
        0x6546, 0x6646, 0x2562, 0x6546, 0x6646, 0x2562, 0x6546, 0x6646, 0x2562, 0x6546, 0x6646,
        0x2562, 0x6546, 0x6646, 0x2562,
    ];
    let case = Case {
        body: &[0x61d2, 0x7101, 0x2d12, 0x60b2, 0x2008],
        polled: THROUGH | FLAG,
        ..CASE
    };
    let (mut start, mut bus) = build(&case, &prelude, 0);
    let mut s = *start.state();
    s.regs.r[4] = TABLE;
    start.load_scalars(&s);
    // 64 longs from one address to increasing ones, auto request.
    let table = [
        0xffff_ff80_u32,
        LITERAL,
        0xffff_ff84,
        FLAG,
        0xffff_ff88,
        64,
        0xffff_ff8c,
        0x4a01,
        0xffff_ffb0,
        1,
    ];
    for (i, value) in table.iter().enumerate() {
        bus.ram.bytes[TABLE as usize + 4 * i..][..4].copy_from_slice(&value.to_be_bytes());
    }
    let mut pair = Pair::new(&start, &bus);
    // The board has not served the transfer yet, so each pass has to run.
    pair.run(&INPUTS, to(20_000), &String::new);
    assert!(pair.exact.dma_due(0, 20_000));
    assert_eq!(pair.skipped(), 0);
    for cut in 1..400 {
        let from = 20_000 + (cut - 1) * 97;
        pair.transfer(from, from + 97);
        pair.run(&INPUTS, to(from + 97), &|| format!("cut {cut}"));
    }
    // The program clears the first long again, and only that one.
    assert_eq!(pair.peer.ram.bytes[FLAG as usize + 6], 2);
    assert!(!pair.exact.dma_due(0, u64::MAX));
    pair.run(&INPUTS, to(200_000), &String::new);
    assert_eq!(pair.skipped() != 0, AVAILABLE);
}

/// Random cuts, budgets, pins, port edges and reloads over every loop.
#[test]
fn random_waits_match_the_phase_loop() {
    let mut x = 0x5eed_0007;
    for round in 0..8 {
        for case in TAKEN.iter().chain(REFUSED) {
            let (start, mut bus) = build(case, &[], round & 1);
            bus.ram.defer = round & 2 != 0;
            let mut pair = Pair::new(&start, &bus);
            let mut inputs = INPUTS;
            for cut in 0..120 {
                let now = pair.cpu.now();
                let mut ahead = |range: u32| now + u64::from(lcg(&mut x) % range);
                if pair.bus.change <= now || cut % 16 == 0 {
                    pair.change(ahead(20_000));
                }
                pair.deadline(if cut % 5 == 0 { ahead(5_000) } else { u64::MAX });
                let since = ahead(4_000);
                let until = ahead(9_000);
                let r = lcg(&mut x);
                if r.is_multiple_of(8) {
                    pair.reload();
                }
                let level = if r & 0x30 == 0 {
                    (r >> 8 & 15) as u8
                } else {
                    15
                };
                if level != inputs.irl.level {
                    inputs = irl(level, since, cut);
                }
                let steps = if r & 0xc0 == 0 {
                    r >> 12 & 1023
                } else {
                    u32::MAX
                };
                let limit = Limit { until, steps };
                pair.run(&inputs, limit, &|| {
                    format!("{} round {round} cut {cut} {limit:?}", case.name)
                });
            }
            assert_eq!(
                pair.skipped() != 0,
                case.skips && !(bus.ram.defer && case.slot.is_some()) && AVAILABLE,
                "{} round {round}",
                case.name
            );
        }
    }
}

/// The cipher of a board covers the words that the walk reads.
#[test]
fn a_wait_behind_a_fetch_mask_matches() {
    let (start, mut bus) = build(
        &Case {
            body: &[0x61d2, 0x7101, 0x2d12, 0x60b2, 0x2008],
            ..CASE
        },
        &[],
        0,
    );
    encipher(&mut bus.ram, PLACE_MASK, 128..LITERAL);
    encipher(&mut bus.ram, PLACE_MASK, HANDLER..HANDLER + 32);
    let mask = Some(PLACE_MASK);
    let mut pair = Pair::new(&start, &bus);
    pair.cpu.set_fetch_mask(mask);
    pair.exact.set_fetch_mask(mask);
    for cut in 1..200 {
        pair.run(&INPUTS, to(cut * 1_003), &|| format!("cut {cut}"));
    }
    assert_eq!(pair.skipped() != 0, AVAILABLE);
}
