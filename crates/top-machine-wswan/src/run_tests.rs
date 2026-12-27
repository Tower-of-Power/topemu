// SPDX-License-Identifier: MPL-2.0
//! The console on the kernel: runs, cuts, saved states and host access
//! (ADR-0051, acceptance tests).

extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use core::num::NonZeroU64;

use top_core::{Play, RunOutcome, System};
use top_state::{
    StateHash,
    file::{Directory, LoadReport},
};
use top_time::Time;
use top_wswan::{eeprom::Part, timing};

use crate::{
    Button, Cartridge, Held, Machine, Mapper, Model, PowerOnError, SaveType, TICKS_PER_CLOCK,
    Wswan, WswanExt,
};

mod programs;

const LINE: u64 = 1_024;
const FRAME: u64 = 159 * LINE;
const ROM_BYTES: usize = 0x8_0000;
const HANDLER: usize = 0x400;

/// `MOV AL, value; OUT port, AL`.
pub(crate) fn out(writes: &[(u8, u8)]) -> Vec<u8> {
    let codes = writes.iter();
    codes
        .flat_map(|&(port, value)| [0xB0, value, 0xE6, port])
        .collect()
}

/// An image that starts `program` at its last bank, `F000:0000`.
pub(crate) fn image(program: &[u8]) -> Box<[u8]> {
    let mut rom: Vec<u8> = (0..ROM_BYTES).map(|at| (at >> 7 ^ at) as u8).collect();
    let bank = ROM_BYTES - 0x1_0000;
    rom[bank..bank + program.len()].copy_from_slice(program);
    // PUSH AX; acknowledge everything; INC WORD [0x0202]; POP AX; IRET.
    let handler = [
        &[0x50][..],
        &out(&[(0xB6, 0xFF)]),
        &[0xFF, 0x06, 0x02, 0x02, 0x58, 0xCF],
    ]
    .concat();
    rom[bank + HANDLER..][..handler.len()].copy_from_slice(&handler);
    let start = ROM_BYTES - 16;
    rom[start..start + 5].copy_from_slice(&[0xEA, 0x00, 0x00, 0x00, 0xF0]);
    // The 16-bit bus without a wait state.
    rom[start + 12] = 0x04;
    rom.into_boxed_slice()
}

/// Picture, sound with its DMA, both timers, interrupts, a general DMA of
/// more than four lines, string instructions and `HLT`, for ever.
fn busy() -> Vec<u8> {
    let vector = |at: u8| {
        let [low, high] = (HANDLER as u16).to_le_bytes();
        [
            0xC7,
            0x06,
            at,
            0x01,
            low,
            high, // MOV WORD [0x0100 + at], HANDLER
            0xC7,
            0x06,
            at + 2,
            0x01,
            0x00,
            0xF0, // MOV WORD [0x0102 + at], 0xF000
        ]
    };
    let setup = [
        &[0x31, 0xC0, 0x8E, 0xD8][..], // XOR AX, AX; MOV DS, AX
        &vector(0x14),
        &vector(0x18),
        &vector(0x1C),
        // The top row of tile 0 has colour 1: MOV WORD [0x2000], 0x00FF.
        &[0xC7, 0x06, 0x00, 0x20, 0xFF, 0x00],
        &out(&[
            (0x60, 0x80),
            (0x01, 0x23),
            (0x07, 0x21),
            (0x04, 0x08),
            (0x06, 0x10),
            (0x00, 0x07),
            (0x14, 0x01),
            (0x1C, 0x50),
            (0x20, 0x10),
            // The wave of channel 1 is at 0x0200, where the counters are.
            (0x8F, 0x08),
            (0x80, 0x55),
            (0x81, 0x06),
            (0x88, 0xF7),
            (0x89, 0x80),
            (0x90, 0x21),
            (0x91, 0x0F),
            (0x94, 0x0F),
            (0x4C, 0x08),
            (0x4F, 0x01),
            (0x52, 0x8A),
            (0xB0, 0x40),
            (0xB2, 0xE0),
            (0xA4, 0x05),
            (0xA6, 0x01),
            (0xA2, 0x0F),
        ]),
        // With the colour mode on: MOV WORD [0xFE02], 0x0123.
        &[0xC7, 0x06, 0x02, 0xFE, 0x23, 0x01],
    ]
    .concat();
    let round = [
        out(&[
            (0x41, 0x01),
            (0x40, 0x00),
            (0x42, 0x08),
            (0x44, 0x00),
            (0x45, 0x40),
            (0x46, 0x00),
            (0x47, 0x04),
            (0x48, 0x80),
        ]),
        vec![
            0xB8, 0x00, 0x10, 0x8E, 0xC0, // MOV AX, 0x1000; MOV ES, AX
            0xBE, 0x00, 0x02, 0x31, 0xFF, // MOV SI, 0x0200; XOR DI, DI
            0xB9, 0x40, 0x00, 0xF3, 0xA5, // MOV CX, 0x40; REP MOVSW
            0xFB, 0xF4, // STI; HLT
            0xFF, 0x06, 0x00, 0x02, // INC WORD [0x0200]
            0xA0, 0x00, 0x02, // MOV AL, [0x0200]
            0xE6, 0x10, 0xE6, 0x01, // OUT 0x10, AL; OUT 0x01, AL
        ],
    ]
    .concat();
    let back = -(i16::try_from(round.len()).unwrap() + 3);
    let [low, high] = back.to_le_bytes();
    [&setup[..], &round, &[0xE9, low, high]].concat()
}

