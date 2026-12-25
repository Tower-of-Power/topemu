// SPDX-License-Identifier: MPL-2.0
//! Line counting of the video interface against reference 3 of the crate
//! header.

use top_n64::mi::Interrupt;
use top_n64::vi::{NTSC, PAL, PAL_LEAP_A, PAL_LEAP_B, PAL_LEAP_PATTERN, Vi};

fn start(v_total: u32, h_total: u32, interrupt: u32) -> Vi {
    let mut vi = Vi::default();
    vi.write(0, 2);
    vi.write(6, v_total);
    vi.write(7, h_total);
    vi.write(3, interrupt);
    vi
}

/// The half-line numbers of `lines` lines, and those with an interrupt.
fn run(vi: &mut Vi, lines: usize) -> (Vec<u32>, Vec<u32>) {
    let (mut seen, mut fired) = (Vec::new(), Vec::new());
    for _ in 0..lines {
        let request = vi.next_line();
        seen.push(vi.read(4));
        if request == Interrupt::Raise {
            fired.push(vi.read(4));
        }
    }
    (seen, fired)
}

#[test]
fn progressive_fields() {
    // PAL and NTSC: 313 and 263 lines, always in the same field.
    for (timing, lines) in [(NTSC, 263), (PAL, 313)] {
        for interrupt in [2, 3] {
            let mut vi = start(timing.v_total_progressive, timing.h_total, interrupt);
            let (seen, fired) = run(&mut vi, 2 * lines);
            assert_eq!(seen[..2], [2, 4]);
            assert_eq!(seen[lines - 1], 0);
            assert_eq!(seen[lines - 2], timing.v_total_progressive - 1);
            assert_eq!(fired, [2, 2]);
        }
    }
}

#[test]
fn interlaced_fields() {
    let mut vi = start(NTSC.v_total_interlaced, NTSC.h_total, 15);
    let (seen, fired) = run(&mut vi, 525);
    // 263 lines of field 0 (one before the run), 262 of field 1.
    assert_eq!(
        (seen[261], seen[262], seen[523], seen[524]),
        (524, 1, 523, 0)
    );
    assert_eq!(fired, [14, 15]);
}

#[test]
fn even_interrupt_lines_are_early_in_field_1() {
    for (interrupt, expected) in [(14, [14, 13]), (0, [524, 0]), (2, [2, 1])] {
        let mut vi = start(NTSC.v_total_interlaced, NTSC.h_total, interrupt);
        assert_eq!(run(&mut vi, 525).1, expected);
    }
}

#[test]
fn blank_output_stops_the_counter() {
    let mut vi = start(NTSC.v_total_progressive, NTSC.h_total, 0);
    run(&mut vi, 5);
    assert_eq!(vi.read(4), 10);
    vi.write(0, 0);
    assert_eq!(run(&mut vi, 600), (vec![0; 600], vec![]));
}

#[test]
fn leap_lines() {
    let mut vi = start(PAL.v_total_interlaced, PAL.h_total, 2);
    vi.write(7, PAL_LEAP_PATTERN << 16 | PAL.h_total);
    vi.write(8, PAL_LEAP_A << 16 | PAL_LEAP_B);
    let mut leaps = Vec::new();
    // Five fields: three of 313 lines and two of 312.
    for _ in 0..3 * 313 + 2 * 312 {
        if vi.line_clocks() != PAL.h_total + 1 {
            assert_eq!(vi.read(4) >> 1, 1);
            leaps.push(vi.line_clocks() - 1);
        }
        vi.next_line();
    }
    let (a, b) = (PAL_LEAP_A, PAL_LEAP_B);
    assert_eq!(leaps, [b, a, b, a, b]);
}

#[test]
fn register_writes() {
    let mut vi = Vi::default();
    assert_eq!((vi.read(3), vi.read(7)), (0x3ff, 0x7ff));
    assert_eq!(vi.write(4, 0x3ff), Interrupt::Clear);
    assert_eq!(vi.read(4), 0);
    for index in (0..16).filter(|index| *index != 4) {
        assert_eq!(vi.write(index, u32::MAX), Interrupt::Unchanged);
    }
    assert_eq!(vi.read(0), 0x0001_fbff);
    assert_eq!(vi.read(1), 0x00ff_ffff);
    assert_eq!(vi.read(6), 0x3ff);
    assert_eq!(vi.read(15), u32::MAX);
}

#[test]
fn the_active_area_waits_for_the_next_field() {
    let mut vi = start(9, NTSC.h_total, 2);
    vi.write(10, 0x0025_01ff);
    run(&mut vi, 4);
    assert_eq!(vi.active_lines, 0);
    run(&mut vi, 1);
    assert_eq!(vi.active_lines, 0x0025_01ff);
}
