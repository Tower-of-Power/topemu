// SPDX-License-Identifier: MPL-2.0

use super::{BeamRegisters, FixedSlot, Reg, Slot, VARBEAMEN, VARVBEN, fixed_slot};
use crate::counter::{Blank, Counter, LOLDIS, PAL, Totals};

#[test]
fn timing_writes_keep_only_each_registers_documented_bits() {
    let mut beam = BeamRegisters::RESET;
    for (reg, value) in [
        (Reg::BEAMCON0, 0xFFFF),
        (Reg::HTOTAL, 0xFE21),
        (Reg::HSSTRT, 0xFE22),
        (Reg::HSSTOP, 0xFE23),
        (Reg::HBSTRT, 0xFE24),
        (Reg::HBSTOP, 0xFE25),
        (Reg::VTOTAL, 0xFD26),
        (Reg::VSSTRT, 0xFD27),
        (Reg::VSSTOP, 0xFD28),
        (Reg::VBSTRT, 0xFD29),
        (Reg::VBSTOP, 0xFD2A),
        (Reg::HCENTER, 0xFE2B),
    ] {
        assert!(beam.write(reg, value));
    }

    assert_eq!(
        beam,
        BeamRegisters {
            beamcon0: 0x7FF7,
            htotal: 0x21,
            hsstrt: 0x22,
            hsstop: 0x23,
            hbstrt: 0x0624,
            hbstop: 0x0625,
            vtotal: 0x0526,
            vsstrt: 0x0527,
            vsstop: 0x0528,
            vbstrt: 0x0529,
            vbstop: 0x052A,
            hcenter: 0x2B,
        }
    );
    let before = beam;
    assert!(!beam.write(Reg::HHPOSW, 0));
    assert_eq!(beam, before);
}

#[test]
fn fixed_totals_ignore_comparator_writes_and_reset_uses_fixed_timing() {
    let mut beam = BeamRegisters::RESET;
    beam.write(Reg::HTOTAL, 42);
    beam.write(Reg::VTOTAL, 15);
    beam.write(Reg::VBSTOP, 2);
    for control in [0, PAL, LOLDIS, VARVBEN, VARVBEN | PAL] {
        beam.write(Reg::BEAMCON0, control);
        assert_eq!(beam.totals(), Totals::fixed(control));
    }
    beam.write(Reg::BEAMCON0, VARBEAMEN);
    assert_eq!(beam.totals().last_clock, 42);
    assert_eq!(beam.totals().last_line, 15);
    assert!(beam.totals().alternate);
    beam.write(Reg::BEAMCON0, VARBEAMEN | LOLDIS);
    assert!(!beam.totals().alternate);
    beam = BeamRegisters::RESET;
    assert_eq!(beam.totals(), Totals::fixed(0));
}

#[test]
fn programmed_counts_wrap_at_the_written_totals_and_add_a_line_in_interlace() {
    let mut beam = BeamRegisters::RESET;
    beam.write(Reg::HTOTAL, 7);
    beam.write(Reg::VTOTAL, 4);
    beam.write(Reg::BEAMCON0, VARBEAMEN | PAL);
    let mut counter = Counter {
        clock: 2,
        ..Counter::default()
    };

    for clocks in [5 * 8, 6 * 8] {
        for elapsed in 1..=clocks {
            let edge = counter.step(beam.totals(), true);
            assert_eq!(edge.line, elapsed % 8 == 6);
            assert_eq!(edge.vertical, elapsed % 8 == 0);
            assert_eq!(edge.field, elapsed == clocks);
        }
        assert_eq!((counter.line, counter.clock), (0, 2));
    }
    assert!(!counter.long_field);
}

#[test]
fn extreme_totals_keep_issuing_line_and_field_edges() {
    let mut beam = BeamRegisters::RESET;
    for (htotal, vtotal, control, long_field, clocks, lines) in [
        (0, 0, PAL, false, 1, 1),
        (1, 0, PAL, true, 2, 2),
        (0xFF, 0x07FF, 0, true, 256, 2048),
    ] {
        beam.write(Reg::HTOTAL, htotal);
        beam.write(Reg::VTOTAL, vtotal);
        beam.write(Reg::BEAMCON0, VARBEAMEN | control);
        let totals = beam.totals();
        let mut counter = Counter {
            clock: if htotal >= 2 { 2 } else { 0 },
            long_line: totals.alternate,
            long_field,
            ..Counter::default()
        };
        for elapsed in 1..=2 * clocks * lines {
            let edge = counter.step(totals, false);
            assert_eq!(edge.field, elapsed % (clocks * lines) == 0);
        }
        assert_eq!(counter.line, 0);
    }
}

#[test]
fn slot_lookback_crosses_short_lines_and_handles_a_256_clock_line() {
    let mut beam = BeamRegisters::RESET;
    beam.write(Reg::BEAMCON0, VARBEAMEN | PAL);
    beam.write(Reg::HTOTAL, 0);
    assert_eq!(
        Slot::decided(&Counter::default(), beam.totals()),
        Slot {
            last: 0,
            ..Slot::short(0)
        }
    );
    beam.write(Reg::HTOTAL, 0xFF);
    assert_eq!(
        Slot::decided(&Counter::default(), beam.totals()),
        Slot {
            last: 255,
            ..Slot::short(253)
        }
    );
}

/// Single-source placement of the last refresh. Priority at a collision
/// with a DMA channel remains unmeasured (U-4983).
#[test]
fn closing_refresh_follows_the_programmed_total_even_in_a_channel_slot() {
    let mut beam = BeamRegisters::RESET;
    beam.write(Reg::BEAMCON0, VARBEAMEN | PAL);
    for last in [7, 0x0D, 0x15, 0x71, 0xFE, 0xFF] {
        beam.write(Reg::HTOTAL, last);
        let counter = Counter {
            clock: 2,
            ..Counter::default()
        };
        let slot = Slot::decided(&counter, beam.totals());
        assert_eq!(u16::from(slot.clock), last);
        assert_eq!(slot.next_clock(), 0);
        assert_eq!(fixed_slot(slot), Some(FixedSlot::Refresh));
    }
}

#[test]
fn programmed_blank_is_independent_of_programmed_totals_and_can_wrap() {
    let mut beam = BeamRegisters::RESET;
    beam.write(Reg::VBSTRT, 258);
    beam.write(Reg::VBSTOP, 3);
    beam.write(Reg::BEAMCON0, VARVBEN);
    for (line, expected) in [
        (257, Blank::Outside),
        (258, Blank::Inside),
        (0, Blank::Inside),
        (2, Blank::Inside),
        (3, Blank::Last),
        (4, Blank::Outside),
    ] {
        let counter = Counter {
            line,
            ..Counter::default()
        };
        assert_eq!(beam.blank(&counter), expected);
    }
    beam.write(Reg::BEAMCON0, 0);
    assert_eq!(
        beam.blank(&Counter {
            line: 20,
            ..Counter::default()
        }),
        Blank::Last
    );
}
