// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the register map, the Copper model, the fixed slots,
//! the Blitter data path and the colour table.

use crate::beam::{FixedSlot, fixed_slot};
use crate::blitter::{fill, logic};
use crate::copper::{Compare, Instruction, move_allowed};
use crate::lisa::{LOCT, Palette, TRANSPARENT, bank, plane_count};
use crate::regs::{Access, AudioField, Reg, Revision, SpriteField};

#[test]
fn register_map_has_every_documented_register() {
    let named = (0..256_u16)
        .filter(|index| Reg::new(index * 2).info().access != Access::Reserved)
        .count();
    assert_eq!(named, 237);
    assert_eq!(Reg::new(0x068).info().access, Access::Reserved);
    assert_eq!(Reg::COLOR00.info().name, "COLOR00");
    assert_eq!(Reg::new(0x180), Reg::COLOR00);
}

#[test]
fn register_offsets_ignore_undecoded_bits() {
    assert_eq!(Reg::new(0x1FD), Reg::FMODE);
    assert_eq!(Reg::new(0xF180), Reg::COLOR00);
    assert_eq!(Reg::FMODE.rga(), 0xFE);
}

#[test]
fn register_families_follow_the_map() {
    assert_eq!(Reg::audio(2, AudioField::Volume).offset(), 0x0C8);
    assert_eq!(Reg::sprite(7, SpriteField::DataB).offset(), 0x17E);
    assert_eq!(Reg::bitplane_pointer_low(7), Reg::BPL8PTL);
    assert_eq!(Reg::bitplane_data(0), Reg::BPL1DAT);
    assert_eq!(Reg::sprite_pointer_high(3), Reg::SPR3PTH);
    assert_eq!(Reg::color(31), Reg::COLOR31);
}

#[test]
fn registers_know_their_revision() {
    assert!(!Reg::FMODE.exists_in(Revision::Ecs));
    assert!(Reg::FMODE.exists_in(Revision::Aga));
    assert!(!Reg::BEAMCON0.exists_in(Revision::Ocs));
    assert!(Reg::BLTSIZE.exists_in(Revision::Ocs));
    assert!(!Reg::new(0x068).exists_in(Revision::Aga));
}

#[test]
fn copper_decodes_the_three_instructions() {
    assert_eq!(
        Instruction::decode(0x0180, 0x0F00),
        Instruction::Move {
            reg: Reg::COLOR00,
            data: 0x0F00
        }
    );
    let end = Compare {
        position: 0xFFFE,
        mask: 0xFFFE,
        ignore_blitter: true,
    };
    assert_eq!(Instruction::decode(0xFFFF, 0xFFFE), Instruction::Wait(end));
    assert!(matches!(
        Instruction::decode(0x6401, 0xFF01),
        Instruction::Skip(_)
    ));
}

#[test]
fn copper_encoding_round_trips() {
    for words in [Instruction::END, (0x0180, 0x0ABC), (0x6401, 0x7F01)] {
        assert_eq!(Instruction::decode(words.0, words.1).encode(), words);
    }
}

#[test]
fn copper_wait_compares_masked_position() {
    let Instruction::Wait(wait) = Instruction::decode(0x6401, 0xFFFE) else {
        panic!("not a wait");
    };
    assert!(!wait.reached(Compare::beam(0x63, 0xE2)));
    assert!(wait.reached(Compare::beam(0x64, 0x00)));
    assert_eq!(Compare::beam(0x64, 0x01), 0x6400);
    assert!(wait.satisfied(Compare::beam(0x64, 0x00), true));
    let Instruction::Wait(blit) = Instruction::decode(0x0001, 0x0000) else {
        panic!("not a wait");
    };
    assert!(blit.reached(0));
    assert!(!blit.satisfied(0, true));
    assert!(blit.satisfied(0, false));
}

#[test]
fn copper_protected_registers() {
    assert!(move_allowed(Reg::COLOR00, false, Revision::Ocs));
    assert!(!move_allowed(Reg::BLTSIZE, false, Revision::Aga));
    assert!(move_allowed(Reg::BLTSIZE, true, Revision::Ocs));
    assert!(!move_allowed(Reg::DSKLEN, true, Revision::Ocs));
    assert!(move_allowed(Reg::DSKLEN, true, Revision::Ecs));
    assert!(!move_allowed(Reg::DSKLEN, false, Revision::Aga));
}

#[test]
fn fixed_slots_of_a_line() {
    assert_eq!(fixed_slot(0x01), Some(FixedSlot::Refresh));
    assert_eq!(fixed_slot(0xE2), Some(FixedSlot::Refresh));
    assert_eq!(fixed_slot(0x09), Some(FixedSlot::Disk));
    assert_eq!(fixed_slot(0x0F), Some(FixedSlot::Audio(1)));
    assert_eq!(fixed_slot(0x15), Some(FixedSlot::Sprite(0, false)));
    assert_eq!(fixed_slot(0x33), Some(FixedSlot::Sprite(7, true)));
    assert_eq!(fixed_slot(0x16), None);
    assert_eq!(fixed_slot(0x35), None);
    assert_eq!(fixed_slot(0x00), None);
}

#[test]
fn blitter_logic_function_selects_minterms() {
    let (a, b, c) = (0xF0F0, 0xCCCC, 0xAAAA);
    assert_eq!(logic(0xF0, a, b, c), a);
    assert_eq!(logic(0xCC, a, b, c), b);
    assert_eq!(logic(0xAA, a, b, c), c);
    assert_eq!(logic(0x00, a, b, c), 0);
    assert_eq!(logic(0xFF, a, b, c), 0xFFFF);
    assert_eq!(logic(0xCA, a, b, c), (a & b) | (!a & c));
}

#[test]
fn blitter_fill_between_edges() {
    assert_eq!(fill(0x1010, false, false), (0x1FF0, false));
    assert_eq!(fill(0x1010, false, true), (0x0FF0, false));
    assert_eq!(fill(0x0010, false, false), (0xFFF0, true));
    assert_eq!(fill(0x0000, true, false), (0xFFFF, true));
    assert_eq!(fill(0x0000, false, true), (0x0000, false));
}

#[test]
fn lisa_control_fields() {
    assert_eq!(plane_count(0x5000), 5);
    assert_eq!(plane_count(0x0010), 8);
    assert_eq!(plane_count(0x0000), 0);
    assert_eq!(bank(0xE000), 7);
    assert_eq!(bank(0x1FFF), 0);
}

#[test]
fn palette_loads_both_halves() {
    let mut palette = Palette::black();
    palette.write(0, 1, 0x0F84);
    assert_eq!(palette.rgb(1), 0x00FF_8844);
    palette.write(LOCT, 1, 0x0123);
    assert_eq!(palette.rgb(1), 0x00F1_8243);
    palette.write(0x2000, 0, 0x8FFF);
    assert_eq!(palette.entry[32], 0x00FF_FFFF | TRANSPARENT);
    assert_eq!(palette.rgb(32), 0x00FF_FFFF);
    assert_eq!(palette.rgb(0), 0);
}

/// The four results the manual prints for one pattern (\[1] chapter 6,
/// "Area Fill Mode").
#[test]
fn fill_gives_the_words_printed_in_the_manual() {
    let pattern = 0b0010_0100_0001_1000;
    for (carry, exclusive, expected) in [
        (false, false, 0b0011_1100_0001_1000),
        (false, true, 0b0001_1100_0000_1000),
        (true, false, 0b1110_0111_1111_1111),
        (true, true, 0b1110_0011_1111_0111),
    ] {
        assert_eq!(fill(pattern, carry, exclusive).0, expected);
    }
}
