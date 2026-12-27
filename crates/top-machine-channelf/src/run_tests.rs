// SPDX-License-Identifier: MPL-2.0
//! The acceptance tests of ADR-0049 for the clock, the cuts and the state,
//! with programs of our own.

use alloc::{vec, vec::Vec};

use sha1::{Digest, Sha1};
use top_cart::channelf::Board as CartridgeBoard;
use top_channelf::{
    board::Board,
    ports::switch,
    slot::Empty,
    video::{COLUMNS, ROWS, cell},
};
use top_core::{Play, RunOutcome};
use top_f8::{F3850, ICB, Romc};
use top_state::{MemId, StateHash};

use super::*;

#[path = "../../../testroms/channelf/oracle.rs"]
mod oracle;

const LINE: u64 = 112;
const FRAME: u64 = 264 * LINE;

/// Every cartridge board an image can name.
const BOARDS: [CartridgeBoard; 6] = [
    CartridgeBoard::Standard,
    CartridgeBoard::RamAt20,
    CartridgeBoard::RamAt24,
    WITH_RAM,
    CartridgeBoard::RomRam {
        ram_base: 0x2800,
        ram_len: 0x0800,
        light: true,
    },
    CartridgeBoard::Multi,
];
const WITH_RAM: CartridgeBoard = CartridgeBoard::RomRam {
    ram_base: 0x2800,
    ram_len: 0x0800,
    light: false,
};

/// JMP 0800.
const CALL_CARTRIDGE: &[u8] = &[0x29, 0x08, 0x00];

/// A program that touches what every board has: memory at 2800, the ports
/// of the 1-bit RAM, the timer interrupt of a 3853 and the light. Its loop
/// counts in register 3, moves the column and asks for a cell; the
/// interrupt handler counts in register 6.
fn image(board: CartridgeBoard) -> Image {
    let start: &[u8] = &[
        0x2a, 0x28, 0x00, 0x20, 0x5a, 0x17, // DCI 2800; LI 5A; ST
        0x2a, 0x80, 0x00, 0x17, // DCI 8000; ST
        0x70, 0x27, 0x21, 0x27, 0x25, // CLR; OUT 21; OUT 25
        0x20, 0x09, 0x27, 0x20, 0x27, 0x24, // LI 09; OUT 20; OUT 24
        0x79, 0xbc, 0x70, 0xbd, // LIS 9; OUTS C; CLR; OUTS D
        0x73, 0xbe, 0x20, 0x97, 0xbf, 0x1b, // LIS 3; OUTS E; LI 97; OUTS F; EI
        0x20, 0x40, 0xb5, // LI 40; OUTS 5
        0x43, 0x1f, 0x53, 0xb4, // loop: LR A,3; INC; LR 3,A; OUTS 4
        0x20, 0x20, 0xb0, 0x70, 0xb0, // LI 20; OUTS 0; CLR; OUTS 0
        0x90, 0xf6, // BR loop
    ];
    // LR 7,A; LR A,6; INC; LR 6,A; LR A,7; EI; POP.
    let handler: &[u8] = &[0x57, 0x46, 0x1f, 0x56, 0x47, 0x1b, 0x1c];
    let mut rom = vec![0x2b; 0x600];
    rom[..start.len()].copy_from_slice(start);
    rom[0x100..0x100 + handler.len()].copy_from_slice(handler);
    Image { board, rom }
}

fn boot(program: &[u8], cartridge: Option<Image>) -> System<ChannelF> {
    let firmware = Firmware::authored(program);
    ChannelF::power_on(Model::FirstNtsc, firmware, cartridge, NonZeroU64::MIN).unwrap()
}

fn with(board: CartridgeBoard) -> System<ChannelF> {
    boot(CALL_CARTRIDGE, Some(image(board)))
}

fn at(phi: u64) -> Time {
    Time::md(phi * 90)
}

fn run_to(system: &mut System<ChannelF>, phi: u64) {
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, at(phi), &mut recovery),
        RunOutcome::Reached(cut) if cut == at(phi)
    ));
    assert_eq!(system.cut(), at(phi));
    assert_eq!(system.machine().now(), at(phi).edge);
}

