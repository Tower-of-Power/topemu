// SPDX-License-Identifier: MPL-2.0
//! The memories of a board: what a console decodes, and the larger ones of
//! the arcade boards.

use top_psx::{
    MemoryControl, MemoryProfile, Region, Register, decode,
    map::{FIRMWARE_BASE, RAM_LEN},
};

const MIB: u32 = 1 << 20;
/// Bytes from the base of the register block to the program ROM's register.
const PROGRAM_REGISTER: u32 = Register::FirmwareDelay as u32 * 4;

/// The registers with these RAM bank bits (11 to 8) and this window of the
/// program ROM, as a power of two.
fn control(banks: u32, window: u32) -> MemoryControl {
    let mut control = MemoryControl::after_firmware();
    control.write_ram_size(banks << 8);
    assert!(control.write(PROGRAM_REGISTER, 0x243f | window << 16));
    control
}

/// The rule of a console, written down apart from the profile: decode with
/// the firmware's layout, then check the bank end or the window.
fn console(control: &mut MemoryControl, physical: u32) -> Option<Region> {
    let region = decode(physical);
    let present = match region {
        Region::Ram(_) => physical < control.ram_banks().end(),
        Region::Unmapped => false,
        _ => control.in_window(region),
    };
    if !present && let Some(register) = MemoryControl::governing(region) {
        control.flag_address_error(register);
    }
    present.then_some(region)
}

#[test]
fn a_console_decodes_as_before() {
    let edges = (0..0x200_u32).map(|index| index * MIB).chain([
        0x1f80_0000,
        0x1f80_0400,
        0x1f80_1000,
        0x1f80_1024,
        0x1f80_1060,
        0x1f80_1810,
        0x1f80_2000,
        0x1f80_4000,
        0x1fc4_0000,
        0x1fc8_0000,
    ]);
    let addresses: Vec<u32> = edges
        .flat_map(|edge| [edge.wrapping_sub(4), edge.wrapping_sub(1), edge, edge + 5])
        .collect();
    for banks in 0..16 {
        for window in [0, 17, 18, 19, 20, 22, 31] {
            let mut left = control(banks, window);
            let mut right = left;
            for &address in &addresses {
                let found = MemoryProfile::RETAIL.select(&mut left, address);
                let expected = console(&mut right, address);
                assert_eq!(found, expected, "{banks:#x} {window} {address:#x}");
                assert_eq!(left, right, "{banks:#x} {window} {address:#x}");
            }
        }
    }
    assert_eq!(MemoryProfile::RETAIL.ram_len(), RAM_LEN);
}

#[test]
fn two_banks_repeat_apart() {
    let board = MemoryProfile::board([2 * MIB, 2 * MIB], MIB / 2).unwrap();
    assert_eq!(board.ram_len(), 4 * MIB);
    // Two windows of 2 MiB: the banks follow each other.
    let mut close = control(0b1100, 19);
    // Two windows of 4 MiB: each bank appears twice.
    let mut wide = control(0b0111, 19);
    for (address, in_close, in_wide) in [
        (0, Some(0), Some(0)),
        (2 * MIB - 4, Some(2 * MIB - 4), Some(2 * MIB - 4)),
        (2 * MIB, Some(2 * MIB), Some(0)),
        (4 * MIB - 1, Some(4 * MIB - 1), Some(2 * MIB - 1)),
        (4 * MIB, None, Some(2 * MIB)),
        (6 * MIB + 8, None, Some(2 * MIB + 8)),
        (8 * MIB - 4, None, Some(4 * MIB - 4)),
        (8 * MIB, None, None),
    ] {
        let found = board.select(&mut close, address);
        assert_eq!(found, in_close.map(Region::Ram), "{address:#x}");
        let found = board.select(&mut wide, address);
        assert_eq!(found, in_wide.map(Region::Ram), "{address:#x}");
    }
}

#[test]
fn sixteen_mebibytes_reach_their_upper_half() {
    let board = MemoryProfile::board([8 * MIB, 8 * MIB], 4 * MIB).unwrap();
    let mut registers = control(0b1111, 22);
    for address in (0..16 * MIB).step_by(MIB as usize / 2) {
        for address in [address, address + MIB / 2 - 1] {
            let found = board.select(&mut registers, address);
            assert_eq!(found, Some(Region::Ram(address)));
        }
    }
    assert_eq!(board.select(&mut registers, 16 * MIB), None);
    // With the second bank off the upper half does not answer.
    let mut lower = control(0b1011, 22);
    assert_eq!(board.select(&mut lower, 8 * MIB), None);
    // A console shows nothing there even with both banks on.
    let console = MemoryProfile::RETAIL.select(&mut registers, 8 * MIB);
    assert_eq!(console, None);
}

#[test]
fn a_long_program_answers_through_its_window() {
    let board = MemoryProfile::board([4 * MIB, 0], 4 * MIB).unwrap();
    let half = MIB / 2;
    let mut whole = control(0b1000, 22);
    for bank in 0..8 {
        for offset in [bank * half, bank * half + half - 4] {
            let found = board.select(&mut whole, FIRMWARE_BASE + offset);
            assert_eq!(found, Some(Region::Firmware(offset)));
        }
    }
    assert_eq!(board.select(&mut whole, FIRMWARE_BASE + 4 * MIB), None);

    // Before the program opens the window only the first part answers.
    let mut narrow = control(0b1000, 19);
    let found = board.select(&mut narrow, FIRMWARE_BASE + half - 4);
    assert_eq!(found, Some(Region::Firmware(half - 4)));
    let error = |control: &MemoryControl| {
        control
            .delay_size(Register::FirmwareDelay)
            .unwrap()
            .address_error()
    };
    assert!(!error(&narrow));
    assert_eq!(board.select(&mut narrow, FIRMWARE_BASE + half), None);
    assert!(error(&narrow));
}

#[test]
fn a_short_program_repeats_through_its_window() {
    let board = MemoryProfile::board([2 * MIB, 2 * MIB], MIB / 2).unwrap();
    let mut registers = control(0b1100, 22);
    for copy in 0..8 {
        let address = FIRMWARE_BASE + copy * MIB / 2 + 0x1234;
        let found = board.select(&mut registers, address);
        assert_eq!(found, Some(Region::Firmware(0x1234)));
    }
    assert_eq!(board.program_len(), MIB / 2);
}

#[test]
fn impossible_boards_are_refused() {
    for (banks, program) in [
        ([0, 2 * MIB], MIB),
        ([3 * MIB, 0], MIB),
        ([16 * MIB, 0], MIB),
        ([2 * MIB, 16 * MIB], MIB),
        ([2 * MIB, 3], MIB),
        ([2 * MIB, 0], 0),
        ([2 * MIB, 0], 3 * MIB),
        ([2 * MIB, 0], 8 * MIB),
    ] {
        assert_eq!(MemoryProfile::board(banks, program), None);
    }
}
