// SPDX-License-Identifier: MPL-2.0
//! Synthetic reset vectors and program words. Bus tests use an idle pipe
//! and open transfers directly. Execution tests supply their own program.

use alloc::{boxed::Box, vec};

use top_aga::regs::Reg;
use top_cd32::firmware::ROM_BYTES;
use top_m68020::bus::{BusUnit, FC_SUPERVISOR_DATA, PURPOSE_PREFETCH, Transfer};
use top_m68020::ea::Size;

use crate::machine::E_CLOCK;
use crate::slot;
use crate::{Launch, Machine, Standard};

/// The start address in the ROM of [`launch`].
pub(crate) const START: u32 = 0x00F8_0100;
/// The initial stack pointer in it.
pub(crate) const STACK: u32 = 0x0010_0000;
/// The first long words of its program.
pub(crate) const PROGRAM: [u32; 2] = [0x4E71_1234, 0x5678_9ABC];
/// The first custom register for the processor.
pub(crate) const CUSTOM: u32 = 0x00DF_F000;

pub(crate) fn launch(standard: Standard) -> Launch {
    let rom = |longs: &[(usize, u32)]| -> Box<[u8]> {
        let mut rom = vec![0; ROM_BYTES];
        for &(at, long) in longs {
            rom[at..at + 4].copy_from_slice(&long.to_be_bytes());
        }
        rom.into()
    };
    Launch {
        standard,
        kickstart: rom(&[
            (0, STACK),
            (4, START),
            (0x100, PROGRAM[0]),
            (0x104, PROGRAM[1]),
        ]),
        extended: rom(&[(0x20, 0xCAFE_F00D)]),
    }
}

/// Place a synthetic instruction stream at a byte offset in the test image.
pub(crate) fn program(launch: &mut Launch, offset: usize, words: &[u16]) {
    for (at, word) in (offset..).step_by(2).zip(words) {
        launch.kickstart[at..at + 2].copy_from_slice(&word.to_be_bytes());
    }
}

/// A console that has filled the prefetch pipe, so that the bus of the
/// processor is free.
pub(crate) fn console(standard: Standard) -> Machine {
    let mut machine = Machine::new(launch(standard)).unwrap();
    steps(&mut machine, 20);
    assert!(machine.cpu.bus.transfer.is_none());
    machine
}

pub(crate) fn steps(machine: &mut Machine, count: u32) {
    for _ in 0..count {
        slot::step(machine);
    }
}

/// Runs until the transfer of the processor ends, and returns the steps.
pub(crate) fn finish(machine: &mut Machine) -> u32 {
    for count in 0..10_000 {
        if machine.cpu.bus.transfer.is_none() {
            return count;
        }
        slot::step(machine);
    }
    panic!("the transfer does not end");
}

/// Opens a transfer between two steps, as one that opens at the end of the step
/// before.
fn opened(machine: &mut Machine, request: Transfer) {
    machine.cpu.bus.open(request);
    let next = machine.board.e_phase;
    machine.board.e_phase = (next + E_CLOCK - 1) % E_CLOCK;
    machine.follow(4);
    machine.board.e_phase = next;
}

pub(crate) fn open_write(machine: &mut Machine, address: u32, size: Size, value: u32) {
    assert!(machine.cpu.bus.transfer.is_none());
    let request = BusUnit::write_request(address, size, FC_SUPERVISOR_DATA, value);
    opened(machine, request);
}

pub(crate) fn open_read(machine: &mut Machine, address: u32, size: Size) {
    assert!(machine.cpu.bus.transfer.is_none());
    let mut request = BusUnit::read_request(address, size, FC_SUPERVISOR_DATA);
    // The data of a prefetch stays in the holding register.
    request.purpose = PURPOSE_PREFETCH;
    opened(machine, request);
}

/// Writes as the processor and returns the steps it takes.
pub(crate) fn write(machine: &mut Machine, address: u32, size: Size, value: u32) -> u32 {
    open_write(machine, address, size, value);
    finish(machine)
}

/// Reads as the processor.
pub(crate) fn read(machine: &mut Machine, address: u32, size: Size) -> u32 {
    open_read(machine, address, size);
    finish(machine);
    machine.cpu.bus.pipe.holding
}

pub(crate) fn write_register(machine: &mut Machine, reg: Reg, value: u16) {
    let address = CUSTOM + u32::from(reg.offset());
    write(machine, address, Size::Word, value.into());
}

pub(crate) fn read_register(machine: &mut Machine, reg: Reg) -> u32 {
    read(machine, CUSTOM + u32::from(reg.offset()), Size::Word)
}

/// Puts words into Chip RAM without the bus.
pub(crate) fn store(machine: &mut Machine, address: usize, words: &[u16]) {
    for (at, word) in (address..).step_by(2).zip(words) {
        assert!(machine.ram.write(at, &word.to_be_bytes()));
    }
}
