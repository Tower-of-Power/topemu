// SPDX-License-Identifier: MPL-2.0
//! Homebrew of our own on the open boot firmware, with no stock image
//! anywhere. Instruction words are worked by hand from the CP1610 encoding.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_core::System;
use top_intv::{
    cartridge::{MapDescription, RomSegment, Width},
    open_firmware::{EXECUTIVE, GROM, starts_here},
};
use top_stic::registers::{BORDER_COLOUR, Mode};

use crate::{
    BoardProfile, Cartridge, Firmware, Intellivision, Machine, Model, VideoStandard,
    run::tests::{FRAME, hash, load_file, run_to, save_file},
};

/// Code after the title, and the program start.
const TITLE_CODE: u16 = 0x5018;
const START: u16 = 0x5020;
/// The loop the stub ends in.
const PARKED: u16 = 0x10e7;

/// A header, the title "HI", code after it that returns, and a program. The
/// program installs an interrupt handler, puts an "A" in the first card and
/// counts at `$0350`. The handler keeps the picture on and counts at `$0351`.
fn words() -> Vec<u16> {
    let header: &[u16] = &[
        0, 0, 0, 0, // no objects, no processes
        0x20, 0x50, // start: $5020
        0, 0, 0, 0, // no pictures
        0x14, 0x50,   // title: $5014
        0x0080, // run the code after the title
        0, 0, // no border extension, colour stack mode
        1, 1, 1, 1, 3, // colour stack, border colour
        126, 0x48, 0x49, 0,      // $5014: 2026, "HI"
        0x00af, // $5018: MOVR R5, R7
    ];
    let start: &[u16] = &[
        0x0003, // $5020: DIS
        0x0001, // SDBD
        0x02b8, 0x0040, 0x0050, // MVII #$5040, R0
        0x0240, 0x0100, // MVO R0, $0100
        0x0040, // SWAP R0
        0x0240, 0x0101, // MVO R0, $0101
        0x0002, // EIS
        0x02bc, 0x0200, // MVII #$0200, R4
        0x02b8, 0x010f, // MVII #$010F, R0: card 33 in colour 7
        0x0260, // MVO@ R0, R4
        0x0281, 0x0350, // loop: MVI $0350, R1
        0x0009, // INCR R1
        0x0241, 0x0350, // MVO R1, $0350
        0x0220, 0x0006, // B loop
    ];
    let handler: &[u16] = &[
        0x0240, 0x0020, // $5040: MVO R0, $0020
        0x0280, 0x0351, // MVI $0351, R0
        0x0008, // INCR R0
        0x0240, 0x0351, // MVO R0, $0351
        0x00af, // MOVR R5, R7
    ];
    let mut words = vec![0; 0x50];
    for (at, code) in [(0, header), (0x20, start), (0x40, handler)] {
        words[at..at + code.len()].copy_from_slice(code);
    }
    words
}

fn plug(words: Vec<u16>) -> Cartridge {
    let map = MapDescription::standard(u32::try_from(words.len()).unwrap());
    Cartridge::new(map, words.into_boxed_slice()).unwrap()
}

fn profile(model: Model, video: VideoStandard) -> BoardProfile {
    BoardProfile {
        model,
        video,
        ..BoardProfile::default()
    }
}

fn start(profile: BoardProfile, cartridge: Option<Cartridge>) -> Machine {
    Machine::power_on(profile, Firmware::open(profile.model, None), cartridge).unwrap()
}

/// Runs to the instruction at `address`.
fn run_until(machine: &mut Machine, address: u16) {
    for _ in 0..100_000 {
        machine.step();
        if machine.cpu().registers().r[7] == address {
            return;
        }
    }
    panic!("never reached {address:#06x}");
}

