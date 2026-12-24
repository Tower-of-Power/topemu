// SPDX-License-Identifier: MPL-2.0
//! A driver at the registers of the serial controller.

use core::num::NonZeroU64;

use top_core::System;
use top_pippin::map::{DmaChannel, IO_BASE, Interrupt};
use top_ppc::{Access, Size};
use top_scc8530::{RR0_RX_AVAILABLE, RR0_TX_EMPTY, RR1_ALL_SENT};
use top_state::Slot;

use super::*;
use crate::{
    Machine, Pippin,
    tests::{LOOP, Program, hash, run_to},
};

const BASE: u32 = IO_BASE + 0x1_3000;
const COMPACT: u32 = IO_BASE + 0x1_2000;
const B: u32 = BASE;
const A: u32 = BASE + 0x20;
/// The data port behind a control port.
const PORT: u32 = 0x10;
/// Where the DMA commands and the data are in memory.
const COMMANDS: u32 = 0x4000;
const DATA: u32 = 0x5000;

/// 57,600 bits a second: `RTxC` in the clock mode 64, 8 data bits, one stop bit.
const SET_UP: [(u8, u8); 4] = [(4, 0xC4), (11, 0), (3, 0xC1), (5, 0x68)];
/// Ticks of a character with its start and stop bit: 640 clocks of `RTxC`.
const CHARACTER: u64 = 640 * LINE.ticks / LINE.clocks;

fn read(machine: &mut Machine, address: u32) -> u8 {
    let value = machine.board.read(address, Size::Byte, Access::Read);
    assert_eq!(machine.board.refusal, None);
    value.unwrap() as u8
}