fn hash(system: &mut System<ChannelF>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

fn save_file(system: &System<ChannelF>) -> (Vec<u8>, usize) {
    let mut scratch = system.state_scratch();
    let (bytes, entries) = system.channelf_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system.channelf_save_file(&mut file, &mut scratch).unwrap();
    file.truncate(length);
    (file, entries)
}

fn load_file(
    system: &mut System<ChannelF>,
    (file, entries): &(Vec<u8>, usize),
) -> Result<LoadReport, file::Error> {
    let mut scratch = system.state_scratch();
    system.channelf_load_file(file, &mut scratch, &mut Directory::new(*entries))
}

/// Saves at a cut, by slot and by file, and compares both continuations with
/// the run that never stopped. `system` stands before the cut.
fn check_cut(
    mut system: System<ChannelF>,
    board: CartridgeBoard,
    cut: u64,
    end: u64,
    expected: StateHash,
) {
    run_to(&mut system, cut);
    let at_cut = hash(&mut system);
    let mut slot = system.slot();
    system.save(&mut slot).unwrap();
    let file = save_file(&system);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "{board:?} stopped at {cut}");

    system.load(&mut slot).unwrap();
    assert_eq!(hash(&mut system), at_cut);
    run_to(&mut system, end);
    assert_eq!(hash(&mut system), expected, "{board:?} slot at {cut}");

    let mut fresh = with(board);
    load_file(&mut fresh, &file).unwrap();
    assert_eq!(fresh.cut(), at(cut));
    assert_eq!(hash(&mut fresh), at_cut);
    run_to(&mut fresh, end);
    assert_eq!(hash(&mut fresh), expected, "{board:?} file at {cut}");
}

/// The cut is inside a machine cycle, not at one of its ends.
fn inside(system: &System<ChannelF>) -> bool {
    let board = system.machine().board();
    let length = board.cpu().request().length.phi();
    (1..length).contains(&board.state().cycle_phi)
}

fn pending(system: &System<ChannelF>) -> Romc {
    system.machine().board().cpu().request().romc
}

#[test]
fn a_frame_is_264_lines_of_10_080_ticks() {
    // BR to itself.
    let mut system = boot(&[0x90, 0xff], None);
    let line = |system: &System<ChannelF>| system.machine().board().video().state().line;
    for frame in [0, FRAME] {
        for number in 0..264_u16 {
            // The line that ends at a cut has not ended there.
            let start = frame + u64::from(number) * LINE;
            run_to(&mut system, start + 1);
            assert_eq!(line(&system), number);
            run_to(&mut system, start + LINE);
            assert_eq!(line(&system), number);
        }
    }
    assert_eq!(system.cut().edge, 2 * 2_661_120);
}

#[test]
fn a_target_between_clocks_is_rounded_up() {
    let mut system = boot(&[0x90, 0xff], None);
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::md(91), &mut recovery),
        RunOutcome::Reached(cut) if cut == at(2)
    ));
    assert_eq!(system.machine().board().state().phi, 2);
    let machine = system.machine();
    for refused in [Time::md(u64::MAX), Time::odyssey2(90)] {
        assert_eq!(ChannelF::normalize_target(machine, refused), None);
    }
}

#[test]
fn the_oracle_program_runs_as_on_the_board_alone() {
    let program = oracle::firmware();
    let firmware = Firmware::authored(&program);
    let mut board = Board::new(
        crate::Timing::FIRST_NTSC,
        firmware.chips.clone(),
        MemId {
            path: *b"CELL",
            key: 0,
        },
    );
    let mut system = boot(&program, None);
    while board.state().phi < 60_000 {
        board.step_cycle(&mut Empty, Panel::default());
        run_to(&mut system, board.state().phi + 1);
        let machine = system.machine().board();
        assert_eq!(machine.cpu(), board.cpu(), "at {}", board.state().phi);
        assert_eq!(machine.firmware(), board.firmware());
        assert_eq!(machine.video().state(), board.video().state());
        assert_eq!(machine.envelope(), board.envelope());
    }
    // The hashes of the differential run, `oracle.md`. The reference stores
    // the complement of a cell.
    let sha1 = |bytes: &[u8]| Sha1::digest(bytes)[..4].to_vec();
    assert_eq!(sha1(&*firmware.chips[0]), [0x84, 0x0f, 0x9f, 0x99]);
    assert_eq!(sha1(&*firmware.chips[1]), [0x5f, 0x5a, 0x94, 0x55]);
    let cells = system.machine().board().video().cells().bytes();
    let levels: Vec<u8> = cells.iter().map(|cell| !cell & 3).collect();
    assert_eq!(sha1(&levels), [0xf0, 0xc0, 0xf2, 0xc5]);
}

#[test]
fn a_cut_at_any_clock_continues_identically() {
    let end = 700;
    for board in BOARDS {
        let mut probe = with(board);
        let (mut reset, mut port_write) = (false, false);
        for cut in 0..230 {
            run_to(&mut probe, cut);
            reset |= inside(&probe) && probe.machine().board().cpu().opcode().is_none();
            port_write |= inside(&probe) && pending(&probe) == Romc::PortWrite;
        }
        assert!(reset, "a cut inside the reset sequence");
        assert!(port_write, "a cut inside a port write");
        run_to(&mut probe, end);
        assert!(probe.machine().board().cpu().registers().scratchpad[3] > 1);
        let expected = hash(&mut probe);
        for cut in 0..230 {
            check_cut(with(board), board, cut, end, expected);
        }
    }
}