#[test]
fn homebrew_boots_and_draws_with_the_open_graphics_rom() {
    for model in [Model::MasterComponent, Model::Sears, Model::IntellivisionII] {
        for video in [VideoStandard::Ntsc, VideoStandard::Pal] {
            let cartridge = plug(words());
            assert!(starts_here(model, |address| cartridge.read(address)));
            let mut machine = start(profile(model, video), Some(cartridge));
            assert!(machine.board().firmware().is_open());

            // The title is in the background table, and interrupts are off.
            run_until(&mut machine, TITLE_CODE);
            let registers = machine.cpu().registers();
            assert!(!registers.interrupt_enable);
            assert_eq!(registers.r[6], 0x02f1);
            let ram = machine.board().ram();
            let card = |character: u16| (character - 0x20) * 8 + 7;
            assert_eq!(
                [0x63, 0x64, 0x65, 0x66].map(|at| ram.read_system(at)),
                [0, card(0x48), card(0x49), 0]
            );
            let stic = machine.board().stic();
            assert_eq!(stic.raw[0x28..=0x2c], [1, 1, 1, 1, 3]);
            assert_eq!(stic.mode, Mode::ColourStack);

            // The title is gone when the program starts.
            run_until(&mut machine, START);
            assert!(machine.cpu().registers().interrupt_enable);
            assert_eq!(machine.board().ram().read_system(0x64), 0);

            let frame = match video {
                VideoStandard::Ntsc => FRAME,
                VideoStandard::Pal => 312 * 64,
            };
            let end = machine.board().cycles() + 5 * frame;
            while machine.board().cycles() < end {
                machine.step();
            }
            let board = machine.board();
            assert!(board.ram().read_system(0x150) > 1_000);
            // One of the five frames may go to the handler of the stub.
            assert!((4..=6).contains(&board.ram().read_system(0x151)));
            assert_eq!(board.stic().raw[usize::from(BORDER_COLOUR)], 3);
            for (y, line) in board.picture().iter().take(16).enumerate() {
                let bits = GROM[33 * 8 + y / 2];
                let expected = [0, 1, 2, 3, 4, 5, 6, 7].map(|x| {
                    let lit = bits & (0x80 >> x) != 0;
                    if lit { 7 } else { 1 }
                });
                assert_eq!(line[..8], expected, "{model:?} {video:?} line {y}");
            }
        }
    }
}

#[test]
fn the_header_can_skip_the_title_and_choose_the_other_mode() {
    let mut program = words();
    program[0xc] = 0;
    program[0xd] = 3;
    program[0xe] = 1;
    // The program returns at once.
    program[0x20] = 0x00af;
    let mut machine = start(BoardProfile::default(), Some(plug(program)));
    run_until(&mut machine, START);
    let board = machine.board();
    assert_eq!(board.stic().mode, Mode::ForegroundBackground);
    assert_eq!(board.stic().raw[0x32], 3);
    assert_eq!(board.ram().read_system(0x64), 0);
    run_until(&mut machine, PARKED);
    assert!(machine.cpu().registers().interrupt_enable);
}

#[test]
fn a_console_without_a_cartridge_parks_with_interrupts_on() {
    let mut machine = start(BoardProfile::default(), None);
    run_until(&mut machine, PARKED);
    let end = machine.board().cycles() + 3 * FRAME;
    while machine.board().cycles() < end {
        machine.step();
    }
    assert!(!machine.cpu().halted());
    let registers = machine.cpu().registers();
    assert!(registers.interrupt_enable);
    assert!((0x02f1..0x0300).contains(&registers.r[6]));
}

#[test]
fn boot_rom_starts_before_the_header_is_read() {
    let segment = |image_offset, start: u16, end| RomSegment {
        image_offset,
        start,
        end,
        width: Width::Ten,
        page: None,
    };
    // A HLT is not a program, so the second socket is tried after it.
    for (first, second, entry) in [
        (0x0017, 0x0017, 0x7000),
        (0, 0x0017, 0x4800),
        (0, 0, TITLE_CODE),
    ] {
        let mut image = words();
        let header = image.len();
        image.extend([first, second]);
        let at = u32::try_from(header).unwrap();
        let last = 0x5000 + u16::try_from(header - 1).unwrap();
        let map = MapDescription {
            rom: vec![
                segment(0, 0x5000, last),
                segment(at, 0x7000, 0x7000),
                segment(at + 1, 0x4800, 0x4800),
            ],
            ..MapDescription::default()
        };
        let cartridge = Cartridge::new(map, image.into_boxed_slice()).unwrap();
        let mut machine = start(BoardProfile::default(), Some(cartridge));
        run_until(&mut machine, entry);
        assert!(!machine.cpu().registers().interrupt_enable);
        assert_eq!(machine.cpu().registers().r[6], 0x02f1);
        let title = machine.board().ram().read_system(0x64);
        assert_eq!(title != 0, entry == TITLE_CODE);
    }
}

