// SPDX-License-Identifier: MPL-2.0
//! Synthetic programs for both processors and direct bus accesses. The
//! expectations come from the hardware description in lib.rs.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_pokey::PokeyState;
use top_state::{
    Form, MachineIdentity, Put, Scratch, StateError, Stateful, Synced, decode, encode, size_bound,
};
use top_t11::Bus;
use top_time::Time;

use super::*;
use crate::{
    bus::{CONVERSION, bank},
    state::MAX_TICK,
};

const PAPERBOY: Profile = Profile {
    slapstic: Part::P105,
    speech: true,
};

/// T-11 opcodes. Addresses in operands are absolute.
const MOVE_IMMEDIATE: u16 = 0o012_737;
const MOVE: u16 = 0o013_737;
const INCREMENT: u16 = 0o005_237;
const TEST: u16 = 0o005_737;
const LOAD_R0: u16 = 0o012_700;
const LOAD_SP: u16 = 0o012_706;
const COUNT_R0: u16 = 0o077_001;
const LOAD_STATUS: u16 = 0o106_427;
const RETURN: u16 = 0o000_002;
const JUMP: u16 = 0o000_137;
const STOP: u16 = 0o000_777;

/// Code starts here so that no fetch looks like a slapstic command.
const CODE: u16 = 0x8180;

struct Roms {
    program: Vec<u8>,
    banked: Vec<u8>,
    sound: Vec<u8>,
    tiles: Vec<u8>,
    sprites: Vec<u8>,
    characters: Vec<u8>,
}

impl Roms {
    fn new(code: &[u16]) -> Self {
        let mut roms = Self {
            program: vec![0; 0x8000],
            banked: vec![0; 0x8_0000],
            sound: vec![0; 0xc000],
            tiles: vec![0; 0x2_0000],
            sprites: vec![0; 0x4_0000],
            characters: vec![0; 0x2000],
        };
        roms.place(0x8000, &[JUMP, CODE]);
        roms.place(CODE, code);
        roms
    }

    fn place(&mut self, address: u16, code: &[u16]) {
        let at = usize::from(address - 0x8000);
        for (bytes, word) in self.program[at..].chunks_exact_mut(2).zip(code) {
            bytes.copy_from_slice(&word.to_le_bytes());
        }
    }

    fn place_sound(&mut self, address: u16, code: &[u8]) {
        let at = usize::from(address - 0x4000);
        self.sound[at..at + code.len()].copy_from_slice(code);
    }

    fn board(&self, profile: Profile) -> Board {
        let regions = Regions {
            program: &self.program,
            banked: &self.banked,
            sound: &self.sound,
            tiles: &self.tiles,
            sprites: &self.sprites,
            characters: &self.characters,
        };
        Board::new(profile, &regions, [0xa5, 0x3c], &[0xff; 512]).unwrap()
    }
}

fn run(board: &mut Board, until: u64) {
    board.run_until(until, |_, _| {});
}

fn work(board: &Board, address: usize) -> u16 {
    word(board.hw.work.bytes(), address / 2)
}

fn dot(board: &Board, x: usize, y: usize) -> u16 {
    word(board.picture(), y * WIDTH + x)
}

