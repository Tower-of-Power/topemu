// SPDX-License-Identifier: MPL-2.0
//! Tests of the acknowledge delays and of the DRAM slots.

use crate::Mcd212;
use crate::beam::Line;
use crate::memory::rom_ack_clk;
use crate::program::Area;
use crate::regs::{self, Channel};

const DCR1: u32 = 0x004f_fff2;
const DCR2: u32 = 0x004f_ffe2;
const CSR1W: u32 = 0x004f_fff0;
const NOP: u32 = 0x1000_0000;

fn step(chip: &mut Mcd212, word: u32) -> Line {
    let left = chip.clk_to_line();
    chip.advance(left, |_, _| word).expect("a line starts")
}

/// A chip at the start of the active line `row`.
fn active(dcr1: u16, coding: u32, word: u32, row: u32) -> Mcd212 {
    let mut chip = Mcd212::new();
    chip.write_word(DCR1, dcr1);
    chip.execute(Channel::One, Area::Ica, 0xc000_0000 | coding);
    while step(&mut chip, word) != Line::Active(row) {}
    chip
}

/// The wait at every CLK of the current line.
fn waits(chip: &mut Mcd212) -> [u32; 1920] {
    let mut waits = [0; 1920];
    for wait in &mut waits[..chip.clk_to_line() as usize] {
        *wait = chip.dram_wait();
        chip.advance(1, |_, _| 0);
    }
    waits
}

/// The wait in a half whose channel slot is used, when the next is too.
const fn used(phase: u32) -> u32 {
    if phase <= 11 { 11 - phase } else { 27 - phase }
}

#[test]
fn rom_delay_codes() {
    use regs::{CSR1W_DD, CSR1W_DD1, CSR1W_DD2};
    for ignored in [0, CSR1W_DD1, CSR1W_DD2] {
        assert_eq!(rom_ack_clk(ignored), (11, 12));
    }
    assert_eq!(rom_ack_clk(CSR1W_DD), (3, 4));
    assert_eq!(rom_ack_clk(CSR1W_DD | CSR1W_DD2), (5, 6));
    assert_eq!(rom_ack_clk(CSR1W_DD | CSR1W_DD1), (7, 8));
    assert_eq!(rom_ack_clk(CSR1W_DD | CSR1W_DD1 | CSR1W_DD2), (9, 10));
}

#[test]
fn bus_error_after_one_line_when_enabled() {
    let mut chip = Mcd212::new();
    assert_eq!(chip.bus_error_clk(), None);
    chip.write_word(CSR1W, regs::CSR1W_BE);
    assert_eq!(chip.bus_error_clk(), Some(1792));
    chip.write_word(DCR1, regs::DCR_CF);
    assert_eq!(chip.bus_error_clk(), Some(1920));
}

#[test]
fn only_the_refresh_waits_with_the_display_off() {
    let waits = waits(&mut active(regs::DCR_CF, 1, NOP, 0));
    for (clk, &wait) in (0..).zip(&waits) {
        let expected = match clk {
            // Two halves of refresh, then free run.
            0..=27 | 320..=347 => used(clk % 16),
            28..32 | 348..352 => 32 - clk % 32,
            _ => 0,
        };
        assert_eq!(wait, expected, "{clk}");
    }
}

#[test]
fn display_fetches_fill_the_end_of_the_line() {
    // Both planes coded: every half from the second refresh on.
    let both = waits(&mut active(regs::DCR_CF | regs::DCR_DE, 0x303, NOP, 7));
    for (clk, &wait) in (0..).zip(&both).skip(320) {
        assert_eq!(wait, used(clk % 16), "{clk}");
    }
    assert!(both[32..320].iter().all(|&wait| wait == 0));
    // Plane A only: the halves of channel 2 are free.
    let one = waits(&mut active(regs::DCR_CF | regs::DCR_DE, 0x003, NOP, 7));
    for (clk, &wait) in (0..).zip(&one).skip(352) {
        let expected = match clk % 32 {
            phase @ 0..=11 => 11 - phase,
            phase @ 12..16 => 16 - phase,
            _ => 0,
        };
        assert_eq!(wait, expected, "{clk}");
    }
    // The 28 MHz line has 46 display periods of its 56.
    let slow = waits(&mut active(regs::DCR_DE, 0x303, NOP, 7));
    assert!(slow[32..288].iter().all(|&wait| wait == 0));
    assert_eq!(slow[288], 11);
}

#[test]
fn control_instructions_take_the_slots_of_their_channel() {
    let dcr = regs::DCR_CF | regs::DCR_DE | regs::DCR_IC | regs::DCR_DC;
    let waits = waits(&mut active(dcr, 0, NOP, 0));
    // 16 instructions: periods 1 to 8, in the slot of channel 1.
    for period in 1..9 {
        assert_eq!(waits[period * 32], 11, "{period}");
        assert_eq!(waits[period * 32 + 16], 0, "{period}");
    }
    assert_eq!(waits[9 * 32], 0);
}

#[test]
fn a_retrace_line_is_full_while_the_field_program_runs() {
    let mut chip = Mcd212::new();
    chip.write_word(DCR1, regs::DCR_CF | regs::DCR_DE | regs::DCR_IC);
    chip.write_word(DCR2, regs::DCR_IC);
    while step(&mut chip, NOP) != (Line::Retrace { field_start: true }) {}
    let busy = waits(&mut chip);
    assert!((0..).zip(&busy).all(|(clk, &wait)| wait == used(clk % 16)));
    // `waits` ran into the next line, whose first instruction is a stop.
    // After it only the refresh is left.
    let stopped = waits(&mut chip);
    assert_eq!(stopped[32], 11, "the stop itself was fetched");
    assert!(stopped[64..320].iter().all(|&wait| wait == 0));
}
