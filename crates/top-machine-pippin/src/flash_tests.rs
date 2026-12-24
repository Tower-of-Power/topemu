// SPDX-License-Identifier: MPL-2.0
//! The console at its flash storage.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_am29f010::{BYTES, DEVICE, ERASED, MAKER};
use top_ppc::{Access, Bus};
use top_state::Slot;

use super::*;
use crate::{
    BuildError, Launch, Machine, Pippin, PippinExt,
    tests::{LOOP, Program, hash, run_to},
};

const BASE: u32 = 0x4000_0000;
/// Core clocks in a microsecond.
const CLOCKS: u64 = 66;

fn read(machine: &mut Machine, address: u32, size: Size) -> u64 {
    let value = machine.board.read(address, size, Access::Read);
    assert_eq!(machine.board.refusal, None);
    value.unwrap()
}

/// Writes a byte to an address of the chip.
fn write(machine: &mut Machine, address: u32, value: u8) {
    let value = value.reverse_bits().into();
    let done = machine.board.write(BASE + 4 * address, Size::Byte, value);
    assert_eq!((done, machine.board.refusal), (Ok(()), None));
}

fn command(machine: &mut Machine, value: u8) {
    write(machine, 0x5555, 0xAA);
    write(machine, 0x2AAA, 0x55);
    write(machine, 0x5555, value);
}

fn image() -> Vec<u8> {
    let mut image = vec![ERASED; BYTES];
    image[..3].copy_from_slice(&[0x01, 0x80, 0x35]);
    image[BYTES - 1] = 0x7F;
    image
}

fn with_image(program: &Program, flash: &[u8]) -> Result<Machine, BuildError> {
    Machine::new(Launch {
        flash: Some(flash),
        ..program.launch()
    })
}

#[test]
fn the_chip_is_on_the_top_lane_with_its_bits_reversed() {
    let mut machine = with_image(Program::new().word(LOOP), &image()).unwrap();
    for (offset, size, value) in [
        (0, Size::Byte, 0x80),
        (4, Size::Byte, 0x01),
        (1, Size::Byte, 0xFF),
        (8, Size::Half, 0xACFF),
        (0, Size::Word, 0x80FF_FFFF),
        (0, Size::Double, 0x80FF_FFFF_01FF_FFFF),
        (0x7_FFFC, Size::Byte, 0xFE),
    ] {
        let found = read(&mut machine, BASE + offset, size);
        assert_eq!(found, value, "{offset:#x} {size:?}");
    }
    command(&mut machine, 0x90);
    let codes = [0, 4].map(|offset| read(&mut machine, BASE + offset, Size::Byte) as u8);
    assert_eq!(codes, [MAKER, DEVICE].map(u8::reverse_bits));
}

#[test]
fn a_write_beside_the_chip_does_not_reach_it() {
    let mut machine = with_image(Program::new().word(LOOP), &image()).unwrap();
    // Between the parts of a command, on each of the other lanes.
    for (address, value) in [(0x5555, 0xAA), (0x2AAA, 0x55), (0x5555, 0x90)] {
        write(&mut machine, address, value);
        for lane in 1..4 {
            let done = machine.board.write(BASE + lane, Size::Byte, 0);
            assert_eq!((done, machine.board.refusal), (Ok(()), None));
        }
    }
    let code = read(&mut machine, BASE, Size::Byte) as u8;
    assert_eq!(code, MAKER.reverse_bits());
}

#[test]
fn a_new_console_has_an_erased_storage() {
    let machine = Program::new().machine();
    let array = machine.board().flash().chip().array().bytes();
    assert_eq!(array.len(), BYTES);
    assert!(array.iter().all(|&byte| byte == ERASED));
    let short = with_image(&Program::new(), &[0; 4]).err();
    assert_eq!(short, Some(BuildError::FlashSize));
}

#[test]
fn an_erase_goes_on_through_a_reset() {
    let mut machine = with_image(Program::new().word(LOOP), &image()).unwrap();
    command(&mut machine, 0x80);
    write(&mut machine, 0x5555, 0xAA);
    write(&mut machine, 0x2AAA, 0x55);
    write(&mut machine, 0, 0x30);
    machine.run(60 * CLOCKS).unwrap();
    let next = machine.board().flash().chip().next();
    assert!(next.is_some());
    machine.reset();
    assert_eq!(machine.board().flash().chip().next(), next);
    // What the devices would do in a second, without the processor.
    machine.board.flash.run(next.unwrap());
    let mut left = vec![ERASED; BYTES];
    left[BYTES - 1] = 0x7F;
    assert_eq!(machine.board().flash().chip().array().bytes(), left);
}

/// The program of a console that stores `0F` at address 3 of the chip and
/// waits until it reads it.
fn busy() -> Program {
    let mut program = Program::new();
    for (address, value) in [(0x5555, 0xAA), (0x2AAA, 0x55), (0x5555, 0xA0), (3, 0x0F)] {
        let value: u8 = value;
        program
            .set(30, BASE + 4 * address)
            .set(31, value.reverse_bits().into())
            // stb r31, 0(r30)
            .word(0x9BFE_0000);
    }
    program
        // lbz r2, 0(r30); cmpwi r2, 0xF0; bne -8
        .words(&[0x885E_0000, 0x2C02_00F0, 0x4082_FFF8, LOOP]);
    program
}

#[test]
fn a_cut_changes_nothing_inside_an_operation() {
    let program = busy();
    let end = 800;
    let power_on = || Pippin::power_on(program.launch(), NonZeroU64::MIN).unwrap();
    let mut whole = power_on();
    run_to(&mut whole, end);
    let expected = hash(&mut whole);
    assert_eq!(whole.pippin_flash().bytes()[..4], [0xFF, 0xFF, 0xFF, 0x0F]);

    let mut parts = power_on();
    let mut first: Slot<Machine> = parts.slot();
    let mut kept: Slot<Machine> = parts.slot();
    parts.save(&mut first).unwrap();
    let mut worked = 0;
    for clock in 1..=end {
        run_to(&mut parts, clock);
        worked += u64::from(parts.machine().board().flash().chip().next().is_some());
        parts.save(&mut kept).unwrap();
        parts.load(&mut first).unwrap();
        parts.load(&mut kept).unwrap();
    }
    // 7 microseconds, to a part of a step.
    let expected_clocks = 7 * CLOCKS;
    assert!(worked.abs_diff(expected_clocks) < 8, "{worked}");
    assert_eq!(hash(&mut parts), expected);

    // What it holds is what the next console starts with.
    let launch = Launch {
        flash: Some(parts.pippin_flash().bytes()),
        ..Program::new().launch()
    };
    let mut next = Machine::new(launch).unwrap();
    assert_eq!(read(&mut next, BASE + 12, Size::Byte), 0xF0);
}