/// Draws one cell of text, two objects and a playfield of one cell.
fn picture() -> Roms {
    let code = [
        // Text pen 1, playfield pens 1 and 9, object pen 1.
        [MOVE_IMMEDIATE, 0xf00f, 0x1082],
        [MOVE_IMMEDIATE, 0x0f0f, 0x1102],
        [MOVE_IMMEDIATE, 0x00ff, 0x1112],
        [MOVE_IMMEDIATE, 0xffff, 0x1002],
        // The slapstic selects bank 0.
        [TEST, 0x8000, TEST],
        [0x8020, MOVE_IMMEDIATE, 1],
        [0x2000, MOVE_IMMEDIATE, 464 << 6],
        [0x3800, MOVE_IMMEDIATE, 16 << 6],
        [0x3804, MOVE_IMMEDIATE, 0xc000 | 1 << 3],
        [0x3806, MOVE_IMMEDIATE, 464 << 6],
        // The second object holds the position of the first.
        [0x3808, MOVE_IMMEDIATE, 0x8000],
        [0x380a, MOVE_IMMEDIATE, 0x4000 | 1 << 3],
        [0x380e, STOP, STOP],
    ];
    let mut roms = Roms::new(code.as_flattened());
    for y in 0..8 {
        // Four dots of pen 1, then four of pen 9.
        roms.tiles[0x1_0000 + y * 2] = 0x0f;
        roms.tiles[y * 2 + 1] = 0xf0;
        roms.tiles[0x1_0000 + y * 2 + 1] = 0x0f;
        roms.characters[16 + y * 2..][..2].fill(0x0f);
    }
    // Pen 1 in an inverted ROM. Every other cell is pen 15, transparent.
    roms.sprites[..64].fill(0xff);
    roms.sprites[0x2_0000..][..64].fill(0xf0);
    roms
}

#[test]
fn layers_cover_each_other_by_priority() {
    let mut board = picture().board(PAPERBOY);
    run(&mut board, FIELD + 385 * LINE);
    let across = |y, xs: [usize; 7]| xs.map(|x| dot(&board, x, y));
    let (text, low, high, object) = (0xf00f, 0x0f0f, 0x00ff, 0xffff);
    assert_eq!(
        across(0, [0, 7, 8, 11, 12, 15, 16]),
        [text, text, low, low, high, high, low]
    );
    assert_eq!(dot(&board, 0, 8), low);
    // The first object loses to playfield pens from 8 up. The second wins.
    for y in [32, 47] {
        assert_eq!(
            across(y, [15, 16, 19, 20, 32, 47, 48]),
            [high, object, object, high, object, object, low]
        );
    }
    for y in [31, 48] {
        assert_eq!(
            across(y, [15, 16, 19, 20, 32, 47, 48]),
            [high, low, low, high, low, high, low]
        );
    }
}

#[test]
fn vertical_scroll_counts_from_the_write_or_from_the_top() {
    let mut board = Roms::new(&[STOP]).board(PAPERBOY);
    let video = &mut board.hw.video;
    video.set_y_scroll(10, 100 << 6, 0xffff);
    assert_eq!([video.control.offset, video.control.drawn], [90, 11]);
    video.set_y_scroll(20, 7 << 6 | 0x10, 0xffff);
    assert_eq!([video.control.offset, video.control.drawn], [90, 21]);
    video.begin_line(0);
    assert_eq!([video.control.offset, video.control.drawn], [7, 0]);
}

#[test]
fn a_scroll_write_shows_from_the_next_line() {
    let mut board = picture().board(PAPERBOY);
    run(&mut board, FIELD + 100 * LINE + LINE / 2);
    board.hw.main.at = FIELD + 100 * LINE + LINE / 2;
    // Four dots to the left.
    board.hw.write(0x1700, 4 << 6, 0xffff);
    run(&mut board, FIELD + 385 * LINE);
    assert_eq!([dot(&board, 0, 100), dot(&board, 4, 100)], [0x0f0f, 0x00ff]);
    assert_eq!([dot(&board, 0, 101), dot(&board, 4, 101)], [0x00ff, 0x0f0f]);
}

#[test]
fn colors_follow_the_resistor_levels() {
    assert_eq!(color(0xfff0), [0; 3]);
    assert_eq!(color(0x0ecf), [0, 240, 224]);
    assert_eq!(color(0x1b18), [36, 156, 36]);
}

