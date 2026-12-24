// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the register map, the Copper model, the beam, the
//! fixed slots, the Blitter data path and the colour table.

extern crate std;

use std::vec::Vec;

use crate::beam::{FixedSlot, Slot, Standard, fixed_slot, refresh_register};
use crate::blitter::{fill, logic};
use crate::copper::{Compare, Instruction, move_allowed};
use crate::counter::{Blank, Counter, Edge, LOLDIS, PAL, Totals};
use crate::lisa::{
    BPLCON3_RESET, BPLCON4_RESET, BRDRBLNK, ECSENA, LOCT, Palette, TRANSPARENT, bank,
    effective_bplcon3, plane_count,
};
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
    assert_eq!(fixed_slot(Slot::short(0x01)), Some(FixedSlot::Refresh));
    assert_eq!(fixed_slot(Slot::short(0xE2)), Some(FixedSlot::Refresh));
    assert_eq!(fixed_slot(Slot::short(0x09)), Some(FixedSlot::Disk(1)));
    assert_eq!(fixed_slot(Slot::short(0x0F)), Some(FixedSlot::Audio(1)));
    assert_eq!(
        fixed_slot(Slot::short(0x15)),
        Some(FixedSlot::Sprite(0, false))
    );
    assert_eq!(
        fixed_slot(Slot::short(0x33)),
        Some(FixedSlot::Sprite(7, true))
    );
    assert_eq!(fixed_slot(Slot::short(0x16)), None);
    assert_eq!(fixed_slot(Slot::short(0x35)), None);
    assert_eq!(fixed_slot(Slot::short(0x00)), None);
    let long = |clock| Slot {
        clock,
        long_line: true,
    };
    assert_eq!(fixed_slot(long(0xE2)), None);
    assert_eq!(fixed_slot(long(0xE3)), Some(FixedSlot::Refresh));
}