fn ram(bytes: u32) -> SaveType {
    SaveType::Ram { bytes }
}

pub(crate) fn busy_slot() -> Cartridge {
    Cartridge::new(image(&busy()), Mapper::Bandai2003, ram(0x8000))
}

pub(crate) fn power_on(model: Model, cartridge: Cartridge) -> System<Wswan> {
    Wswan::power_on(model, cartridge, None, NonZeroU64::MIN).unwrap()
}

fn run_to(system: &mut System<Wswan>, tick: u64) {
    let mut recovery = system.slot();
    let at = Time::ngp(tick);
    assert_eq!(
        system.run_until(&mut Play, at, &mut recovery),
        RunOutcome::Reached(at)
    );
    assert_eq!(system.cut(), at);
}

fn hash(system: &mut System<Wswan>) -> StateHash {
    let (mut scratch, mut cache) = system.hash_tools();
    system.state_hash(&mut scratch, &mut cache).unwrap()
}

pub(crate) fn file(system: &System<Wswan>) -> Vec<u8> {
    let mut scratch = system.state_scratch();
    let (bytes, _) = system.wswan_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; bytes];
    let length = system
        .wswan_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    file.truncate(length);
    file
}

pub(crate) fn load(
    system: &mut System<Wswan>,
    file: &[u8],
) -> Result<LoadReport, top_state::file::Error> {
    let mut scratch = system.state_scratch();
    let (_, entries) = system.wswan_file_requirements(&mut scratch).unwrap();
    system.wswan_load_file(file, &mut scratch, &mut Directory::new(entries))
}

/// The kernel run gives the memory, picture, registers and samples of the
/// plain loop.
#[test]
fn kernel_run_matches_the_plain_loop() {
    for model in [Model::Aswan, Model::Sphinx, Model::Sphinx2] {
        let mut plain = Machine::new(model, busy_slot(), None);
        while plain.clock() * TICKS_PER_CLOCK < FRAME {
            plain.step();
        }
        let mut system = power_on(model, busy_slot());
        run_to(&mut system, FRAME);
        let machine = system.machine();
        assert_eq!(machine.scalars(), plain.scalars());
        assert_eq!(machine.board.ram.bytes(), plain.board.ram.bytes());
        assert_eq!(machine.board.picture.bytes(), plain.board.picture.bytes());
        let samples = plain.board.sound.samples();
        assert!(samples.iter().any(|&sample| sample != samples[0]));
        // A run hands its samples out.
        assert!(machine.board.sound.samples().is_empty());
        // The program went round, and took its interrupts.
        let words = &plain.board.ram.bytes()[0x200..0x204];
        assert!(words[0] > 1 && words[2] > 1, "{words:?}");
        assert_ne!(plain.board.cartridge.save.bytes()[..4], [0; 4]);
    }
}