/// The main program sends 41. The sound program answers with one more and
/// counts its periodic interrupts.
fn handshake() -> Roms {
    let mut roms = Roms::new(&[
        LOAD_SP,
        0x0f00, //
        MOVE_IMMEDIATE,
        0x8240,
        0x0034, //
        MOVE_IMMEDIATE,
        0x00e0,
        0x0036, //
        MOVE_IMMEDIATE,
        0x0002,
        0x1600, //
        MOVE_IMMEDIATE,
        0x0000,
        0x15a0, //
        LOAD_R0,
        0x0200,
        COUNT_R0, //
        MOVE_IMMEDIATE,
        0x0041,
        0x1680, //
        LOAD_STATUS,
        0x0000,
        STOP,
    ]);
    roms.place(0x8240, &[MOVE, 0x1c00, 0x0100, RETURN]);
    roms.place_sound(
        0xf000,
        &[
            0xa2, 0xff, 0x9a, 0x58, // stack and interrupts
            0xa9, 0x01, 0x8d, 0x7e, 0x18, // sound on
            0xa9, 0x03, 0x8d, 0x0f, 0x18, // POKEY out of initialization
            0xa9, 0xaf, 0x8d, 0x01, 0x18, // a tone on channel 1
            0xa9, 0x40, 0x8d, 0x00, 0x18, //
            0x4c, 0x18, 0xf0, // wait
        ],
    );
    roms.place_sound(
        0xf100,
        &[
            0x48, 0xad, 0x60, 0x18, 0x18, 0x69, 0x01, 0x8d, 0x74, 0x18, 0x68, 0x40,
        ],
    );
    roms.place_sound(0xf200, &[0x8d, 0x78, 0x18, 0xee, 0x00, 0x02, 0x40]);
    roms.place_sound(0xfffa, &[0x00, 0xf1, 0x00, 0xf0, 0x00, 0xf2]);
    roms
}

#[test]
fn processors_exchange_a_command_and_a_response() {
    let mut board = handshake().board(PAPERBOY);
    run(&mut board, 100_000_000);
    assert_eq!(work(&board, 0x100), 0xff42);
    let main = &board.hw.main;
    assert!(!main.command_pending && !main.response_pending);
    assert_eq!(main.requests, 0);
    assert_eq!(board.hw.sound.work.bytes()[0x200], 4);
}

fn synced(board: Board, id: u64) -> Synced<Board> {
    Synced::new(
        board,
        NonZeroU64::new(id).unwrap(),
        &MachineIdentity {
            fingerprint: [5; 16],
            behaviour_epoch: 1,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        },
    )
    .unwrap()
}

fn snapshot(machine: &mut Synced<Board>) -> Vec<u8> {
    machine.set_cut(Time::arcade(machine.sys.tick()));
    let mut bytes = vec![0; size_bound(machine)];
    let mut scratch = Scratch::new(machine.sys.scalars());
    encode(machine, Form::Positional, &mut bytes, &mut scratch).unwrap();
    bytes
}

#[test]
fn a_saved_board_replays_the_same_with_other_cuts() {
    let cut = 30_000_017;
    let mut live = synced(handshake().board(PAPERBOY), 1);
    run(&mut live.sys, cut);
    let saved = snapshot(&mut live);
    let mut copy = synced(handshake().board(PAPERBOY), 2);
    let mut scratch = Scratch::new(copy.sys.scalars());
    decode(&mut copy, Form::Positional, &saved, &mut scratch).unwrap();

    let replay = |board: &mut Board, step: u64| {
        let mut samples = Vec::new();
        let end = cut + 20_000_000;
        while board.tick() < end {
            let next = (board.tick() + step).min(end);
            board.run_until(next, |at, sample| samples.push((at, sample)));
            let state = board.scalars();
            assert_eq!(Board::validate(&state, board.config()), Ok(()));
        }
        samples
    };
    let samples = replay(&mut live.sys, 20_000_000);
    assert!(samples.iter().any(|(_, sample)| sample[0] != 0));
    assert_eq!(samples, replay(&mut copy.sys, 77_771));
    assert_eq!(snapshot(&mut live), snapshot(&mut copy));

    let sprint = Profile {
        slapstic: Part::P108,
        speech: false,
    };
    let mut other = synced(handshake().board(sprint), 3);
    assert_eq!(
        decode(&mut other, Form::Positional, &saved, &mut scratch),
        Err(StateError::Identity)
    );
}