#[test]
fn a_reset_in_the_middle_of_a_game_starts_it_again() {
    // The handler also writes its count to a colour and to graphics RAM.
    let mut program = words();
    program[0x47..0x4f].copy_from_slice(&[
        0x0240, 0x0028, // MVO R0, $0028
        0x0001, // SDBD
        0x02bc, 0x0000, 0x0038, // MVII #$3800, R4
        0x0260, // MVO@ R0, R4
        0x00af, // MOVR R5, R7
    ]);
    let mut machine = start(BoardProfile::default(), Some(plug(program)));
    run_until(&mut machine, START);
    let deadline = machine.board().cycles() + 10 * FRAME;
    while machine.board().ram().read_system(0x151) < 3 {
        assert!(machine.board().cycles() < deadline, "no interrupts");
        machine.step();
    }
    // Back in the loop, with the picture on: the STIC takes no writes until
    // an interrupt is acknowledged.
    run_until(&mut machine, 0x5030);
    let end = machine.board().cycles() + FRAME / 2;
    while machine.board().cycles() < end {
        machine.step();
    }
    assert!(machine.board().frame().enabled);
    assert_eq!(machine.board().stic().raw[0x28], 3);
    assert_eq!(machine.board().scalars().gram[0], 3);
    machine.reset();
    run_until(&mut machine, TITLE_CODE);
    let board = machine.board();
    assert_eq!(machine.cpu().registers().r[6], 0x02f1);
    assert_eq!(board.ram().read_system(0x151), 0);
    assert_eq!(board.scalars().gram[0], 0);
    assert_eq!(board.stic().raw[0x28..=0x2c], [1, 1, 1, 1, 3]);
    run_until(&mut machine, START);
}

fn system(firmware: Firmware) -> System<Intellivision> {
    let profile = BoardProfile::default();
    Intellivision::power_on(profile, firmware, Some(plug(words())), NonZeroU64::MIN).unwrap()
}

#[test]
fn a_run_on_open_firmware_repeats_and_its_state_stays_with_it() {
    let open = || system(Firmware::open(Model::MasterComponent, None));
    let end = 9 * FRAME;
    let mut whole = open();
    let cold = hash(&mut whole);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    // In the start-up code and in the program.
    for cut in [2 * FRAME + 77, 7 * FRAME + 77] {
        let mut saved = open();
        run_to(&mut saved, cut);
        let file = save_file(&saved);
        let mut fresh = open();
        load_file(&mut fresh, &file).unwrap();
        for system in [&mut saved, &mut fresh] {
            run_to(system, end);
            assert_eq!(hash(system), expected, "{cut}");
        }

        // Other images are another launch, in either socket.
        for (executive, grom) in [(1, 0), (0, 1)] {
            let mut other = Firmware::open(Model::MasterComponent, None);
            other.executive[0xfff] ^= executive;
            other.grom[0x7ff] ^= grom;
            assert!(load_file(&mut system(other), &file).is_err());
        }
    }
    let mut cycled = Intellivision::power_cycle(&whole, NonZeroU64::MIN).unwrap();
    assert!(cycled.machine().board().firmware().is_open());
    assert_eq!(hash(&mut cycled), cold);
}

#[test]
fn one_open_image_is_enough_to_be_open() {
    let own = vec![0x5a; 2048].into_boxed_slice();
    let mixed = Firmware::open(Model::MasterComponent, Some(own.clone()));
    assert_eq!(*mixed.executive, EXECUTIVE);
    assert_eq!(mixed.grom, own);
    assert!(mixed.is_open());
    let mut other = Firmware::open(Model::MasterComponent, None);
    other.executive[0] ^= 1;
    assert!(other.is_open());
    other.grom[0] ^= 1;
    assert!(!other.is_open());
}