/// A frame at power-on is 162,816 ticks. The first field has no line before
/// line 0, and short frames give short fields.
#[test]
fn fields_end_with_their_picture() {
    let field_after = |writes: &[(u8, u8)], tick| {
        let program = [out(writes), vec![0xFA, 0xF4]].concat();
        let cartridge = Cartridge::new(image(&program), Mapper::Bandai2001, SaveType::None);
        let mut system = power_on(Model::Aswan, cartridge);
        run_to(&mut system, tick);
        system.machine().field_start().edge
    };
    assert_eq!(FRAME, 162_816);
    let first = 145 * LINE;
    for (tick, end) in [
        (first - 4, 0),
        (first, first),
        (first + FRAME, first + FRAME),
    ] {
        assert_eq!(field_after(&[], tick), end);
    }
    // 101 lines, then a line at a time.
    assert_eq!(field_after(&[(0x16, 100)], 250 * LINE), 202 * LINE);
    assert_eq!(field_after(&[(0x16, 0)], 250 * LINE), 250 * LINE);
}

/// Stopped at every step boundary, the run is the same run. The cuts fall
/// inside string instructions, transfers, `HLT` and sound samples.
#[test]
fn a_run_stopped_at_every_step_is_the_same_run() {
    let (from, to) = (140 * LINE, 160 * LINE);
    let mut whole = power_on(Model::Sphinx, busy_slot());
    run_to(&mut whole, to);
    let mut system = power_on(Model::Sphinx, busy_slot());
    run_to(&mut system, from);
    let (mut halted, mut strings, mut transfers) = (0, 0, 0);
    while system.machine().now().edge < to {
        let machine = system.machine();
        halted += u32::from(machine.cpu.halted);
        strings += u32::from(machine.cpu.repeat_length != 0);
        transfers += u32::from(machine.board.transferring());
        let next = machine.now().edge + 1;
        run_to(&mut system, next.min(to));
    }
    run_to(&mut system, to);
    assert!(halted > 100 && strings > 60 && transfers > 500);
    assert_eq!(hash(&mut system), hash(&mut whole));
}

/// Saves at a cut, by slot and by file, and compares both continuations with
/// the run that never stopped.
fn check_cuts(model: Model, slot: impl Fn() -> Cartridge, cuts: &[u64], end: u64) {
    let mut whole = power_on(model, slot());
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    for &cut in cuts {
        let mut system = power_on(model, slot());
        run_to(&mut system, cut);
        let at_cut = hash(&mut system);
        let mut state = system.slot();
        system.save(&mut state).unwrap();
        let bytes = file(&system);
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "stopped at {cut}");

        system.load(&mut state).unwrap();
        assert_eq!(system.cut(), Time::ngp(cut));
        assert_eq!(hash(&mut system), at_cut);
        run_to(&mut system, end);
        assert_eq!(hash(&mut system), expected, "slot at {cut}");

        let mut fresh = power_on(model, slot());
        load(&mut fresh, &bytes).unwrap();
        assert_eq!(hash(&mut fresh), at_cut);
        run_to(&mut fresh, end);
        assert_eq!(hash(&mut fresh), expected, "file at {cut}");
    }
}

#[test]
fn a_restored_run_is_the_same_run() {
    let cuts: Vec<u64> = (0..24).map(|step| step * 9_973).collect();
    for model in [Model::Aswan, Model::Sphinx] {
        check_cuts(model, busy_slot, &cuts, 2 * FRAME);
    }
}