#[test]
fn slots_follow_the_beam_counter_across_lines() {
    // NTSC, from the end of a short line through a whole long one.
    let totals = Totals::fixed(0);
    let mut counter = Counter {
        clock: 225,
        ..Counter::default()
    };
    let mut slot = Slot::decided(&counter, totals);
    assert_eq!(slot, Slot::short(0xDE));
    let mut wraps = 0;
    while wraps < 3 {
        let next = slot.next_clock();
        counter.step(totals, false);
        slot = Slot::decided(&counter, totals);
        assert_eq!(slot.clock, next);
        if next == 0 {
            wraps += 1;
            assert_eq!(slot.long_line, wraps % 2 == 1);
        }
    }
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
    palette.write(0, 0, 1, 0x0F84);
    assert_eq!(palette.rgb(1), 0x00FF_8844);
    palette.write(0, LOCT, 1, 0x0123);
    assert_eq!(palette.rgb(1), 0x00F1_8243);
    palette.write(0, 0x2000, 0, 0x8FFF);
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

/// Steps to the next field start and returns the colour clocks it took and
/// the number of long lines that began.
fn run_field(counter: &mut Counter, totals: Totals, lace: bool) -> (u32, u32) {
    let (mut clocks, mut long_lines) = (0, 0);
    loop {
        let edge = counter.step(totals, lace);
        clocks += 1;
        long_lines += u32::from(edge.line && counter.long_line);
        if edge.field {
            return (clocks, long_lines);
        }
    }
}

#[test]
fn pal_fields_have_the_documented_length() {
    let totals = Totals::fixed(PAL);
    let mut counter = Counter::default();
    run_field(&mut counter, totals, false);
    assert_eq!(run_field(&mut counter, totals, false), (312 * 227, 0));
    counter.write_vposw(0x8000);
    // The write left the line at 0, so the field is complete and long.
    assert_eq!(run_field(&mut counter, totals, false), (313 * 227, 0));
    // Interlace alternates the two lengths.
    assert_eq!(run_field(&mut counter, totals, true), (313 * 227, 0));
    assert_eq!(run_field(&mut counter, totals, true), (312 * 227, 0));
    assert_eq!(run_field(&mut counter, totals, true), (313 * 227, 0));
}

#[test]
fn ntsc_lines_alternate_and_give_the_four_field_pattern() {
    let totals = Totals::fixed(0);
    let mut counter = Counter::default();
    run_field(&mut counter, totals, true);
    let mut fields = [(false, false, 0); 4];
    for field in &mut fields {
        let long_field = counter.long_field;
        let start = counter.long_line;
        let (clocks, _) = run_field(&mut counter, totals, true);
        *field = (long_field, start, clocks);
    }
    // 262 lines hold 131 of each length; 263 lines hold one more of the
    // length they begin with.
    for (long_field, long_line, clocks) in fields {
        let extra = match (long_field, long_line) {
            (false, _) => 0,
            (true, false) => 227,
            (true, true) => 228,
        };
        assert_eq!(clocks, 131 * (227 + 228) + extra);
    }
    assert_ne!(fields[0].0, fields[1].0);
    // The pattern repeats after four fields and not after two.
    assert_ne!((fields[0].0, fields[0].1), (fields[2].0, fields[2].1));
    assert_eq!(
        (counter.long_field, counter.long_line),
        (fields[0].0, fields[0].1)
    );
    assert!(!Totals::fixed(LOLDIS).alternate);
}

#[test]
fn the_line_number_changes_at_colour_clock_two() {
    let totals = Totals::fixed(PAL);
    let mut counter = Counter {
        clock: 225,
        line: 128,
        long_field: false,
        long_line: false,
    };
    let mut seen = [0; 5];
    for value in &mut seen {
        counter.step(totals, false);
        *value = counter.vhposr();
    }
    assert_eq!(seen, [0x80E2, 0x8000, 0x8001, 0x8102, 0x8103]);
}

#[test]
fn position_registers_follow_the_manual() {
    let mut counter = Counter {
        clock: 0x40,
        line: 0x12C,
        long_field: true,
        long_line: true,
    };
    assert_eq!(counter.vposr(Standard::Pal), 0xA381);
    assert_eq!(counter.vposr(Standard::Ntsc), 0xB381);
    assert_eq!(counter.vhposr(), 0x2C40);
    counter.write_vposw(0x0080);
    assert_eq!(counter.vposr(Standard::Pal), 0x2300);
    counter.write_vhposw(0x1007);
    assert_eq!((counter.line, counter.clock), (0x10, 7));
    // The high line bits belong to the other register.
    counter.line = 0x72C;
    counter.write_vhposw(0x1007);
    assert_eq!(counter.line, 0x710);
}

#[test]
fn counters_written_past_the_end_run_to_their_width() {
    let totals = Totals::fixed(PAL);
    let mut counter = Counter::default();
    counter.write_vhposw(0x05F0);
    for _ in 0..15 {
        assert_eq!(counter.step(totals, false), Edge::default());
    }
    assert_eq!(counter.vhposr(), 0x05FF);
    assert_eq!(counter.step(totals, false), Edge::default());
    assert_eq!(counter.vhposr(), 0x0500);
}

#[test]
fn lisa_keeps_old_copper_lists_safe() {
    assert_eq!((BPLCON3_RESET, BPLCON4_RESET), (0x0C00, 0x0011));
    assert_eq!(effective_bplcon3(0, 0xFFFF), 0xFFC8);
    assert_eq!(effective_bplcon3(ECSENA, 0xFFFF), 0xFFFF);
    assert_eq!(effective_bplcon3(0, BPLCON3_RESET | BRDRBLNK), 0x0C00);
}

/// The registers on the address bus in the refresh slots of a whole field,
/// from the slot decided first after the line number has changed.
fn strobes(beamcon0: u16, long_field: bool) -> Vec<(u16, u8, Reg)> {
    let totals = Totals::fixed(beamcon0);
    let mut counter = Counter {
        clock: 1,
        line: totals.last_line + u16::from(long_field),
        long_field,
        long_line: false,
    };
    let mut seen = Vec::new();
    loop {
        let edge = counter.step(totals, false);
        if edge.field && !seen.is_empty() {
            return seen;
        }
        let slot = Slot::decided(&counter, totals);
        if let Some(reg) = refresh_register(slot, &counter, totals) {
            seen.push((counter.line, slot.clock, reg));
        }
    }
}

#[test]
fn the_refresh_slots_carry_the_strobe_of_the_line() {
    for (beamcon0, long_field, equalisation, blank_end, lines) in [
        (PAL, false, 8, 25, 312),
        (PAL, true, 7, 25, 313),
        (0, false, 8, 20, 262),
        (0, true, 7, 20, 263),
    ] {
        let seen = strobes(beamcon0, long_field);
        assert_eq!(seen.len(), 4 * lines);
        for refresh in seen.chunks(4) {
            let (line, last, strobe) = refresh[0];
            let expected = if line <= equalisation {
                Reg::STREQU
            } else if line <= blank_end {
                Reg::STRVBL
            } else {
                Reg::STRHOR
            };
            assert_eq!(strobe, expected, "line {line}");
            // The first refresh slot ends the line before. PAL lines are all
            // short; NTSC lines alternate, so a long one follows a short one.
            let after_short = beamcon0 != PAL && last == 0xE2;
            let second = if after_short { Reg::STRLONG } else { Reg::NOOP };
            assert_eq!(refresh[1], (line, 0x01, second));
            assert_eq!(refresh[2], (line, 0x03, Reg::NOOP));
            assert_eq!(refresh[3], (line, 0x05, Reg::NOOP));
        }
    }
    let totals = Totals::fixed(PAL);
    let counter = Counter::default();
    assert_eq!(refresh_register(Slot::short(7), &counter, totals), None);
}

#[test]
fn vertical_blank_goes_from_the_last_line_to_its_own_last_line() {
    for (beamcon0, end) in [(PAL, 25), (0, 20)] {
        let totals = Totals::fixed(beamcon0);
        for long_field in [false, true] {
            let last_line = totals.last_line + u16::from(long_field);
            let at = |line| {
                let counter = Counter {
                    line,
                    long_field,
                    ..Counter::default()
                };
                counter.blank(totals)
            };
            assert_eq!(at(0), Blank::Inside);
            assert_eq!(at(end - 1), Blank::Inside);
            assert_eq!(at(end), Blank::Last);
            assert_eq!(at(end + 1), Blank::Outside);
            assert_eq!(at(last_line - 1), Blank::Outside);
            assert_eq!(at(last_line), Blank::Inside);
        }
    }
}