#[test]
fn a_cut_inside_an_interrupt_entry_continues_identically() {
    for board in [WITH_RAM, CartridgeBoard::Multi] {
        let mut probe = with(board);
        let mut entry = 0;
        while pending(&probe) != Romc::FreezeInterrupt {
            entry += 1;
            assert!(entry < 10_000, "the timer interrupt comes");
            run_to(&mut probe, entry);
        }
        assert!(entry > 230);
        let window = entry - 6..entry + 60;
        let mut vector = false;
        for cut in entry..window.end {
            run_to(&mut probe, cut);
            vector |= inside(&probe) && pending(&probe) == Romc::InterruptVectorHigh;
        }
        assert!(vector, "a cut inside a vector fetch");
        let end = entry + 400;
        run_to(&mut probe, end);
        assert_eq!(probe.machine().board().cpu().registers().scratchpad[6], 1);
        let expected = hash(&mut probe);
        for cut in window {
            check_cut(with(board), board, cut, end, expected);
        }
    }
}

#[test]
fn reset_acts_at_the_end_of_the_cycle_in_progress() {
    let board = WITH_RAM;
    let (pressed, end) = (501, 1_000);
    let press = || {
        let mut system = with(board);
        run_to(&mut system, pressed);
        system.channelf_reset().unwrap();
        system
    };
    let mut whole = press();
    assert!(inside(&whole), "the button is pressed inside a cycle");
    let status = whole.machine().board().cpu().registers().w;
    assert_ne!(status & ICB, 0, "interrupts are on");
    let before = whole.machine().scalars();
    let mut clock = pressed;
    while whole.machine().board().state().reset {
        assert_eq!(whole.machine().scalars().cpu, before.cpu);
        clock += 1;
        run_to(&mut whole, clock);
    }
    assert!(clock <= pressed + 6);
    let machine = whole.machine();
    // The processor stands where power-on leaves it, with interrupts off.
    let cpu = machine.board().cpu();
    assert_eq!(cpu.opcode(), None);
    assert_eq!(cpu.request(), F3850::new().request());
    assert_eq!(cpu.registers().w & ICB, 0);
    // The frame goes on and the memory stays.
    assert_eq!(u64::from(machine.scalars().video.line), clock / LINE);
    assert_eq!(machine.slot().ram().unwrap().get(0), Some(0x5a));
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for cut in pressed..pressed + 60 {
        check_cut(press(), board, cut, end, expected);
    }
}

#[test]
fn input_at_a_cut_is_there_for_the_events_of_that_clock() {
    // CLR; OUTS 0; OUTS 1. INS 1; BR to the INS.
    let program = [0x70, 0xb0, 0xb1, 0xa1, 0x90, 0xfe];
    let panel = Panel {
        right: switch::FORWARD,
        ..Panel::default()
    };
    let mut on_time = 0;
    // More cuts than the loop has clocks.
    for cut in 200..240 {
        let mut system = boot(&program, None);
        run_to(&mut system, cut);
        assert_eq!(system.machine().board().cpu().registers().a, 0xff);
        system.channelf_set_panel(panel).unwrap();
        let mut clock = cut;
        while system.machine().board().cpu().registers().a == 0xff {
            clock += 1;
            assert!(clock < cut + 40, "the program reads the port");
            run_to(&mut system, clock);
        }
        assert_eq!(system.machine().board().cpu().registers().a, 0xf7);
        // The read that a run to `clock` shows happened one clock before.
        on_time += u32::from(clock - 1 == cut);
    }
    assert!(on_time > 0, "a cut on the clock of the read");
    let mut system = boot(&program, None);
    let none = Panel {
        buttons: 0x20,
        ..panel
    };
    assert!(system.channelf_set_panel(none).is_err());
    assert_eq!(system.machine().panel(), Panel::default());

    // Reset acts when it goes down, not while it is held.
    let held = Panel {
        buttons: button::RESET,
        ..Panel::default()
    };
    system.channelf_set_panel(held).unwrap();
    assert!(system.machine().board().state().reset);
    run_to(&mut system, 40);
    assert!(!system.machine().board().state().reset);
    system.channelf_set_panel(held).unwrap();
    assert!(!system.machine().board().state().reset);
}

/// The clock of the first event that makes `done` true, from `clock` on.
fn event(
    system: &mut System<ChannelF>,
    clock: &mut u64,
    done: impl Fn(&System<ChannelF>) -> bool,
) -> u64 {
    let limit = *clock + 1_000;
    while !done(system) {
        *clock += 1;
        assert!(*clock < limit, "the event comes");
        run_to(system, *clock);
    }
    *clock - 1
}

