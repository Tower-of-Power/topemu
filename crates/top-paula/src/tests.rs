// SPDX-License-Identifier: MPL-2.0
//! Values are from the manual \[1] chapters 5 and 7.

mod audio;
mod disk;
mod serial;

use super::audio::AudioPhase;
use super::pot::{DISCHARGE_LINES_NTSC, DISCHARGE_LINES_PAL, Outside, POTGO_START, Pots};
use super::*;

/// Request bits with their level, from the interrupt priority figure.
const LEVELS: [(u16, u8); 14] = [
    (INT_TBE, 1),
    (INT_DSKBLK, 1),
    (INT_SOFT, 1),
    (INT_PORTS, 2),
    (INT_COPER, 3),
    (INT_VERTB, 3),
    (INT_BLIT, 3),
    (INT_AUD0, 4),
    (INT_AUD0 << 1, 4),
    (INT_AUD0 << 2, 4),
    (INT_AUD0 << 3, 4),
    (INT_RBF, 5),
    (INT_DSKSYN, 5),
    (INT_EXTER, 6),
];

#[test]
fn each_source_has_its_level() {
    let mut seen = 0;
    for (index, (bit, level)) in LEVELS.into_iter().enumerate() {
        assert_eq!(bit, 1 << index);
        assert_eq!(interrupt_level(INT_INTEN | bit, bit), level);
        assert_eq!(interrupt_level(bit, bit), 0, "master enable off");
        assert_eq!(interrupt_level(INT_INTEN, bit), 0, "source disabled");
        seen |= bit;
        // The highest pending level wins.
        assert_eq!(interrupt_level(0x7FFF, seen), level);
    }
    assert_eq!(seen, 0x3FFF);
}

#[test]
fn set_clear_changes_only_the_bits_written_as_ones() {
    let mut paula = PaulaState::reset();
    paula.write_intena(SET_CLR | INT_INTEN | INT_VERTB | INT_PORTS);
    paula.write_intena(INT_PORTS);
    assert_eq!(paula.intena, INT_INTEN | INT_VERTB);
    // The request register has no bit for the master enable.
    paula.write_intreq(SET_CLR | INT_INTEN | INT_VERTB);
    assert_eq!(paula.intreq, INT_VERTB);
    assert_eq!(paula.interrupt_level(), 3);
    paula.write_intreq(INT_VERTB);
    assert_eq!(paula.interrupt_level(), 0);
}

#[test]
fn volume_bit_six_means_full_volume() {
    let mut channel = AudioChannel::IDLE;
    for (written, effective) in [(0, 0), (1, 1), (0x3F, 63), (0x40, 64), (0x7F, 64)] {
        channel.volume = written;
        assert_eq!(channel.effective_volume(), effective);
    }
}

#[test]
fn audio_state_codes_round_trip() {
    for code in 0..8 {
        if let Some(phase) = AudioPhase::from_code(code) {
            assert_eq!(phase.code(), code);
        } else {
            assert!(matches!(code, 4 | 6 | 7));
        }
    }
}

#[test]
fn an_asserted_pin_repeats_its_request() {
    let mut paula = PaulaState::reset();
    paula.write_intena(SET_CLR | INT_INTEN | INT_PORTS | INT_EXTER);
    paula.sample_pins(true, false);
    assert_eq!(paula.interrupt_level(), 2);
    paula.write_intreq(INT_PORTS);
    paula.sample_pins(true, false);
    assert_eq!(paula.intreq, INT_PORTS, "the source was not cleared");
    paula.write_intreq(INT_PORTS);
    paula.sample_pins(false, true);
    assert_eq!(paula.intreq, INT_EXTER);
    assert_eq!(paula.interrupt_level(), 6);
    // Bit 14 has no request.
    paula.request(0xFFFF);
    assert_eq!(paula.intreq, 0x3FFF);
}

#[test]
fn a_pot_pin_reads_the_wire_from_both_sides() {
    // Outputs, port 0 pin 9 high and pin 5 low.
    let mut pots = Pots::reset();
    pots.write(0x0E00, DISCHARGE_LINES_PAL);
    assert_eq!(pots.driven(0), Some(false));
    assert_eq!(pots.driven(1), Some(true));
    assert_eq!(pots.driven(2), None);
    pots.settle([
        Outside::PullUp,
        Outside::Open,
        Outside::Open,
        Outside::PullUp,
    ]);
    assert_eq!(pots.read(), 0x4400);
    // A button shorts the high output.
    pots.settle([
        Outside::Open,
        Outside::Ground,
        Outside::Open,
        Outside::Ground,
    ]);
    assert_eq!(pots.read(), 0);
    // An open pin keeps the level it was driven to.
    pots.write(0x0C00, DISCHARGE_LINES_PAL);
    pots.settle([Outside::Open; 4]);
    pots.write(0x0000, DISCHARGE_LINES_PAL);
    pots.settle([Outside::Open; 4]);
    assert_eq!(pots.read(), 0x0400);
}

/// Runs lines until the pins of port 0 read high after `x` and `y` lines
/// of charging, and returns `POT0DAT`.
fn measure(discharge: u8, x: u16, y: u16) -> u16 {
    let mut pots = Pots::reset();
    pots.counters = [0xAA; 4];
    pots.write(POTGO_START, discharge);
    assert_eq!((pots.counts(0), pots.counts(1)), (0, 0));
    for line in 0..=300 {
        let side = |charge: u16| {
            if line >= u16::from(discharge) + charge {
                Outside::PullUp
            } else {
                Outside::Ground
            }
        };
        pots.settle([side(x), side(y), Outside::Open, Outside::PullUp]);
        pots.line();
    }
    // The open pin was discharged and never charges.
    let lines = 301 - u16::from(discharge);
    assert_eq!(pots.counts(1), lines & 0xFF);
    pots.counts(0)
}

#[test]
fn pot_counters_count_lines_after_the_discharge() {
    for discharge in [DISCHARGE_LINES_NTSC, DISCHARGE_LINES_PAL] {
        assert_eq!(measure(discharge, 0, 1), 0x0100);
        assert_eq!(measure(discharge, 0x35, 0xFF), 0xFF35);
        assert_eq!(measure(discharge, 0x102, 0), 0x0002, "wraps past 255");
    }
}
