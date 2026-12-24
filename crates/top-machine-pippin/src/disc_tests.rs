// SPDX-License-Identifier: MPL-2.0
//! A host at the registers of the SCSI controller.

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_pippin::map::{DmaChannel, IO_BASE, Interrupt};
use top_ppc::{Access, Size};
use top_state::{Slot, StateHash};

use super::*;
use crate::{
    Machine, Pippin,
    tests::{LOOP, Program, hash, run_to},
};

const BASE: u32 = IO_BASE + 0x1_8000;
const CHANNEL: u32 = IO_BASE + DmaChannel::ScsiFast.registers();
/// Where the DMA commands and the data are in memory.
const COMMANDS: u32 = 0x4000;
const DATA: u32 = 0x5000;

const ALL: u8 = interrupt::DONE | interrupt::EXCEPTION | interrupt::ERROR;
const GOOD: u8 = 0;
const CHECK: u8 = 2;

fn read(machine: &mut Machine, register: Register) -> u8 {
    let address = BASE + register as u32 * 0x10;
    let value = machine.board.read(address, Size::Byte, Access::Read);
    assert_eq!(machine.board.refusal, None);
    value.unwrap() as u8
}

fn write(machine: &mut Machine, register: Register, value: u8) {
    let address = BASE + register as u32 * 0x10;
    let done = machine.board.write(address, Size::Byte, value.into());
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

fn write_channel(machine: &mut Machine, offset: u32, value: u32) {
    let value = value.swap_bytes().into();
    let done = machine.board.write(CHANNEL + offset, Size::Word, value);
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

/// Whether nobody holds the bus, as the controller sees it. A reset closes
/// the way of the program to the register.
fn bus_is_free(machine: &mut Machine) -> bool {
    let offset = Register::BusStatus1 as u32 * 0x10;
    machine.board.disc.read(offset) == Some(0)
}

/// A machine that loops, with a channel program for 36 bytes in memory.
fn start() -> Machine {
    let mut program = Program::new();
    program
        .open_io()
        .commands(COMMANDS, &[[0x3000_0024, DATA, 0], [0x7000_0000, 0, 0]])
        .word(LOOP);
    let mut machine = program.machine();
    machine.run(500).unwrap();
    write(&mut machine, Register::InterruptMask, ALL);
    machine
}

/// Runs until the controller reports, and takes the report. With `cuts`,
/// every device comes to the present moment after each part, as at a cut.
fn wait(machine: &mut Machine, cuts: bool) -> u8 {
    let end = machine.clock() + 1_000_000;
    loop {
        machine.advance().unwrap();
        // Before the cut, which would show the report a part too early.
        if machine.board.disc.mesh.interrupt() {
            break;
        }
        if cuts {
            let now = machine.now().edge;
            machine.board.settle(now);
        }
        assert!(machine.clock() < end, "the controller does not report");
    }
    let report = read(machine, Register::Interrupt);
    write(machine, Register::Interrupt, report);
    report
}

fn step(machine: &mut Machine, sequence: u8, cuts: bool) {
    write(machine, Register::Sequence, sequence);
    assert_eq!(wait(machine, cuts), interrupt::DONE, "{sequence:#04x}");
}

fn count(machine: &mut Machine, count: u8) {
    write(machine, Register::CountHigh, 0);
    write(machine, Register::CountLow, count);
}

fn output(machine: &mut Machine, sequence: u8, bytes: &[u8], cuts: bool) {
    count(machine, bytes.len() as u8);
    write(machine, Register::Sequence, sequence);
    for &byte in bytes {
        write(machine, Register::Fifo, byte);
    }
    assert_eq!(wait(machine, cuts), interrupt::DONE);
}

/// Selects the drive and sends a command.
fn command(machine: &mut Machine, block: &[u8], cuts: bool) {
    step(machine, 1, cuts);
    write(machine, Register::Destination, NUMBER);
    step(machine, 0x22, cuts);
    output(machine, 7, &[0x80], cuts);
    output(machine, 3, block, cuts);
}

/// Takes the status, and lets the bus go after the last message.
fn finish(machine: &mut Machine, cuts: bool) -> u8 {
    let mut byte = |sequence| {
        count(machine, 1);
        step(machine, sequence, cuts);
        read(machine, Register::Fifo)
    };
    let (status, message) = (byte(4), byte(8));
    assert_eq!(message, 0);
    step(machine, 9, cuts);
    assert!(bus_is_free(machine));
    status
}

/// Key and additional codes of REQUEST SENSE, through the FIFO.
fn sense(machine: &mut Machine) -> [u8; 3] {
    command(machine, &[3, 0, 0, 0, 14, 0], false);
    count(machine, 14);
    step(machine, 6, false);
    let bytes: Vec<_> = (0..14).map(|_| read(machine, Register::Fifo)).collect();
    assert_eq!(finish(machine, false), GOOD);
    [bytes[2] & 15, bytes[12], bytes[13]]
}

/// INQUIRY with its data through channel 10.
fn inquire(machine: &mut Machine, cuts: bool) {
    command(machine, &[0x12, 0, 0, 0, 36, 0], cuts);
    write_channel(machine, dma::register::COMMAND, COMMANDS);
    write_channel(machine, dma::register::CONTROL, 0x8000_8000);
    count(machine, 36);
    step(machine, 0x86, cuts);
    assert_eq!(finish(machine, cuts), GOOD);
}

fn data(machine: &Machine) -> &[u8] {
    &machine.board().memory().ram().bytes()[DATA as usize..][..36]
}

#[test]
fn the_drive_names_itself_through_dma() {
    let mut machine = start();
    inquire(&mut machine, false);
    assert_eq!(data(&machine), PROFILE.inquiry);
    let channel = &machine.board().channels()[DmaChannel::ScsiFast as usize];
    // The channel has stopped behind its two commands.
    let status = channel.read(dma::register::STATUS).unwrap();
    assert_eq!(status & u32::from(dma::status::ACTIVE), 0);
}

#[test]
fn a_drive_without_a_disc_says_so() {
    let mut machine = start();
    // The reset comes first.
    for expected in [[6, 0x29, 0], [2, 0xB0, 0], [2, 0xB0, 0]] {
        command(&mut machine, &[0; 6], false);
        assert_eq!(finish(&mut machine, false), CHECK);
        assert_eq!(sense(&mut machine), expected);
    }
    // An eject has nothing to do, and leaves nothing behind for a later disc.
    command(&mut machine, &[0x1B, 0, 0, 0, 2, 0], false);
    assert_eq!(finish(&mut machine, false), GOOD);
    assert!(!machine.board.disc.drive.take_eject());
}

#[test]
fn nobody_else_is_on_the_bus() {
    let mut machine = start();
    step(&mut machine, 1, false);
    write(&mut machine, Register::Destination, 0);
    write(&mut machine, Register::TimeOut, 1);
    write(&mut machine, Register::Sequence, 0x22);
    let from = machine.clock();
    let report = wait(&mut machine, false);
    assert_eq!(report, interrupt::DONE | interrupt::EXCEPTION);
    // 10 ms.
    let passed = machine.clock() - from;
    assert!((659_900..660_100).contains(&passed), "{passed}");
}

#[test]
fn a_report_reaches_the_interrupt_and_the_channel() {
    let mut machine = start();
    let lines = |machine: &Machine| {
        let board = machine.board();
        let level = board.interrupts().read(0x2C).unwrap() & Interrupt::ScsiFast.mask() != 0;
        let channel = &board.channels()[DmaChannel::ScsiFast as usize];
        let status = channel.read(dma::register::STATUS).unwrap();
        (level, status & 0xE0)
    };
    assert_eq!(lines(&machine), (false, 0xE0));
    write(&mut machine, Register::Sequence, 1);
    machine.run(300).unwrap();
    assert_eq!(lines(&machine), (true, 0xC0));
    // The mask holds the interrupt back and not the status.
    write(&mut machine, Register::InterruptMask, 0);
    assert_eq!(lines(&machine), (false, 0xC0));
    write(&mut machine, Register::InterruptMask, ALL);
    write(&mut machine, Register::Interrupt, interrupt::DONE);
    assert_eq!(lines(&machine), (false, 0xE0));
    write(&mut machine, Register::Sequence, 0x42);
    assert_eq!(lines(&machine), (true, 0x40));
    machine.reset();
    assert_eq!(lines(&machine), (false, 0xE0));
}

#[test]
fn a_reset_ends_a_command() {
    let mut machine = start();
    command(&mut machine, &[0; 6], false);
    machine.reset();
    assert!(bus_is_free(&mut machine));
    assert_eq!(*machine.board().disc().controller(), Mesh::new(DISCRETE_ID));
    machine.run(500).unwrap();
    write(&mut machine, Register::InterruptMask, ALL);
    inquire(&mut machine, false);
    assert_eq!(data(&machine), PROFILE.inquiry);
}

#[test]
fn stopping_at_every_part_changes_nothing() {
    let run = |cuts| {
        let mut machine = start();
        inquire(&mut machine, cuts);
        let now = machine.now().edge;
        machine.board.settle(now);
        machine
    };
    let (whole, parts) = (run(false), run(true));
    assert_eq!(whole.clock(), parts.clock());
    let states = |machine: &Machine| -> [u64; 2] {
        let disc = machine.board().disc();
        [
            top_state::scalar_hash([0; 4], [0; 4], &disc.scalars()),
            top_state::scalar_hash([0; 4], [0; 4], &disc.drive.state()),
        ]
    };
    assert_eq!(states(&whole), states(&parts));
    assert_eq!(whole.board.channels, parts.board.channels);
    let lines = |machine: &Machine| machine.board.interrupts.read(0x2C);
    assert_eq!(lines(&whole), lines(&parts));
    assert_eq!(data(&whole), data(&parts));
    assert_eq!(whole.cpu(), parts.cpu());
}

/// The program of a console that selects the drive, sends it a command and
/// takes the status. The drive starts when the controller lets go of the last
/// byte of the command, which it does for the next sequence.
fn busy() -> Program {
    let mut program = Program::new();
    program.open_io();
    let store = |program: &mut Program, register: Register, value: u8| {
        program
            .set(30, BASE + register as u32 * 0x10)
            .set(31, value.into())
            // stb r31, 0(r30)
            .word(0x9BFE_0000);
    };
    let sequences: [(u8, u8, &[u8]); 5] = [
        (1, 0, &[]),
        (0x22, 0, &[]),
        (7, 1, &[0x80]),
        (3, 6, &[0; 6]),
        (4, 1, &[]),
    ];
    store(&mut program, Register::Destination, NUMBER);
    for (sequence, count, bytes) in sequences {
        store(&mut program, Register::CountLow, count);
        store(&mut program, Register::Sequence, sequence);
        for &byte in bytes {
            store(&mut program, Register::Fifo, byte);
        }
        program
            .set(1, BASE + Register::Interrupt as u32 * 0x10)
            // lbz r2, 0(r1); cmpwi r2, 0; beq -8
            .words(&[0x8841_0000, 0x2C02_0000, 0x4182_FFF8]);
        store(&mut program, Register::Interrupt, ALL);
    }
    program.word(LOOP);
    program
}

#[test]
fn a_cut_changes_nothing_inside_a_command() {
    let program = busy();
    let end = 16_000;
    let power_on = || Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap();
    let mut whole = power_on();
    run_to(&mut whole, end);
    let expected: StateHash = hash(&mut whole);
    let disc = whole.machine().board().disc();
    let view = disc.drive().view();
    let pc = whole.machine().cpu().reg.pc;
    assert_eq!(
        view.status,
        CHECK,
        "{view:?}, {:?}, {pc:#x}",
        disc.controller()
    );

    let mut parts = power_on();
    let mut first: Slot<Machine> = parts.slot();
    let mut kept: Slot<Machine> = parts.slot();
    parts.save(&mut first).unwrap();
    let mut clock = 0;
    while clock < end {
        clock = (clock + 1 + clock * 5 % 83).min(end);
        run_to(&mut parts, clock);
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    assert_eq!(hash(&mut parts), expected);
}