/// Collects an encoding.
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn a_saved_tick_has_an_upper_limit() {
    // Powered on at `tick`. Everything else in the state agrees with it.
    let at = |tick: u64| {
        let mut board = Roms::new(&[INCREMENT, 0x0200, STOP]).board(PAPERBOY);
        board.hw.main.tick = tick;
        board.hw.sound.registers.speech_at = tick - 1;
        for pokey in &mut board.hw.sound.pokeys {
            // The half clocks are the first field.
            let mut state = PokeyState::default();
            pokey.save_scalars(&mut state);
            let mut bytes = Bytes(Vec::new());
            state.put(&mut bytes);
            bytes.0[..8].copy_from_slice(&((tick - 1) / HALF_CLOCK).to_be_bytes());
            state.get(&mut bytes.0.as_slice()).unwrap();
            pokey.load_scalars(&state);
        }
        board.reset();
        board
    };
    let check = |board: &Board| Board::validate(&board.scalars(), board.config());

    let mut board = at(MAX_TICK - 1);
    assert_eq!(check(&board), Ok(()));
    let mut samples = 0;
    board.run_until(MAX_TICK - 1 + FIELD, |_, _| samples += 1);
    assert_eq!(board.tick(), MAX_TICK - 1 + FIELD);
    assert_eq!(samples, FIELD.div_ceil(SAMPLE));
    assert_eq!(work(&board, 0x200), 1);
    assert_eq!(check(&board), Err(StateError::InvalidScalar));
    assert_eq!(check(&at(MAX_TICK)), Err(StateError::InvalidScalar));
}

#[test]
fn the_watchdog_restarts_the_program() {
    let mut idle = Roms::new(&[INCREMENT, 0x0200, STOP]).board(PAPERBOY);
    run(&mut idle, WATCHDOG);
    assert_eq!(work(&idle, 0x200), 1);
    run(&mut idle, WATCHDOG + 1_000_000);
    assert_eq!(work(&idle, 0x200), 2);

    // The program writes to 1800 every 16,384 turns of its inner loop.
    let code = [
        INCREMENT,
        0x0200,
        LOAD_R0,
        0x4000,
        COUNT_R0,
        MOVE_IMMEDIATE,
        0,
        0x1800,
        0o000_771,
    ];
    let mut served = Roms::new(&code).board(PAPERBOY);
    run(&mut served, WATCHDOG + 1_000_000);
    assert_eq!(work(&served, 0x200), 1);
}

#[test]
fn the_converter_answers_after_64_of_its_clocks() {
    let mut board = Roms::new(&[STOP]).board(PAPERBOY);
    board.hw.inputs.analog = [0x10, 0xf0, 0xff, 0xff];
    let hw = &mut board.hw;
    hw.write(0x1482, 0, 0xffff);
    hw.main.at += CONVERSION;
    assert_eq!(hw.read(0x1400), 0xfff0);
    hw.write(0x1480, 0, 0x00ff);
    assert_eq!(hw.read(0x1400), 0xfff0);
    hw.main.at += CONVERSION;
    assert_eq!(hw.read(0x1400), 0xff10);
}

#[test]
fn rom_windows_follow_the_scrambled_bank_number() {
    assert_eq!(bank(0), 12);
    assert_eq!(bank(3 << 10), 0);
    assert_eq!(bank(0xc000), 60);
    let mut roms = Roms::new(&[STOP]);
    for (block, number) in roms.banked.chunks_exact_mut(0x2000).zip(0..) {
        block[0x1ffe] = number;
    }
    let mut board = roms.board(PAPERBOY);
    board.hw.write(0x1400, 0, 0xffff);
    board.hw.write(0x1402, 7 << 10, 0xffff);
    assert_eq!([0x5ffe, 0x7ffe].map(|at| board.hw.read(at)), [12, 1]);
}