/// Every kind of board, with a clock transfer and a flash command in
/// progress at the cuts.
#[test]
fn every_board_is_restored() {
    // Reads the clock without end, and writes the EEPROM where there is one.
    let program = [
        out(&[
            (0xC6, 0x30),
            (0xC7, 0x01),
            (0xC8, 0x40),
            (0xC4, 0x34),
            (0xC6, 0x42),
            (0xC8, 0x20),
        ]),
        out(&[(0xCA, 0x15)]),
        vec![0xE4, 0xCB, 0xE4, 0xCA, 0xA8, 0x10, 0x75, 0xF8], // IN; IN; TEST; JNZ
        vec![0xEB, 0xF2],                                     // JMP to the command
    ]
    .concat();
    let cuts: Vec<u64> = (1..12).map(|step| step * 333).collect();
    for mapper in [Mapper::Bandai2001, Mapper::Bandai2003] {
        for save in [
            SaveType::None,
            ram(0x8000),
            ram(0x8_0000),
            SaveType::Eeprom(Part::C46),
            SaveType::Eeprom(Part::C76),
            SaveType::Eeprom(Part::C86),
        ] {
            let slot = || Cartridge::new(image(&program), mapper, save);
            check_cuts(Model::Aswan, slot, &cuts, 20 * LINE);
        }
    }

    // MOV AX, 0x1000; MOV DS, AX; then the commands through the save window.
    let store = |address: u16, value: u8| {
        let [low, high] = address.to_le_bytes();
        [0xC6, 0x06, low, high, value]
    };
    let command = |last: (u16, u8)| {
        [
            store(0xAAA, 0xAA),
            store(0x555, 0x55),
            store(last.0, last.1),
        ]
        .concat()
    };
    let program = [
        out(&[(0xCE, 0x01), (0xC1, 0x00)]),
        vec![0xB8, 0x00, 0x10, 0x8E, 0xD8],
        command((0xAAA, 0xA0)),
        store(0x1234, 0x00).to_vec(),
        vec![0xB9, 0x20, 0x00, 0xE2, 0xFE], // MOV CX, 0x20; LOOP to itself
        command((0xAAA, 0x80)),
        command((0x0000, 0x30)),
        vec![0xA0, 0x00, 0x00, 0xEB, 0xFB], // MOV AL, [0]; JMP back to it
    ]
    .concat();
    let slot = || {
        let mut cartridge = Cartridge::new(image(&program), Mapper::Bandai2003, ram(0x8000));
        assert!(cartridge.fit_flash(0));
        cartridge
    };
    let cuts: Vec<u64> = (1..40).map(|step| step * 101).collect();
    check_cuts(Model::Sphinx, slot, &cuts, 20 * LINE);
    let mut system = power_on(Model::Sphinx, slot());
    run_to(&mut system, 20 * LINE);
    let cartridge = &system.machine().board.cartridge;
    assert_eq!(cartridge.rom()[0x1234], 0);
    assert!(!cartridge.flash.as_ref().unwrap().0.is_quiet());
}

/// A state is refused on another model, cartridge, board or boot ROM.
#[test]
fn a_state_belongs_to_its_launch() {
    let program = [0xEB, 0xFE];
    let slot = |mapper, save| Cartridge::new(image(&program), mapper, save);
    let stock = || slot(Mapper::Bandai2003, ram(0x8000));
    let mut system = power_on(Model::Sphinx, stock());
    run_to(&mut system, 10 * LINE);
    let bytes = file(&system);
    assert!(load(&mut power_on(Model::Sphinx, stock()), &bytes).is_ok());

    let mut flash = stock();
    assert!(flash.fit_flash(0));
    let mut no_clock = stock();
    no_clock.rtc.clock = None;
    let other = Cartridge::new(image(&[0xEB, 0xFD]), Mapper::Bandai2003, ram(0x8000));
    let boot = vec![0; 0x2000].into_boxed_slice();
    let with_boot = Wswan::power_on(Model::Sphinx, stock(), Some(boot), NonZeroU64::MIN);
    let others = vec![
        power_on(Model::Sphinx2, stock()),
        power_on(Model::Sphinx, slot(Mapper::Bandai2001, ram(0x8000))),
        power_on(Model::Sphinx, slot(Mapper::Bandai2003, ram(0x2_0000))),
        power_on(
            Model::Sphinx,
            slot(Mapper::Bandai2003, SaveType::Eeprom(Part::C46)),
        ),
        power_on(Model::Sphinx, flash),
        power_on(Model::Sphinx, no_clock),
        power_on(Model::Sphinx, other),
        with_boot.unwrap(),
    ];
    for (index, mut other) in others.into_iter().enumerate() {
        let before = hash(&mut other);
        assert!(load(&mut other, &bytes).is_err(), "launch {index}");
        assert_eq!(hash(&mut other), before);
    }
    let short = Some(vec![0; 0x1000].into_boxed_slice());
    let refused = Wswan::power_on(Model::Sphinx, stock(), short, NonZeroU64::MIN);
    assert_eq!(refused.err(), Some(PowerOnError::BootRom));
}