fn write(machine: &mut Machine, address: u32, value: u8) {
    let done = machine.board.write(address, Size::Byte, value.into());
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

/// Reads a register of the chip through a control port.
fn status(machine: &mut Machine, port: u32, register: u8) -> u8 {
    write(machine, port, register);
    read(machine, port)
}

fn set(machine: &mut Machine, port: u32, register: u8, value: u8) {
    if register > 7 {
        write(machine, port, 0x08 | register & 7);
    } else {
        write(machine, port, register);
    }
    write(machine, port, value);
}

fn write_channel(machine: &mut Machine, channel: DmaChannel, offset: u32, value: u32) {
    let address = IO_BASE + channel.registers() + offset;
    let value = value.swap_bytes().into();
    let done = machine.board.write(address, Size::Word, value);
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

fn start(program: &mut Program) -> Machine {
    let mut machine = program.open_io().word(LOOP).machine();
    machine.run(500).unwrap();
    for port in [A, B] {
        for (register, value) in SET_UP {
            set(&mut machine, port, register, value);
        }
    }
    machine
}

/// The levels of the two serial interrupts, A first.
fn interrupts(machine: &Machine) -> [bool; 2] {
    let level = machine.board().interrupts().read(0x2C).unwrap();
    [Interrupt::SerialA, Interrupt::SerialB].map(|source| level & source.mask() != 0)
}

#[test]
fn both_layouts_reach_the_same_chip() {
    let mut machine = start(&mut Program::new());
    for (port, compact) in [(B, 0), (A, 2)] {
        set(&mut machine, port, 12, 0x5A);
        assert_eq!(
            status(&mut machine, COMPACT + compact, 0),
            RR0_TX_EMPTY | 0x40
        );
        write(&mut machine, COMPACT + compact, 0x0C);
        assert_eq!(read(&mut machine, COMPACT + compact), 0x5A);
        // The data ports.
        write(&mut machine, port + PORT, 1);
        write(&mut machine, COMPACT + 4 + compact, 2);
        assert_eq!(status(&mut machine, port, 0) & RR0_TX_EMPTY, 0);
    }
    write(&mut machine, BASE + 0x40, 0xFF);
    assert_eq!(read(&mut machine, COMPACT + 8), 0x10);
    assert_eq!(read(&mut machine, COMPACT + 10), 0);
    write(&mut machine, COMPACT + 0x80, 0xFF);
    assert_eq!(read(&mut machine, BASE + 0x80), 0x3F);
}

#[test]
fn a_register_that_no_source_describes_is_refused() {
    for (address, size) in [
        (BASE + 0x60, Size::Byte),
        (BASE + 0xC0, Size::Byte),
        (BASE + 0x101, Size::Byte),
        (COMPACT + 0x0C, Size::Byte),
        (COMPACT + 0x100, Size::Byte),
        (BASE, Size::Half),
    ] {
        let mut machine = start(&mut Program::new());
        let read = machine.board.read(address, size, Access::Read);
        assert_eq!(read, Ok(0));
        let refusal = machine.board.refusal.take().unwrap();
        let expected = "Pippin serial controller register is not modelled";
        assert_eq!(refusal.evidence(), expected, "{address:#x}");
        machine.board.write(address, size, 0).unwrap();
        assert_eq!(machine.board.refusal.unwrap().evidence(), expected);
    }
}

#[test]
fn a_character_leaves_in_the_time_of_the_line() {
    let mut machine = start(&mut Program::new());
    let sent = |machine: &mut Machine| status(machine, A, 1) & RR1_ALL_SENT != 0;
    assert!(sent(&mut machine));
    let from = machine.board.now;
    write(&mut machine, A + PORT, 0x55);
    while !sent(&mut machine) {
        machine.advance().unwrap();
        assert!(machine.board.now < from + 2 * CHARACTER);
    }
    let passed = machine.board.now - from;
    let late = passed.checked_sub(CHARACTER - LINE.ticks / LINE.clocks);
    assert!(late.is_some_and(|late| late < 10_000), "{passed}");
}

#[test]
fn each_channel_has_its_interrupt() {
    for (port, expected) in [(A, [true, false]), (B, [false, true])] {
        let mut machine = start(&mut Program::new());
        // Transmit interrupts, and the master enable.
        set(&mut machine, port, 1, 0x02);
        set(&mut machine, port, 9, 0x08);
        assert_eq!(interrupts(&machine), [false; 2]);
        write(&mut machine, port + PORT, 1);
        assert_eq!(interrupts(&machine), expected);
        // The program resets it, and the end of the second character brings
        // it back without an access.
        write(&mut machine, port + PORT, 2);
        assert_eq!(interrupts(&machine), [false; 2]);
        machine
            .run(3 * CHARACTER / PippinTimebase::CORE_CLOCK)
            .unwrap();
        assert_eq!(interrupts(&machine), expected);
        machine.reset();
        assert_eq!(interrupts(&machine), [false; 2]);
    }
}

#[test]
fn a_loop_through_dma_brings_the_characters_back() {
    let mut program = Program::new();
    program
        .open_io()
        .commands(COMMANDS, &[[0x1000_0008, DATA, 0], [0x7000_0000, 0, 0]])
        .commands(
            COMMANDS + 0x100,
            &[[0x3000_0008, DATA + 0x100, 0], [0x7000_0000, 0, 0]],
        )
        .store(DATA, 0x0123_4567)
        .store(DATA + 4, 0x89AB_CDEF);
    let mut machine = start(&mut program);
    // Local loopback, the transmit request on the DTR pin, and the receive
    // request on the other.
    set(&mut machine, A, 14, 0x14);
    set(&mut machine, A, 1, 0xE0);
    for (channel, commands) in [
        (DmaChannel::SerialAReceive, COMMANDS + 0x100),
        (DmaChannel::SerialATransmit, COMMANDS),
    ] {
        write_channel(&mut machine, channel, 0x0C, commands);
        write_channel(&mut machine, channel, 0, 0x8000_8000);
    }
    machine
        .run(7 * CHARACTER / PippinTimebase::CORE_CLOCK)
        .unwrap();
    let bytes = |machine: &Machine, at: u32| {
        let ram = machine.board().memory().ram().bytes();
        <[u8; 8]>::try_from(&ram[at as usize..at as usize + 8]).unwrap()
    };
    assert_ne!(bytes(&machine, DATA + 0x100), bytes(&machine, DATA));
    machine
        .run(2 * CHARACTER / PippinTimebase::CORE_CLOCK)
        .unwrap();
    assert_eq!(bytes(&machine, DATA + 0x100), bytes(&machine, DATA));
    assert_eq!(status(&mut machine, A, 0) & RR0_RX_AVAILABLE, 0);
}

#[test]
fn nobody_answers() {
    let mut machine = start(&mut Program::new());
    write(&mut machine, B + PORT, 0x55);
    machine
        .run(4 * CHARACTER / PippinTimebase::CORE_CLOCK)
        .unwrap();
    for port in [A, B] {
        // Buffer empty and underrun, and no line.
        assert_eq!(status(&mut machine, port, 0), RR0_TX_EMPTY | 0x40);
    }
}

#[test]
fn the_abort_detector_reports_at_once() {
    let mut machine = start(&mut Program::new());
    let bit = |machine: &Machine, channel: DmaChannel| {
        let status = machine.board().channels()[channel as usize].read(4);
        status.unwrap() & 0x20 != 0
    };
    for (start, channel, detected) in [
        (0x90, DmaChannel::SerialATransmit, 2),
        (0xA0, DmaChannel::SerialBTransmit, 1),
    ] {
        assert!(!bit(&machine, channel));
        write(&mut machine, BASE + start, 0xFF);
        assert_eq!(read(&mut machine, BASE + start), 1);
        assert_eq!(read(&mut machine, BASE + 0xB0), detected);
        assert!(bit(&machine, channel));
        write(&mut machine, BASE + start, 0);
        assert_eq!(read(&mut machine, BASE + 0xB0), 0);
        assert!(!bit(&machine, channel));
    }
}

#[test]
fn the_timer_counts_down_and_stops() {
    let mut machine = start(&mut Program::new());
    write(&mut machine, BASE + 0x100, 100);
    assert_eq!(read(&mut machine, BASE + 0x100), 100);
    // 50 counts of 918 kHz are 3,595 clocks of the processor.
    machine.run(3_600).unwrap();
    let half = read(&mut machine, BASE + 0x100);
    assert!((49..=51).contains(&half), "{half}");
    machine.run(10_000).unwrap();
    assert_eq!(read(&mut machine, BASE + 0x100), 0);
}

/// Stores a byte at an address.
fn store(program: &mut Program, address: u32, value: u8) {
    program
        .set(30, address)
        .set(31, value.into())
        // stb r31, 0(r30)
        .word(0x9BFE_0000);
}

/// Stores a value in a register of channel A.
fn store_register(program: &mut Program, register: u8, value: u8) {
    let high = if register > 7 { 0x08 } else { 0 };
    store(program, A, high | (register & 7));
    store(program, A, value);
}

/// The program of a console that sends characters and waits for each.
fn sending() -> Program {
    let mut program = Program::new();
    program.open_io();
    // One bit for each clock of RTxC.
    for (register, value) in [
        (4, 0x04),
        (11, 0),
        (3, 0xC1),
        (5, 0x68),
        (1, 0x02),
        (9, 0x08),
    ] {
        store_register(&mut program, register, value);
    }
    for value in [0x12, 0x34, 0x56] {
        store(&mut program, A + PORT, value);
        program
            .set(1, A)
            // lbz r2, 0(r1); andi. r2, r2, 4; beq -8
            .words(&[0x8841_0000, 0x7042_0004, 0x4182_FFF8]);
    }
    program.word(LOOP);
    program
}

/// The program of a console that sends one character through the rate
/// generator, 8 clocks of PCLK for each bit, and writes `divisor` in the middle
/// of it.
fn dividing(divisor: u8) -> Program {
    let mut program = Program::new();
    program.open_io();
    for (register, value) in [
        (4, 0x04),
        (11, 0x10),
        (12, 2),
        (13, 0),
        (14, 3),
        (3, 0xC1),
        (5, 0x68),
    ] {
        store_register(&mut program, register, value);
    }
    store(&mut program, A + PORT, 0x55);
    // mtctr r1; bdnz .
    program.set(1, 200).words(&[0x7C29_03A6, 0x4200_0000]);
    store_register(&mut program, 12, divisor);
    program.word(LOOP);
    program
}

fn power_on(program: &Program) -> System<Pippin> {
    Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap()
}

/// Runs a program to a core clock, whole and in many parts with a saved state
/// between them, and compares. Gives the whole run.
fn whole_and_in_parts(program: &Program, end: u64) -> System<Pippin> {
    let mut whole = power_on(program);
    run_to(&mut whole, end);
    let expected = hash(&mut whole);

    let mut parts = power_on(program);
    let mut first: Slot<Machine> = parts.slot();
    let mut kept: Slot<Machine> = parts.slot();
    parts.save(&mut first).unwrap();
    let mut clock = 0;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 23).min(end);
        run_to(&mut parts, clock);
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert_eq!(hash(&mut parts), expected);
    whole
}

#[test]
fn a_cut_changes_nothing_inside_a_character() {
    let whole = whole_and_in_parts(&sending(), 1_600);
    let chip = whole.machine().board().serial().chip();
    assert_eq!(chip.channels[CHANNEL_A].transmitter.shift, 0x56);
    assert!(chip.interrupt());
}

#[test]
fn a_new_divisor_inside_a_character_counts_the_same_after_a_cut() {
    // Half the time for each bit that is left, against the same time.
    let end = 1_400;
    for (divisor, leaves) in [(0, true), (2, false)] {
        let whole = whole_and_in_parts(&dividing(divisor), end);
        let chip = whole.machine().board().serial().chip();
        let transmitter = chip.channels[CHANNEL_A].transmitter;
        assert_eq!(transmitter.shift, 0x55);
        assert_eq!(transmitter.phase == 0, leaves, "{transmitter:?}");
    }
}

#[test]
fn an_impossible_state_is_refused() {
    let good = SerialScalars::new();
    assert!(good.is_valid(0));
    // A character on the line that has no clock left would never go.
    let mut stuck = good;
    stuck.chip.channels[CHANNEL_B].transmitter.phase = 1;
    let bad = [
        stuck,
        SerialScalars { at: 1, ..good },
        SerialScalars {
            timer_at: 1,
            ..good
        },
        SerialScalars {
            enhancement: [0, 1],
            ..good
        },
        SerialScalars {
            recovery: 0x40,
            ..good
        },
    ];
    assert!(bad.iter().all(|state| !state.is_valid(0)));
}