#[test]
fn clearing_an_enable_keeps_a_pending_interrupt() {
    let mut board = Roms::new(&[STOP]).board(PAPERBOY);
    let hw = &mut board.hw;
    hw.write(0x1600, 0x0c, 0x00ff);
    hw.begin_line(384);
    hw.write(0x1600, 0, 0x00ff);
    assert_eq!(hw.main.requests, 0x0c);
    hw.write(0x15c0, 0, 0x00ff);
    assert_eq!(hw.main.requests, 0x08);
    hw.write(0x15e0, 0, 0x00ff);
    assert_eq!(hw.main.requests, 0);
}

#[test]
fn the_sound_bus_reads_its_inputs() {
    let mut board = Roms::new(&[STOP]).board(PAPERBOY);
    let hw = &mut board.hw;
    hw.inputs.counters = [1, 2, 3, 4];
    hw.inputs.coins = 0xbf;
    assert_eq!(hw.sound_read(0, 0x1812), 3);
    assert_eq!(hw.sound_read(0, 0x1840), 0xb0);
    // The speech chip is busy from the falling edge of its strobe.
    hw.sound_write(0, 0x1870, 0x60);
    hw.sound_write(0, 0x1873, 0);
    assert_eq!(hw.sound_read(0, 0x1840), 0xb4);
    hw.sound_write(0, 0x1323, 0x5a);
    assert_eq!(hw.sound.eeprom.bytes()[0x123], 0x5a);
    // Each POKEY scans its DIP bank. Ten lines of 114 cycles are enough.
    for (base, dips) in [(0x1800, 0xa5), (0x1830, 0x3c)] {
        let at = hw.sound.pokeys[0].half_clock() * HALF_CLOCK;
        hw.sound_write(at, base + 15, 3);
        hw.sound_write(at, base + 11, 0);
        assert_eq!(hw.sound_read(at + 1140 * SOUND_CYCLE, base + 8), dips);
    }
}

/// Keeps every report and stops at the one that `stop` names.
struct Journal {
    end: u64,
    stop: Option<(Processor, u16)>,
    instructions: Vec<(Processor, u16, u64)>,
    accesses: Vec<Access>,
}

impl Journal {
    fn new(end: u64, stop: Option<(Processor, u16)>) -> Self {
        Self {
            end,
            stop,
            instructions: Vec::new(),
            accesses: Vec::new(),
        }
    }

    fn made(&self, processor: Processor, address: u16, write: bool) -> Vec<(u16, Option<u16>)> {
        self.accesses
            .iter()
            .filter(|a| a.processor == processor && a.address == address && a.write == write)
            .map(|a| (a.data, a.pc))
            .collect()
    }
}

impl Watch for Journal {
    const ACTIVE: bool = true;
    fn end(&self) -> u64 {
        self.end
    }
    fn instruction(&mut self, instruction: &Instruction) {
        let &Instruction {
            processor, pc, at, ..
        } = instruction;
        self.instructions.push((processor, pc, at));
        if self.stop == Some((processor, pc)) {
            self.end = self.end.min(at);
        }
    }
    fn access(&mut self, access: &Access) {
        self.accesses.push(*access);
    }
}