/// Host input is in place at the next step, and a reset is a new start that
/// keeps what a battery keeps.
#[test]
fn inputs_and_reset_at_a_cut() {
    let model = Model::Sphinx;
    let mut system = power_on(model, busy_slot());
    run_to(&mut system, FRAME + 77);
    let mut held = Held::default();
    held.set(Button::X1, true);
    system.wswan_set_keys(held).unwrap();
    system.wswan_set_headphones(false).unwrap();
    system.wswan_sound_button().unwrap();
    assert_eq!(system.machine().board.held, held);
    let save = system.machine().board.cartridge.save.bytes().to_vec();
    let clock = system.machine().board.cartridge.rtc.clock;
    system.wswan_reset().unwrap();

    let machine = system.machine();
    assert!(machine.now().edge >= FRAME + 77);
    assert_eq!(machine.field_start(), machine.now());
    assert_eq!(machine.board.held, held);
    assert!(!machine.board.sound.headphones);
    assert_eq!(machine.board.cartridge.save.bytes(), save);
    assert_eq!(machine.board.cartridge.rtc.clock, clock);
    let fresh = Machine::new(model, busy_slot(), None);
    assert_eq!(machine.cpu, fresh.cpu);
    assert_eq!(machine.board.ram.bytes(), fresh.board.ram.bytes());
    assert_eq!(machine.board.picture.bytes(), fresh.board.picture.bytes());
    assert_eq!(machine.board.ports, fresh.board.ports);
    // The program starts again.
    let start = machine.clock();
    run_to(&mut system, 3 * FRAME);
    let machine = system.machine();
    assert!(machine.board.ram.bytes()[0x200] > 1);
    let lines = (machine.clock() - start) / u64::from(timing::CLOCKS_PER_LINE);
    assert_eq!(u64::from(machine.board.line), lines % 159);
}

#[test]
fn wswan_power_cycle_does_not_count_the_elapsed_clock_twice() {
    let cart = Cartridge::new(image(&[0xf4]), Mapper::Bandai2003, SaveType::None);
    let mut system = power_on(Model::Sphinx, cart);
    run_to(&mut system, FRAME + 17);
    system.wswan_reset().unwrap();
    run_to(&mut system, 2 * FRAME);
    let machine = system.machine();
    let chip = machine.board.cartridge.rtc.clock.unwrap();
    assert_eq!(chip.phase(), machine.clock());
}

/// A KARNAK cartridge running extended banks, timer IRQs and ADPCM nibbles
/// round-trips identically through slot and file savestates, and rejects
/// cross-mapper loads onto Bandai 2001 or 2003.
#[test]
fn karnak_savestate_round_trip_and_cross_mapper_refusal() {
    let [hlo, hhi] = (HANDLER as u16).to_le_bytes();
    let program = [
        // Set DS = 0 and install vector 0x42 (Source::Cartridge) -> F000:HANDLER.
        vec![
            0x31, 0xC0, 0x8E, 0xD8, // XOR AX, AX; MOV DS, AX
            0xC7, 0x06, 0x08, 0x01, hlo, hhi, // MOV WORD [0x0108], HANDLER
            0xC7, 0x06, 0x0A, 0x01, 0x00, 0xF0, // MOV WORD [0x010A], 0xF000
        ],
        // Switch wide ROM0 bank 0x102, enable Cartridge IRQ, start KARNAK timer
        // (period 3 -> 8 cartridge clocks = 64 CPU clocks).
        out(&[
            (0xD2, 0x02),
            (0xD3, 0x01),
            (0xB0, 0x40),
            (0xB2, 0x04),
            (0xD6, 0x83),
        ]),
        vec![
            0xFB, // STI
            0xB0, 0x73, // MOV AL, 0x73
            0xE6, 0xD8, // OUT 0xD8, AL
            0xE4, 0xD9, // IN AL, 0xD9
            0xA2, 0x10, 0x02, // MOV [0x0210], AL
            0xEB, 0xF5, // JMP back to MOV AL, 0x73
        ],
    ]
    .concat();
    let rom = image(&program);
    let cuts: Vec<u64> = (1..10).map(|step| step * 277).collect();
    let slot = || Cartridge::new(rom.clone(), Mapper::Karnak, ram(0x8000));
    check_cuts(Model::Aswan, slot, &cuts, 8 * LINE);

    // Confirm the KARNAK timer ISR actually fired and cross-mapper loads fail.
    let mut karnak = power_on(Model::Aswan, slot());
    run_to(&mut karnak, 4 * LINE);
    assert!(karnak.machine().board.ram.bytes()[0x0202] > 0);
    let bytes = file(&karnak);
    for foreign_mapper in [Mapper::Bandai2001, Mapper::Bandai2003] {
        let mut other = power_on(
            Model::Aswan,
            Cartridge::new(rom.clone(), foreign_mapper, ram(0x8000)),
        );
        let before = hash(&mut other);
        assert!(load(&mut other, &bytes).is_err(), "{foreign_mapper:?}");
        assert_eq!(hash(&mut other), before);
    }
}