#[test]
fn a_line_that_ends_with_a_cycle_comes_first() {
    let (mut strobes, mut latches) = (0, 0);
    // The delay moves the end of the cycles over a line in steps of two
    // clocks: a NOP is 4 clocks and LI is 10.
    for delay in 0..56 {
        // LI 40; OUTS 1 (red); LI 20; OUTS 0; the delay; CLR; OUTS 0;
        // LIS 1; OUTS 4; BR to itself. Column 127 turns into 126.
        let mut program = vec![0x20, 0x40, 0xb1, 0x20, 0x20, 0xb0];
        if delay % 2 == 1 {
            program.extend([0x20, 0x00]);
        }
        program.resize(program.len() + delay / 2, 0x2b);
        program.extend([0x70, 0xb0, 0x71, 0xb4, 0x90, 0xff]);
        let mut system = boot(&program, None);
        let video = |system: &System<ChannelF>| *system.machine().board().video().state();
        let column = |system: &System<ChannelF>| system.machine().scalars().first.port[0];
        let mut clock = 0;
        event(&mut system, &mut clock, |system| video(system).strobe);
        let released = event(&mut system, &mut clock, |system| !video(system).strobe);
        let mut moved = clock;
        let landed = {
            // A second machine finds the clock of the latch change.
            let mut other = boot(&program, None);
            run_to(&mut other, clock);
            let moved = event(&mut other, &mut moved, |system| column(system) == 1);
            let landed = event(&mut system, &mut clock, |system| !video(system).pending);
            // The first line end after the release, never one on its clock.
            assert_eq!(landed, (released / LINE + 1) * LINE, "delay {delay}");
            strobes += u32::from(released % LINE == 0);
            latches += u32::from(moved == landed);
            if moved < landed { 126 } else { 127 }
        };
        let cells = system.machine().board().video();
        let red: Vec<_> = (0..ROWS * COLUMNS)
            .filter(|&at| cells.cell(at % COLUMNS, at / COLUMNS) == Some(cell::RED))
            .collect();
        assert_eq!(red, [63 * COLUMNS + landed], "delay {delay}");
    }
    assert!(strobes > 0, "a release on the clock of a line end");
    assert!(latches > 0, "a latch change on the clock of a line end");
}

#[test]
fn a_power_cycle_starts_the_same_console_afresh() {
    for board in BOARDS {
        let cold = hash(&mut with(board));
        let mut system = with(board);
        run_to(&mut system, 2_000);
        assert_ne!(hash(&mut system), cold);
        let mut cycled = ChannelF::power_cycle(&system, NonZeroU64::MIN).unwrap();
        assert_eq!(cycled.cut(), at(0));
        assert_eq!(hash(&mut cycled), cold);
    }
}

#[test]
fn a_state_of_another_board_is_refused() {
    for (index, board) in BOARDS.into_iter().enumerate() {
        let mut system = with(board);
        run_to(&mut system, 300);
        let file = save_file(&system);
        for (other_index, other) in BOARDS.into_iter().enumerate() {
            let mut target = with(other);
            let before = hash(&mut target);
            let loaded = load_file(&mut target, &file);
            assert_eq!(loaded.is_ok(), index == other_index, "{board:?} {other:?}");
            if loaded.is_err() {
                assert_eq!(hash(&mut target), before);
            }
        }
        assert!(load_file(&mut boot(CALL_CARTRIDGE, None), &file).is_err());
    }
}

#[test]
fn profile_cuts_round_trip_and_refuse_other_models() {
    let models = [
        Model::FirstNtsc,
        Model::SecondNtsc,
        Model::FirstPal,
        Model::SecondPal,
    ];
    let launch = |model| {
        ChannelF::power_on(
            model,
            Firmware::authored(&[0x90, 0xff]),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    for model in models {
        let mut system = launch(model);
        let pal = matches!(model, Model::FirstPal | Model::SecondPal);
        let (target, foreign) = if pal {
            (Time::lynx(319_489), Time::md(0))
        } else {
            (Time::md(2_661_121), Time::lynx(0))
        };
        assert_eq!(ChannelF::normalize_target(system.machine(), foreign), None);
        let mut recovery = system.slot();
        assert!(matches!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::Reached(_)
        ));
        assert_eq!(
            system.cut(),
            if pal {
                Time::lynx(319_496)
            } else {
                Time::md(2_661_210)
            }
        );
        assert_eq!(system.machine().board().video().state().line, 0);
        let file = save_file(&system);
        for other in models {
            let mut fresh = launch(other);
            let before = hash(&mut fresh);
            assert_eq!(load_file(&mut fresh, &file).is_ok(), model == other);
            if model == other {
                assert_eq!(hash(&mut fresh), hash(&mut system));
            } else {
                assert_eq!(hash(&mut fresh), before);
            }
        }
    }
}