#[test]
fn a_watched_run_reports_and_changes_nothing() {
    let end = 100_000_000;
    let mut plain = synced(handshake().board(PAPERBOY), 1);
    run(&mut plain.sys, end);
    let mut watched = synced(handshake().board(PAPERBOY), 2);
    let mut journal = Journal::new(end, None);
    watched.sys.run_watched(&mut journal, |_, _| {});
    assert_eq!(snapshot(&mut plain), snapshot(&mut watched));

    // The command crosses to the 6502, and the response comes back.
    let sent = CODE + 2 * (2 + 4 * 3 + 2 + 1);
    assert_eq!(
        journal.made(Processor::Main, 0x1680, true),
        [(0x41, Some(sent))]
    );
    assert_eq!(
        journal.made(Processor::Sound, 0x1860, false),
        [(0x41, Some(0xf101))]
    );
    assert_eq!(
        journal.made(Processor::Sound, 0x1874, true),
        [(0x42, Some(0xf107))]
    );
    assert_eq!(
        journal.made(Processor::Main, 0x1c00, false),
        [(0xff42, Some(0x8240))]
    );
    // An entry stacks without an instruction. The operands are no reads.
    assert_eq!(journal.made(Processor::Main, 0x0efe, true)[0].1, None);
    assert!(journal.made(Processor::Main, 0x8242, false).is_empty());
    let counted = journal
        .accesses
        .iter()
        .find(|a| a.processor == Processor::Sound && a.address == 0x0200 && a.write)
        .unwrap();
    assert_eq!(counted.place, Some((Space::SoundWork, 0x200)));
    assert_eq!((counted.data, counted.pc), (1, Some(0xf203)));
}

#[test]
fn a_watch_stops_before_an_instruction() {
    for stop in [(Processor::Main, 0x8246), (Processor::Sound, 0xf206)] {
        let mut journal = Journal::new(100_000_000, Some(stop));
        let mut board = handshake().board(PAPERBOY);
        board.run_watched(&mut journal, |_, _| {});
        let &(processor, pc, at) = journal.instructions.last().unwrap();
        assert_eq!((processor, pc), stop);
        let mut board = handshake().board(PAPERBOY);
        run(&mut board, at);
        assert_eq!(board.next_at(processor), at);
        let registers = board.registers(processor);
        assert!(registers.contains(&("PC", pc)));
    }
}

#[test]
fn a_debugger_reads_and_edits_a_stopped_board() {
    let mut board = handshake().board(PAPERBOY);
    run(&mut board, 100_000_000);
    let main = board.hw.main;
    for space in Space::ALL {
        assert!(board.peek(space, space.size() - 1).is_some());
        assert_eq!(board.peek(space, space.size()), None);
        assert_eq!(board.poke(space, 2, 0x5a), space != Space::BankedRom);
        for address in 0..space.size().min(0x2000) {
            let _ = board.peek(space, address);
        }
    }
    assert_eq!(board.peek(Space::MainBus, 2), Some(0x5a));
    assert_eq!(board.peek(Space::MainBus, 0x101), Some(0xff));
    assert_eq!(board.peek(Space::SoundBus, 0x1202), Some(0x5a));
    // Edits of work memory touch no register of the board.
    assert_eq!(board.hw.main, main);
    assert!(!board.poke(Space::MainBus, 0x1600, 0));
    assert!(!board.poke(Space::SoundBus, 0x1874, 0));

    assert_eq!(board.set_register(Processor::Main, "R3", 0x1234), Ok(()));
    assert!(board.registers(Processor::Main).contains(&("R3", 0x1234)));
    for (name, value) in [("PC", 0x8181), ("PS", 0x100), ("R9", 0)] {
        assert_eq!(
            board.set_register(Processor::Main, name, value),
            Err(EditError::Invalid)
        );
    }
}

#[test]
fn rejects_a_region_of_a_wrong_size() {
    let mut roms = Roms::new(&[STOP]);
    roms.tiles.truncate(0x1_8000);
    let regions = Regions {
        program: &roms.program,
        banked: &roms.banked,
        sound: &roms.sound,
        tiles: &roms.tiles,
        sprites: &roms.sprites,
        characters: &roms.characters,
    };
    let result = Board::new(PAPERBOY, &regions, [0; 2], &[0; 512]);
    assert_eq!(result.err(), Some(RegionError("tiles")));
}

#[test]
fn the_board_layout_is_locked() {
    top_state::file::assert_locked_layout(
        Board::CHUNK,
        Board::VERSION,
        top_state::file::layout::<Registers>(),
    );
}
