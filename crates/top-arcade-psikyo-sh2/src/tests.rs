// SPDX-License-Identifier: MPL-2.0
//! Programs of our own on the whole board. The oracle stops at every clock
//! with the fast paths of the CPU core off, which is the plain reading of
//! `plan.md` §3. Each scenario must give the same beats, interrupts, memory
//! and registers with the event loop, whatever cuts the caller makes and
//! whether those paths are on or off.

use crate::{
    Board, BoardError, BoardKind, Clock, Contacts, Event, Irq, Media, Owner, Pending, Profile,
    Region, bsc::Bsc,
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::{Bus, CycleKind, Hold, Size};
use top_state::{MachineIdentity, Scratch, StateError, Stateful, Synced, file};
use top_time::Time;

mod ps4;
mod ps5;
mod ps5v2;
mod sound;

const RAM: u32 = 0x0600_0000;
const VIDEO: u32 = 0x0300_0000;
const SERIAL: u32 = 0x0580_0004;
const THROUGH: u32 = 0x2000_0000;
/// Where interrupt handlers leave their level, one byte each.
const LOG: u32 = RAM + 0x8000;
const COUNT: u32 = RAM + 0x7000;
/// Clock of the first entry to vertical blank.
const BLANK: u64 = 477_273;

/// Straight-line SH-2 code. Registers 4 to 11 and 13 belong to the
/// interrupt handlers.
struct Program {
    profile: Profile,
    region: Region,
    image: Box<[u8]>,
    auxiliary: Box<[u8]>,
    graphics: Box<[u8]>,
    samples: Box<[u8]>,
    pc: usize,
}

impl Program {
    fn new() -> Self {
        let mut p = Self {
            profile: Profile::S1945II,
            region: Region::from_pads(1).unwrap(),
            image: vec![0; 1 << 20].into_boxed_slice(),
            auxiliary: Box::default(),
            // One tile with pen 1 everywhere.
            graphics: vec![0x11; 128].into(),
            samples: sound::rom(),
            pc: 0x400,
        };
        for (vector, value) in [(0, 0x1000), (1, RAM + 0x10_0000)] {
            p.long(vector * 4, value);
            p.long(vector * 4 + 8, value);
        }
        p.long(66 * 4, 0x400);
        p.ops(&[0x2980, 0x2db0, 0x7d01, 0x002b, 9]);
        p.pc = 0x440;
        p.long(70 * 4, 0x440);
        p.ops(&[0x2da0, 0x7d01, 0x002b, 9]);
        p.pc = 0x480;
        p.long(72 * 4, 0x480);
        p.ops(&[0x6670, 0x2750, 0x2d40, 0x7d01, 0x002b, 9]);
        p.pc = 0x1000;
        p
    }

    fn on(profile: Profile) -> Self {
        Self {
            profile,
            ..Self::new()
        }
    }

    /// Where this board has its video chip.
    fn video(&self) -> u32 {
        match self.profile.board() {
            BoardKind::Ps3V1 | BoardKind::Ps4 => VIDEO,
            _ => ps5::VIDEO5,
        }
    }

    /// The byte that releases vertical blank.
    fn control(&self) -> u32 {
        let offset = match self.profile.board() {
            BoardKind::Ps4 => 0x3fe5,
            _ => 0x5_ffdd,
        };
        self.video() + THROUGH + offset
    }

    fn long(&mut self, at: usize, value: u32) {
        self.image[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn ops(&mut self, ops: &[u16]) {
        for op in ops {
            self.image[self.pc..self.pc + 2].copy_from_slice(&op.to_be_bytes());
            self.pc += 2;
        }
    }

    /// Load a constant that lies behind a branch over it.
    fn load(&mut self, register: u16, value: u32) {
        if self.pc % 4 != 0 {
            self.ops(&[9]);
        }
        self.ops(&[0xd001 | register << 8, 0xa003, 9, 9]);
        self.long(self.pc, value);
        self.pc += 4;
    }

    fn store(&mut self, address: u32, size: Size, value: u32) {
        self.load(1, address);
        self.load(0, value);
        self.ops(&[match size {
            Size::Byte => 0x2100,
            Size::Word => 0x2101,
            Size::Long => 0x2102,
        }]);
    }

    /// Branch back to `target` while T is `taken`.
    fn back(&mut self, target: usize, taken: bool) {
        let distance = u8::try_from((self.pc + 4 - target) / 2).unwrap();
        let opcode = if taken { 0x8900 } else { 0x8b00 };
        self.ops(&[opcode | u16::from(distance.wrapping_neg()), 9]);
    }

    /// Waits and widths as a game of the board sets them.
    fn bus(&mut self) {
        for (register, value) in [
            (0xe0, 0x0362),
            (0xe4, 0x00d8),
            (0xe8, 0x157f),
            (0xec, 0x8458),
        ] {
            self.store(0xffff_ff00 | register, Size::Long, 0xa55a_0000 | value);
        }
    }

    fn interrupts(&mut self) {
        for (register, value) in [
            (4, 72),
            (5, 1),
            (7, 0xffff_fe11),
            (8, 0),
            (9, self.control()),
            (10, 12),
            (11, 4),
            (13, LOG + THROUGH),
            (1, 0),
        ] {
            self.load(register, value);
        }
        self.ops(&[0x410e]);
    }

    /// An interrupt of the free-running timer every 8,192 clocks.
    fn timer(&mut self) {
        self.store(0xffff_fe66, Size::Word, 72);
        self.store(0xffff_fe60, Size::Word, 0x0600);
        for (register, value) in [(0x17, 0), (0x14, 4), (0x15, 0), (0x16, 0), (0x11, 1)] {
            self.store(0xffff_fe00 | register, Size::Byte, value);
        }
        self.store(0xffff_fe10, Size::Byte, 8);
    }

    fn sleep(&mut self) {
        self.ops(&[0x001b, 0xaffd, 9]);
    }

    fn board(self) -> Board {
        let media = Media {
            program: self.image,
            auxiliary: self.auxiliary,
            graphics: self.graphics,
            samples: self.samples,
        };
        Board::new(self.profile, media, &[0xff; 256], self.region)
            .ok()
            .unwrap()
    }
}

type Trace = Vec<(u64, Event)>;
type Samples = Vec<(u64, [i16; 2])>;

/// Ticks of a board with a whole half crystal.
fn ticks(clock: u64) -> u64 {
    clock * 7
}

fn in_order(mut trace: Trace) -> Trace {
    trace.sort_by_key(|&(tick, event)| (tick, event.owner()));
    trace
}

/// First place where two long lists differ. Printing them would not help.
fn difference<T: PartialEq>(a: &[T], b: &[T]) -> Option<usize> {
    (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))
}

fn same(a: &Board, b: &Board) {
    assert_eq!(difference(a.frame_rgb(), b.frame_rgb()), None);
    assert_eq!(a.tick(), b.tick());
    assert_eq!(difference(a.work_ram(), b.work_ram()), None);
    assert_eq!(difference(a.video_banks(), b.video_banks()), None);
    assert_eq!(difference(a.captured_objects(), b.captured_objects()), None);
    assert_eq!(difference(a.eeprom(), b.eeprom()), None);
    assert_eq!(a.pending(), b.pending());
    assert_eq!(a.cpu().state().regs, b.cpu().state().regs);
    assert_eq!(a.io.regs, b.io.regs);
    assert_eq!(a.scalars().sound, b.scalars().sound);
    let speaker = |board: &Board| {
        let mut hash = None;
        Board::scalar_instances(&board.scalars(), |path, _, value| {
            if path[0] == 6 {
                hash = Some(value);
            }
        });
        hash.unwrap()
    };
    assert_eq!(speaker(a), speaker(b));
}

/// Run to `end` clocks in the five ways, with `poke` at clock `at`.
fn compare(
    program: impl Fn() -> Program,
    end: u64,
    at: u64,
    poke: impl Fn(&mut Board),
) -> (Board, Trace) {
    let (board, trace, _) = compare_samples(program, end, at, poke);
    (board, trace)
}

/// The same, with the output at 48 kHz.
fn compare_samples(
    program: impl Fn() -> Program,
    end: u64,
    at: u64,
    poke: impl Fn(&mut Board),
) -> (Board, Trace, Samples) {
    let grid = Clock::new(program().profile.raster());
    let run = |cuts: &[u64], balanced: bool, trace: bool| {
        let mut board = program().board();
        board.set_balanced(balanced);
        board.record(trace);
        let mut cuts = cuts.iter().cycle();
        let mut samples = Vec::new();
        for clock in [at, end] {
            let stop = grid.tick_of_clock(clock);
            while board.tick() < stop {
                let cut = cuts.next().unwrap();
                board.run_to((board.tick() + cut).min(stop));
                samples.extend_from_slice(board.samples());
            }
            if clock == at {
                poke(&mut board);
            }
        }
        let trace = in_order(board.take_trace());
        (board, trace, samples)
    };
    let (board, trace, samples) = run(&[u64::MAX / 2], true, true);
    let (oracle, expected, heard) = run(&[grid.ticks_per_clock()], false, true);
    if let Some(i) = difference(&trace, &expected) {
        panic!(
            "event {i}: {:?}, expected {:?}",
            trace.get(i),
            expected.get(i)
        );
    }
    same(&board, &oracle);
    assert_eq!(difference(&samples, &heard), None);
    let (uneven, other, samples) = run(&[1, 5, 13, 701, 21, 40_000], true, true);
    assert_eq!(difference(&other, &expected), None);
    same(&uneven, &oracle);
    assert_eq!(difference(&samples, &heard), None);
    let (exact, other, samples) = run(&[u64::MAX / 2], false, true);
    assert_eq!(difference(&other, &expected), None);
    same(&exact, &oracle);
    assert_eq!(difference(&samples, &heard), None);
    let (silent, none, samples) = run(&[u64::MAX / 2], true, false);
    assert!(none.is_empty());
    same(&silent, &oracle);
    assert_eq!(difference(&samples, &heard), None);
    assert_eq!(silent.counters(), board.counters());
    (board, trace, samples)
}

fn long(bytes: &[u8], at: u32) -> u32 {
    let at = (at & 0xf_ffff) as usize;
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// What a port without a harness of its own reads with these contacts.
fn open(closed: u64) -> u32 {
    !u32::try_from(closed).unwrap()
}

fn log(board: &Board) -> Vec<u8> {
    board.work_ram()[0x8000..]
        .iter()
        .copied()
        .take_while(|&level| level != 0)
        .collect()
}

/// The core certifies a private prefix only with its fast paths on. This is
/// the one sign of them that it shows, so it also catches a board that says
/// Exact while the core does not.
#[test]
fn the_core_leaves_the_model_only_in_balanced() {
    let mut p = Program::new();
    p.bus();
    p.store(0xffff_fe92, Size::Byte, 0x11);
    let start = p.pc;
    p.ops(&[0x7101; 12]);
    p.back(start, false);
    let mut board = p.board();
    let mut certified = |on: Option<bool>| {
        if let Some(on) = on {
            board.set_balanced(on);
        }
        let count = (0..4000)
            .filter(|_| {
                board.run_to(board.tick() + ticks(1));
                let pins = board.io.pins();
                board.cpu().private_outward_prefix(&pins).is_some()
            })
            .count();
        assert_eq!(board.cpu().wait_skip(), board.balanced());
        (board.balanced(), count)
    };
    assert_eq!(certified(None), (false, 0));
    let (balanced, count) = certified(Some(true));
    assert!(balanced && count > 0);
    assert_eq!(certified(Some(false)), (false, 0));
}

#[test]
fn only_fitting_roms_are_accepted() {
    let build = |profile, program: usize, auxiliary: usize| {
        let media = Media {
            program: vec![0; program].into(),
            auxiliary: vec![0; auxiliary].into(),
            graphics: Box::default(),
            samples: Box::default(),
        };
        Board::new(profile, media, &[0; 256], Region::JAPAN).err()
    };
    assert_eq!(build(Profile::S1945II, 1 << 20, 1 << 20), None);
    assert_eq!(build(Profile::HOTDEBUT, 1 << 20, 1 << 21), None);
    assert_eq!(
        build(Profile::HOTDEBUT, 1 << 20, (1 << 21) + 1),
        Some(BoardError::Auxiliary)
    );
    assert_eq!(
        build(Profile::S1945II, 1 << 19, 0),
        Some(BoardError::Program)
    );
    assert_eq!(
        build(Profile::S1945II, 1 << 20, (1 << 20) + 1),
        Some(BoardError::Auxiliary)
    );
    for profile in [
        Profile::GUNBIRD2,
        Profile::DRAGNBLZ,
        Profile::MJGTASTE,
        Profile::TGM2,
    ] {
        assert_eq!(build(profile, 1 << 20, 1 << 19), None);
        assert_eq!(
            build(profile, 1 << 20, (1 << 19) + 1),
            Some(BoardError::Auxiliary)
        );
    }
}

#[test]
fn the_reset_vectors_take_eight_clocks_each() {
    let mut p = Program::new();
    p.sleep();
    let mut board = p.board();
    board.record(true);
    board.run_to(56);
    assert!(board.take_trace().is_empty());
    board.run_to(113);
    let strobe = |address, data| Event::Strobe {
        master: 0,
        kind: CycleKind::Read,
        address,
        size: Size::Long,
        data,
    };
    assert_eq!(
        board.take_trace(),
        [(56, strobe(0, 0x1000)), (112, strobe(4, RAM + 0x10_0000))]
    );
}

/// Fills, stores, uncached reads, split beats, TAS, timer and blank
/// interrupts at once.
fn mixed() -> Program {
    mixed_on(Profile::S1945II)
}

fn mixed_on(profile: Profile) -> Program {
    let mut p = Program::on(profile);
    p.bus();
    p.timer();
    p.interrupts();
    p.store(0xffff_fe92, Size::Byte, 0x11);
    for (register, value) in [
        (1, RAM + 0x1_0000),
        (2, p.video() + THROUGH + 0x100),
        (3, 12_000),
        (12, RAM + THROUGH + 0x6000),
        (14, THROUGH),
    ] {
        p.load(register, value);
    }
    let start = p.pc;
    p.ops(&[
        0x60e2, 0x2102, 0x6012, 0x2202, 0x6022, 0x4c1b, 0x7104, 0x4310,
    ]);
    p.back(start, false);
    p.sleep();
    p
}

#[test]
fn a_busy_program_matches_the_oracle() {
    let (board, trace) = compare(mixed, 1_300_000, 1000, |_| {});
    assert_eq!(board.cpu().state().regs.r[3], 0);
    assert_eq!(long(board.video_banks(), 0x100), 0x1000);
    let log = log(&board);
    assert!(log.contains(&4) && log.contains(&72));
    assert_eq!(board.pending(), Pending::NONE);
    assert!(trace.contains(&(ticks(BLANK), Event::VerticalBlank)));
    assert!(trace.contains(&(ticks(BLANK), Event::Level(4))));
    // Almost every access is settled inside the run of the CPU.
    let counters = board.counters();
    assert_eq!((counters.fields, counters.unmapped), (2, 0));
    assert!(counters.deferred * 100 < counters.inline, "{counters:?}");
    assert!(counters.visits * 20 < counters.inline, "{counters:?}");
}

/// Wait for each of two fields and count the passes, as a game does. The
/// handler of vertical blank leaves its level in the log.
fn waits() -> Program {
    let mut p = Program::new();
    p.bus();
    p.interrupts();
    p.store(0xffff_fe92, Size::Byte, 0x11);
    p.load(1, LOG + THROUGH);
    p.load(2, COUNT);
    for _ in 0..2 {
        let start = p.pc;
        p.ops(&[0x6322, 0x7301, 0x2232, 0x6010, 0x2008]);
        p.back(start, true);
        p.ops(&[0x7101]);
    }
    p.sleep();
    p
}

#[test]
fn a_wait_for_the_next_field_is_skipped_with_the_same_result() {
    // In the second wait, and in the sleep after it.
    for end in [900_000, 1_300_000] {
        let run = |cuts: &[u64], balanced: bool| {
            let mut board = waits().board();
            board.set_balanced(balanced);
            for cut in cuts.iter().cycle() {
                if board.tick() == ticks(end) {
                    break;
                }
                board.run_to((board.tick() + cut).min(ticks(end)));
            }
            board
        };
        let state = |board: &Board| {
            let mut hashes = Vec::new();
            Board::scalar_instances(&board.scalars(), |path, _, value| {
                hashes.push((path, value));
            });
            hashes
        };
        let whole = [u64::MAX / 2];
        let exact = run(&whole, false);
        let skipped = run(&whole, true);
        same(&skipped, &exact);
        assert_eq!(state(&skipped), state(&exact));
        assert!(long(exact.work_ram(), COUNT) > 10_000);
        let [done, all] = [&skipped, &exact].map(|board| board.counters().inline);
        assert!(done * 100 < all, "{done} of {all}");

        let cuts = [1, 5, 13, 701, 21, 40_000];
        let uneven = run(&cuts, true);
        same(&uneven, &exact);
        assert_eq!(state(&uneven), state(&run(&cuts, false)));
        assert!(uneven.counters().inline * 4 < all);
    }
}

/// A 0 for the work RAM would turn the skip off in silence.
#[test]
fn the_bus_vouches_for_memory_while_it_is_free() {
    let mut board = waits().board();
    board.run_to(ticks(1000));
    let at = board.io.regs.free * crate::clock::LOCAL + 1000;
    let ask = |board: &Board, at, addr, hold| board.io.holds_until(at, addr, Size::Long, hold);
    for addr in [RAM, RAM + 0xf_fffc] {
        for hold in [Hold::Read, Hold::Count] {
            assert_eq!(ask(&board, at, addr, hold), u64::MAX);
        }
    }
    for addr in [0, 0xf_fffc, 0x0200_0000, 0x020f_fffc] {
        assert_eq!(ask(&board, at, addr, Hold::Read), u64::MAX);
        assert_eq!(ask(&board, at, addr, Hold::Count), 0);
    }
    // Holes, mirrors and everything with a side effect or a life of its own.
    for addr in [
        0x0010_0000,
        0x0210_0000,
        VIDEO,
        0x0305_ffdc,
        0x0406_0000,
        0x0500_0000,
        0x0580_0000,
        SERIAL,
        RAM + 0x10_0000,
        RAM + 0x0800_0000,
    ] {
        assert_eq!(ask(&board, at, addr, Hold::Read), 0, "{addr:08x}");
    }
    let edits: [fn(&mut Board); 4] = [
        |b| b.io.regs.free += 1000,
        |b| b.io.regs.waiting[1] = true,
        |b| b.io.regs.hold = true,
        |b| b.record(true),
    ];
    for (i, edit) in edits.into_iter().enumerate() {
        let mut board = waits().board();
        board.run_to(ticks(1000));
        edit(&mut board);
        assert_eq!(ask(&board, at, RAM, Hold::Read), 0, "edit {i}");
    }
}

/// Layer 0 takes its parameters from bank 0A and shows tile 0, whose dots all
/// have the colour at 040004.
fn one_colour() -> Program {
    one_colour_on(Profile::S1945II)
}

fn one_colour_on(profile: Profile) -> Program {
    let mut p = Program::on(profile);
    p.bus();
    for (offset, value) in [
        (0x5_fffc, 0x0800_8000),
        (0x5_fff8, 0x0a00_0000),
        (0x57f0, 12),
    ] {
        p.store(p.video() + THROUGH + offset, Size::Long, value);
    }
    p
}

#[test]
fn a_cut_between_two_clocks_shows_only_the_dots_before_it() {
    let program = || {
        let mut p = one_colour();
        p.store(VIDEO + THROUGH + 0x4_0004, Size::Long, 0xffff_ff00);
        p.sleep();
        p
    };
    let lit = |board: &Board| {
        let dots = board.frame_rgb().chunks_exact(3);
        dots.filter(|rgb| **rgb == [0xff; 3]).count() as u64
    };
    // 32 blank lines come first. A line starts on a clock, and its dots every
    // 200,454,450 / (60 * 256 * 512) = 25.49 ticks.
    let start = (32_u64 * 200_454_450).div_ceil(60 * 256).div_ceil(7) * 7;
    let mut board = program().board();
    board.run_to(start);
    assert_eq!(lit(&board), 0);
    let mut resumed = restored(&board, program);
    for elapsed in 1..=180 {
        let expected = (elapsed * 60 * 256 * 512_u64).div_ceil(200_454_450);
        board.run_to(start + elapsed);
        assert_eq!(lit(&board), expected, "tick {elapsed}");
        // Each restore has to find the same place of the beam.
        resumed.run_to(start + elapsed);
        assert_eq!(lit(&resumed), expected, "restored, tick {elapsed}");
        resumed = restored(&resumed, program);
    }
    same(&resumed, &board);
}

#[test]
fn a_colour_that_changes_in_a_line_splits_it_at_the_right_dot() {
    let counting = || {
        let mut p = one_colour();
        p.load(1, VIDEO + THROUGH + 0x4_0004);
        p.load(3, 0);
        // r0 = r3 << 8, store it, add 1 to r3 and again.
        p.ops(&[0x6033, 0x4018, 0x2102, 0x7301, 0xaffa, 9]);
        p
    };
    let (board, trace) = compare(counting, 2 * BLANK + 10, 1000, |_| {});
    // The port has 16 bits, so each store changes the colour in two beats.
    let mut beats = trace.iter().filter_map(|&(tick, event)| match event {
        Event::Strobe {
            address: address @ (0x0304_0004 | 0x0304_0006),
            kind: CycleKind::Write,
            data,
            ..
        } => Some((tick, address, data)),
        _ => None,
    });
    let mut next = beats.next();
    let mut entry = 0;
    let mut changes = 0;
    for (at, rgb) in board.frame_rgb().chunks_exact(3).enumerate() {
        let dot = u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]);
        // Field 2 starts after 256 lines, 32 of them blank.
        let line = 256 + 32 + at as u64 / 320;
        let start = (line * 200_454_450).div_ceil(60 * 256).div_ceil(7) * 7;
        let tick = start + at as u64 % 320 * 200_454_450 / (60 * 256 * 512);
        while let Some((_, address, half)) = next.filter(|&(change, ..)| change <= tick) {
            entry = if address == 0x0304_0004 {
                half << 16 | entry & 0xffff
            } else {
                entry & 0xffff_0000 | half
            };
            changes += 1;
            next = beats.next();
        }
        assert_eq!(dot, entry >> 8, "dot {} of row {}", at % 320, at / 320);
    }
    assert!(changes > 5_000, "{changes}");
    assert!(board.video_counters().flushes > 2_000);
}

#[test]
fn a_sleeping_field_costs_a_few_visits() {
    let mut p = Program::new();
    p.bus();
    p.interrupts();
    p.sleep();
    let mut board = p.board();
    board.run_to(ticks(1000));
    let before = board.counters();
    board.run_to(ticks(BLANK * 10 + 1000));
    let after = board.counters();
    assert_eq!(after.fields - before.fields, 10);
    assert!(log(&board).len() >= 10);
    // The filter of the pins takes ten visits in a field, five for each
    // change of level.
    assert!(after.visits - before.visits < 250, "{after:?}");
}

#[test]
fn a_split_store_has_each_beat_once_across_a_cut() {
    let program = || {
        let mut p = Program::new();
        p.bus();
        p.store(VIDEO + THROUGH + 0x10, Size::Long, 0x1122_3344);
        p.sleep();
        p
    };
    let (_, trace) = compare(program, 3000, 1000, |_| {});
    let beats: Trace = trace
        .into_iter()
        .filter(|(_, event)| {
            matches!(event, Event::Strobe { address, .. } if address >> 4 == (VIDEO + 0x10) >> 4)
        })
        .collect();
    let beat = |address, data| Event::Strobe {
        master: 0,
        kind: CycleKind::Write,
        address,
        size: Size::Word,
        data,
    };
    let first = beats[0].0;
    assert_eq!(
        beats,
        [
            (first, beat(VIDEO + 0x10, 0x1122)),
            (first + ticks(6), beat(VIDEO + 0x12, 0x3344)),
        ]
    );
    let mut board = program().board();
    for (cut, seen) in [
        (first, 0),
        (first + 1, 0x1122_0000),
        (first + ticks(6), 0x1122_0000),
        (first + ticks(6) + 1, 0x1122_3344),
    ] {
        board.run_to(cut);
        assert_eq!(long(board.video_banks(), 0x10), seen);
    }
}

#[test]
fn the_sound_level_goes_first_and_blank_waits_for_its_turn() {
    let program = || {
        let mut p = Program::new();
        p.bus();
        p.interrupts();
        p.sleep();
        p
    };
    let mut board = program().board();
    board.run_to(ticks(5000));
    let set = |board: &mut Board, source, on| {
        board.io.regs.pending = board.io.regs.pending.with(source, on);
    };
    set(&mut board, Irq::Sound, true);
    set(&mut board, Irq::VerticalBlank, true);
    board.run_to(ticks(5200));
    let held = log(&board);
    assert!(!held.is_empty() && held.iter().all(|&level| level == 12));
    assert!(board.pending().has(Irq::VerticalBlank));
    set(&mut board, Irq::Sound, false);
    board.run_to(ticks(5600));
    assert_eq!(log(&board).last(), Some(&4));
    assert_eq!(board.pending(), Pending::NONE);
}

fn copy(control: u32) -> Program {
    let mut p = Program::new();
    p.bus();
    for i in 0..8 {
        p.store(RAM + 0x100 + 4 * i, Size::Long, 0x0101_0101 * (i + 1));
    }
    p.store(0xffff_ff80, Size::Long, RAM + 0x100);
    p.store(0xffff_ff84, Size::Long, VIDEO + 0x200);
    p.store(0xffff_ff88, Size::Long, 8);
    p.store(0xffff_ff8c, Size::Long, control);
    p.store(0xffff_ffb0, Size::Long, 1);
    for i in 0..32 {
        p.store(RAM + 0x200 + 4 * i, Size::Long, i);
    }
    p.sleep();
    p
}

/// Beats of the CPU between the first and the last one of the DMAC.
fn stolen(trace: &[(u64, Event)]) -> usize {
    let master = |event: &Event| match event {
        Event::Strobe { master, .. } => Some(*master),
        _ => None,
    };
    let dma = |(_, event): &(u64, Event)| master(event) == Some(1);
    let first = trace.iter().position(dma).unwrap();
    let last = trace.iter().rposition(dma).unwrap();
    trace[first..last]
        .iter()
        .filter(|(_, event)| master(event) == Some(0))
        .count()
}

#[test]
fn the_dmac_shares_the_bus_by_unit_and_keeps_it_for_a_burst() {
    for (control, burst) in [(0x5a01, false), (0x5a11, true)] {
        let (board, trace) = compare(|| copy(control), 20_000, 1000, |_| {});
        for i in 0..8 {
            assert_eq!(
                long(board.video_banks(), 0x200 + 4 * i),
                0x0101_0101 * (i + 1)
            );
        }
        for i in 0..32 {
            assert_eq!(long(board.work_ram(), 0x200 + 4 * i), i);
        }
        assert_eq!(board.counters().dma, 16);
        assert_eq!(stolen(&trace) == 0, burst);
    }
}

/// Count the starts of the program and do `first` only in the first one.
fn restarts(first: impl Fn(&mut Program)) -> Program {
    let mut p = Program::new();
    p.load(1, COUNT);
    p.ops(&[0x6012, 0x7001, 0x2102, 0x8801]);
    // BT over the sleep.
    p.ops(&[0x8903, 9]);
    p.sleep();
    first(&mut p);
    p.sleep();
    p
}

#[test]
fn the_watchdog_of_the_cpu_resets_it_and_its_bus_controller() {
    for (kind, manual) in [(0x5a40, false), (0x5a60, true)] {
        let program = || {
            restarts(|p| {
                p.bus();
                p.store(0xffff_fe82, Size::Word, kind);
                p.store(0xffff_fe80, Size::Word, 0xa560);
            })
        };
        let (board, _) = compare(program, 10_000, 1000, |_| {});
        assert_eq!(long(board.work_ram(), COUNT), 2);
        assert_eq!(board.io.regs.bsc == Bsc::POWER, !manual);
    }
}

/// The core keeps BCR2 and WCR only, and they hold their power-on values
/// here. The kind of the reset alone says what happens to the other two.
#[test]
fn a_watchdog_reset_treats_all_registers_of_the_bus_controller_alike() {
    const CHANGED: [(u32, u32); 2] = [(0xffff_ffe0, 0xa55a_0362), (0xffff_ffec, 0xa55a_8458)];
    let mut changed = Bsc::POWER;
    for (register, value) in CHANGED {
        changed.write(register, value);
    }
    for (kind, expected) in [(0x5a60, changed), (0x5a40, Bsc::POWER)] {
        let program = || {
            restarts(|p| {
                for (register, value) in CHANGED {
                    p.store(register, Size::Long, value);
                }
                p.store(0xffff_fe82, Size::Word, kind);
                p.store(0xffff_fe80, Size::Word, 0xa560);
            })
        };
        let (board, _) = compare(program, 10_000, 1000, |_| {});
        assert_eq!(long(board.work_ram(), COUNT), 2);
        assert_eq!(board.io.regs.bsc, expected);
    }
}

#[test]
fn the_reset_button_restarts_the_cpu_and_nothing_else() {
    let program = || {
        restarts(|p| {
            p.bus();
            p.store(VIDEO + 0x20, Size::Long, 0xcafe_f00d);
            sound::mark(p);
            p.load(1, VIDEO + 0x20);
            let start = p.pc;
            // Keep accesses in progress at any time.
            p.ops(&[0x6012, 0x2102]);
            p.ops(&[0x0018]);
            p.back(start, true);
        })
    };
    for at in 2000..2012 {
        let (board, _) = compare(program, 6000, at, Board::reset);
        assert_eq!(long(board.work_ram(), COUNT), 2);
        assert_eq!(long(board.video_banks(), 0x20), 0xcafe_f00d);
        assert!(sound::marked(&board));
        assert_eq!(board.io.regs.bsc, Bsc::POWER);
    }
}

/// Write 5A to cell 5 of the EEPROM and wait for it.
fn serial() -> Program {
    serial_at(Program::new(), SERIAL)
}

fn serial_at(mut p: Program, port: u32) -> Program {
    p.bus();
    p.load(1, port);
    let pins = |p: &mut Program, value| {
        p.load(0, value);
        p.ops(&[0x2100]);
    };
    // Enable, then write 5A to cell 5. The first address bit is unused.
    for (bits, count) in [(1 << 11 | 0x180, 12), (5 << 17 | 5 << 8 | 0x5a, 20)] {
        pins(&mut p, 0);
        for bit in (0..count).rev() {
            let data = 0x80 | (((bits >> bit) & 1) << 5);
            pins(&mut p, data);
            pins(&mut p, data | 0x40);
        }
        pins(&mut p, 0x80);
        pins(&mut p, 0);
    }
    pins(&mut p, 0x80);
    let poll = p.pc;
    p.ops(&[0x6010, 0xc810]);
    p.back(poll, true);
    p.store(COUNT, Size::Long, 1);
    p.sleep();
    p
}

#[test]
fn the_eeprom_is_programmed_through_its_port() {
    let (board, trace) = compare(serial, 80_000, 1000, |_| {});
    assert_eq!(board.eeprom()[5], 0x5a);
    assert!(board.eeprom()[..5].iter().all(|&cell| cell == 0xff));
    assert_eq!(long(board.work_ram(), COUNT), 1);
    let commits: Vec<u64> = trace
        .iter()
        .filter(|(_, event)| *event == Event::SerialCommit)
        .map(|&(tick, _)| tick)
        .collect();
    assert_eq!(commits.len(), 1);
    // The cells change a whole program time after a write to the port.
    assert!(trace.iter().any(|&(tick, event)| {
        tick + ticks(57_273) == commits[0] && event.owner() == Owner::Grant
    }));
}

#[test]
fn contacts_region_and_holes_read_as_the_study_says() {
    let mut p = Program::new();
    p.bus();
    for (i, address) in [
        0x0580_0000,
        SERIAL,
        0x0500_0000,
        VIDEO + 0x4_5000,
        VIDEO + 0x5_ffdc,
    ]
    .into_iter()
    .enumerate()
    {
        p.load(1, address);
        p.ops(&[0x6212]);
        p.load(1, COUNT + 4 * u32::try_from(i).unwrap());
        p.ops(&[0x2122]);
    }
    p.sleep();
    let mut board = p.board();
    board.set_contacts(Contacts {
        closed: Contacts::LEFT[0] | Contacts::BUTTON_2[0] | Contacts::COIN_2,
    });
    board.run_to(ticks(4000));
    let read = |i: u32| long(board.work_ram(), COUNT + 4 * i);
    assert_eq!(read(0), 0xebff_fffd);
    assert_eq!(read(1), 0x1100_0000);
    assert_eq!([read(2), read(3), read(4)], [0; 3]);
    let counters = board.counters();
    assert_eq!((counters.feeds, counters.unmapped), (2, 2));
}

/// A new board with the saved state of another one.
fn restored(board: &Board, program: fn() -> Program) -> Board {
    let state = board.scalars();
    Board::validate_cut(&state, board.config(), Time::arcade(board.tick())).unwrap();
    let mut blocks = Vec::new();
    board.blocks(|block| blocks.push(block.bytes().to_vec()));
    let mut other = program().board();
    other.load_scalars(&state);
    let mut blocks = blocks.into_iter();
    other.blocks_mut(|block| assert!(block.write(0, &blocks.next().unwrap())));
    assert!(blocks.next().is_none());
    other
}

/// A program, the clock where it ends and the distance between restores.
type Case = (fn() -> Program, u64, u64);

#[test]
fn a_restored_board_goes_on_like_the_one_that_was_saved() {
    let cases: [Case; 10] = [
        (mixed, 20_000, 997),
        // Two entries to vertical blank and a picture in between.
        (mixed, 1_000_000, 55_001),
        (|| copy(0x5a01), 20_000, 997),
        (|| copy(0x5a11), 20_000, 991),
        (serial, 80_000, 4_001),
        (sound::sounds, 200_000, 3_001),
        // The same on the grid of TGM2.
        (ps5v2::mixed, 1_000_000, 110_003),
        (ps5v2::sounds, 200_000, 6_001),
        // Two heads, and a voice that changes its page.
        (ps4::busy, 1_000_000, 110_003),
        (ps4::voices, 200_000, 6_001),
    ];
    let mut granted = [0; 2];
    let mut waiting = [0; 2];
    for (program, end, step) in cases {
        let mut whole = program().board();
        whole.record(true);
        let end = Clock::new(whole.profile().raster()).tick_of_clock(end);
        whole.run_to(end);
        let mut board = program().board();
        let (mut trace, mut samples) = (Vec::new(), Vec::new());
        while board.tick() < end {
            board.record(true);
            board.run_to((board.tick() + step).min(end));
            trace.extend(board.take_trace());
            samples.extend_from_slice(board.samples());
            for master in [0, 1] {
                granted[master] += u32::from(board.io.regs.slots[master].is_some());
                waiting[master] += u32::from(board.io.regs.waiting[master]);
            }
            // The fast paths are no state, and may change at any cut.
            let balanced = !board.balanced();
            board = restored(&board, program);
            board.set_balanced(balanced);
        }
        let (trace, expected) = (in_order(trace), in_order(whole.take_trace()));
        assert_eq!(difference(&trace, &expected), None);
        same(&board, &whole);
        assert_eq!(difference(&samples, whole.samples()), None);
    }
    assert!(granted[0] > 0 && granted[1] > 0, "{granted:?}");
    assert!(waiting[0] > 0, "{waiting:?}");
}

#[test]
fn a_state_that_the_board_cannot_reach_is_refused() {
    let mut board = copy(0x5a01).board();
    while board.io.regs.slots[1].is_none() {
        board.run_to(board.tick() + 7);
    }
    let state = board.scalars();
    let check = |edit: fn(&mut crate::Scalars)| {
        let mut state = state;
        edit(&mut state);
        Board::validate(&state, board.config())
    };
    assert_eq!(check(|_| {}), Ok(()));
    let edits: [fn(&mut crate::Scalars); 11] = [
        |s| s.board.tick += ticks(5000),
        |s| s.board.tick = u64::MAX,
        |s| s.board.slots[1] = None,
        |s| s.board.slots[0] = s.board.slots[1],
        |s| s.board.free += 1,
        |s| s.board.waiting[1] = true,
        |s| s.board.pending = s.board.pending.with(Irq::Sound, true),
        |s| s.board.contacts.closed |= 1 << 6,
        |s| s.cpu.now += 1,
        |s| s.sound = top_ymf278b::State::reset(0),
        |s| s.speaker = top_audio::StereoBox::default(),
    ];
    for (i, edit) in edits.into_iter().enumerate() {
        assert!(check(edit).is_err(), "edit {i}");
    }
    assert_eq!(
        Board::validate_cut(&state, board.config(), Time::arcade(board.tick() + 1)),
        Err(StateError::InvalidScalar)
    );
}

/// A cabinet never closes a contact that its harness has no wire for.
#[test]
fn a_state_has_only_the_contacts_of_its_harness() {
    let button_3 = Contacts::BUTTON_3[0];
    let daraku_4 = Contacts::DARAKU_BUTTON_4[0];
    let diagonal = Contacts::LEFT[1] | Contacts::UP[1];
    for (profile, taken, refused) in [
        (Profile::GUNBIRD2, button_3 | diagonal, daraku_4),
        (Profile::DARAKU, daraku_4 | diagonal, button_3),
        (Profile::TGM2, button_3 | Contacts::LEFT[1], diagonal),
        (
            Profile::MJGTASTE,
            Contacts::panel(0x10_0005),
            1 << 27 | 1 << 31,
        ),
    ] {
        let mut p = Program::on(profile);
        p.sleep();
        let mut board = p.board();
        board.run_to(10_000);
        let check = |closed| {
            let mut state = board.scalars();
            state.board.contacts.closed = closed;
            Board::validate(&state, board.config())
        };
        assert_eq!(check(taken), Ok(()), "{profile:?}");
        for closed in [refused, taken | refused] {
            assert_eq!(
                check(closed),
                Err(StateError::InvalidScalar),
                "{profile:?} {closed:08x}"
            );
        }
        // The same contacts by way of the cabinet.
        board.set_contacts(Contacts {
            closed: taken | refused,
        });
        assert_eq!(board.contacts(), Contacts { closed: taken });
    }
}

#[test]
fn a_state_file_goes_to_another_board() {
    let synced = |board: Board| {
        let identity = MachineIdentity {
            fingerprint: [1; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        };
        let mut machine = Synced::new(board, NonZeroU64::MIN, &identity).unwrap();
        machine.set_cut(Time::arcade(machine.sys.tick()));
        machine
    };
    let mut board = serial().board();
    board.run_to(ticks(20_000));
    let mut from = synced(board);
    let id = file::Identity {
        major: 1,
        release: 1,
        power: file::PowerOn::default(),
        fields: &[],
        manifest: &[],
    };
    let mut scratch = Scratch::new(from.sys.scalars());
    let (len, count) = file::buffer_requirements(&from, &id, &mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let len = file::encode(&from, &id, &mut bytes, &mut scratch).unwrap();
    let mut to = synced(serial().board());
    file::decode(
        &mut to,
        &id,
        &bytes[..len],
        &mut scratch,
        &mut file::Directory::new(count),
        file::MediaPolicy::Require,
    )
    .unwrap();
    same(&from.sys, &to.sys);
    for machine in [&mut from, &mut to] {
        machine.sys.run_to(ticks(80_000));
    }
    same(&from.sys, &to.sys);
    assert_eq!(to.sys.eeprom()[5], 0x5a);
}
