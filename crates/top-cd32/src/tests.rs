// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the address decode, Chip RAM and the pad.

extern crate std;

use crate::CHIP_RAM_BYTES;
use crate::map::{Region, UNANSWERED, cia_register, custom_register, decode};
use crate::pad::{Buttons, Pad};
use crate::ram::{ALL_LANES, read_long, read_word, write_long, write_word};
use top_aga::regs::Reg;

#[test]
fn decode_follows_the_table() {
    assert_eq!(decode(0x00_0004, true), Region::Overlay);
    assert_eq!(decode(0x00_0004, false), Region::ChipRam);
    assert_eq!(decode(0x08_0000, true), Region::ChipRam);
    assert_eq!(decode(0x1F_FFFF, false), Region::ChipRam);
    assert_eq!(decode(0x20_0000, false), Region::Expansion);
    assert_eq!(decode(0xA0_0000, false), Region::Unmapped);
    assert_eq!(decode(0xB8_0038, false), Region::Akiko);
    assert_eq!(decode(0xDF_F180, false), Region::Custom);
    assert_eq!(decode(0xE0_0000, false), Region::ExtendedRom);
    assert_eq!(decode(0xE8_0000, false), Region::Autoconfig);
    assert_eq!(decode(0xF0_0000, false), Region::DiagnosticRom);
    assert_eq!(decode(0xF8_0000, false), Region::Kickstart);
    assert_eq!(decode(0xFF00_0004, false), Region::ChipRam);
}

#[test]
fn decode_repeats_units() {
    assert_eq!(decode(0xA7_FFFF, false), Region::Unmapped);
    assert_eq!(decode(0xA8_0000, false), Region::Kickstart);
    assert_eq!(decode(0xB7_FFFF, false), Region::ExtendedRom);
    assert_eq!(decode(0xB8_7FFF, false), Region::Akiko);
    assert_eq!(decode(0xB8_8000, false), Region::Unmapped);
    assert_eq!(decode(0xB9_0180, false), Region::Custom);
    assert_eq!(decode(0xBA_0000, false), Region::Unmapped);
    assert_eq!(decode(0xCF_F180, false), Region::Custom);
    assert_eq!(decode(0xD0_0000, false), Region::Unmapped);
    assert_eq!(decode(0xDE_1000, false), Region::Identification);
}

#[test]
fn one_address_selects_one_interface_adapter() {
    assert_eq!(decode(0xBF_E001, false), Region::CiaA);
    assert_eq!(decode(0xBF_D000, false), Region::CiaB);
    assert_eq!(decode(0xBF_C000, false), Region::CiaB);
    assert_eq!(decode(0xBF_F000, false), Region::CiaA);
    assert_eq!(decode(0xBD_E001, false), Region::Unmapped);
    assert_eq!(cia_register(0xBF_E401), 4);
    assert_eq!(cia_register(0xBF_DF00), 15);
}

#[test]
fn custom_addresses_name_registers() {
    assert_eq!(custom_register(0xDF_F180), Reg::COLOR00);
    assert_eq!(custom_register(0xDF_F1FC), Reg::FMODE);
    assert_eq!(custom_register(0xDF_F09B), Reg::INTENA);
}

#[test]
fn pad_is_a_joystick_while_loading() {
    let mut pad = Pad::new();
    let lines = pad.update(Buttons(Buttons::RED), true, true);
    assert!(!lines.fire && lines.data);
    let lines = pad.update(Buttons(Buttons::BLUE), true, true);
    assert!(lines.fire && !lines.data);
}

#[test]
fn pad_shifts_buttons_then_identification() {
    let buttons = Buttons(Buttons::BLUE | Buttons::GREEN | Buttons::PLAY);
    let mut pad = Pad::new();
    pad.update(buttons, true, true);
    let mut seen = [false; 10];
    seen[0] = pad.update(buttons, false, false).data;
    for bit in seen.iter_mut().skip(1) {
        *bit = pad.update(buttons, false, true).data;
        pad.update(buttons, false, false);
    }
    let expected = [
        false, true, true, false, true, true, false, true, false, false,
    ];
    assert_eq!(seen, expected);
}

#[test]
fn pad_ignores_buttons_pressed_while_shifting() {
    let mut pad = Pad::new();
    pad.update(Buttons(0), true, true);
    pad.update(Buttons(0), false, false);
    let lines = pad.update(Buttons(Buttons::BLUE), false, false);
    assert!(lines.data);
}

#[test]
fn chip_ram_answers_to_its_ends() {
    let mut ram = std::vec![0; CHIP_RAM_BYTES];
    write_long(&mut ram, 0, 0x0123_4567, ALL_LANES);
    write_long(&mut ram, 0x1F_FFFC, 0x89AB_CDEF, ALL_LANES);
    assert_eq!(read_long(&ram, 0), 0x0123_4567);
    assert_eq!(read_word(&ram, 2), 0x4567);
    assert_eq!(read_word(&ram, 0x1F_FFFE), 0xCDEF);
    assert_eq!(ram[0x1F_FFFC], 0x89);
    // One byte lane for each byte, the lowest address first.
    write_long(&mut ram, 0, 0xAABB_CCDD, 0b1001);
    assert_eq!(read_long(&ram, 0), 0xAA23_45DD);
    write_word(&mut ram, 0x1F_FFFC, 0x1122);
    assert_eq!(read_long(&ram, 0x1F_FFFF), 0x1122_CDEF);
    // The chips have 21 address lines.
    assert_eq!(read_word(&ram, 0x20_0000), 0xAA23);
}

#[test]
fn nothing_answers_in_the_ranges_without_a_unit() {
    assert!(decode(0x1F_FFFF, false).answers());
    for (first, last) in [
        (0x20_0000, 0xA7_FFFF),
        (0xB8_8000, 0xB8_FFFF),
        (0xBA_0000, 0xBD_FFFF),
        (0xD0_0000, 0xDC_FFFF),
        (0xE8_0000, 0xF7_FFFF),
    ] {
        assert!(!decode(first, false).answers(), "{first:#x}");
        assert!(!decode(last, false).answers(), "{last:#x}");
        assert!(decode(first - 1, false).answers(), "before {first:#x}");
        assert!(decode(last + 1, false).answers(), "after {last:#x}");
    }
    assert_eq!(UNANSWERED, 0);
}
