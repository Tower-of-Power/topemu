// SPDX-License-Identifier: MPL-2.0
//! Tests of the bit-plane sequencer. The word counts are those of the
//! hardware manual, chapter 3, tables 3-13 and 3-14.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::lisa::{BPAGEM, BPL32, HIRES, SHRES};
use crate::slot::{FetchMode, words_per_slot};

const LORES: u16 = 0;
const LINE: u8 = 227;

fn control(bplcon0: u16, fmode: u16, planes: u8, start: u16, stop: u16) -> Control {
    Control {
        pattern: Pattern::new(bplcon0, fmode),
        planes,
        start,
        stop,
        dma: true,
        window: true,
        unlimited: false,
    }
}

/// Runs one PAL line.
fn line(dma: &mut PlaneDma, at: impl Fn(u8) -> Control) -> Vec<Step> {
    (0..LINE)
        .map(|clock| dma.advance(Slot::short(clock), at(clock)))
        .collect()
}

/// First slot of the fetch and the slot after it.
fn span(steps: &[Step]) -> Option<(usize, usize)> {
    let runs = |step: &Step| step.fetch != Fetch::Idle;
    let first = steps.iter().position(runs)?;
    let last = steps.iter().rposition(runs)?;
    Some((first, last + 1))
}

fn first_line(control: Control) -> Option<(usize, usize)> {
    span(&line(&mut PlaneDma::default(), |_| control))
}

/// Slots that fetch `plane`, and how many of them add the modulo.
fn slots(steps: &[Step], plane: u8) -> (usize, usize) {
    let mine = steps
        .iter()
        .filter(|step| step.fetch == Fetch::Plane(plane));
    (
        mine.clone().count(),
        mine.filter(|step| step.modulo).count(),
    )
}

#[test]
fn a_line_fetches_the_words_of_the_manual() {
    for (bplcon0, planes, start, stop, words) in [
        (LORES, 6, 0x38, 0xD0, 20),
        (LORES, 6, 0x30, 0xD0, 21),
        (LORES, 6, 0x18, 0xD8, 25),
        (HIRES, 4, 0x3C, 0xD4, 40),
        (SHRES, 2, 0x38, 0xD0, 80),
        // The manual gives 49; see quirk 4.
        (HIRES, 4, 0x18, 0xD8, 50),
    ] {
        let control = control(bplcon0, 0, planes, start, stop);
        let steps = line(&mut PlaneDma::default(), |_| control);
        for plane in 0..planes {
            assert_eq!(slots(&steps, plane), (words, 1), "{control:?}");
        }
        assert_eq!(slots(&steps, planes), (0, 0));
    }
}

#[test]
fn every_width_moves_the_same_picture_and_adds_the_modulo_once() {
    let wide = BPL32 | BPAGEM;
    for (bplcon0, fmode, start, stop, words) in [
        (LORES, BPL32, 0x38, 0xC8, 20),
        (LORES, wide, 0x38, 0xB8, 20),
        (HIRES, BPL32, 0x3C, 0xD4, 40),
        (HIRES, wide, 0x3C, 0xCC, 40),
        (SHRES, BPL32, 0x38, 0xD0, 80),
        (SHRES, wide, 0x38, 0xD0, 80),
    ] {
        let control = control(bplcon0, fmode, 4, start, stop);
        let steps = line(&mut PlaneDma::default(), |_| control);
        for plane in 0..4 {
            let (fetches, modulos) = slots(&steps, plane);
            assert_eq!(fetches * usize::from(words_per_slot(fmode)), words);
            assert_eq!(modulos, 1);
        }
    }
}

#[test]
fn the_fetch_stops_after_the_unit_that_follows_the_stop() {
    let end =
        |fmode, start, stop| first_line(control(LORES, fmode, 8, start, stop)).map(|(_, end)| end);
    assert_eq!(end(0, 0x38, 0xD0), Some(0xD8));
    // A stop inside a unit lets that unit finish and adds one.
    assert_eq!(end(0, 0x38, 0xD4), Some(0xE0));
    // The hardware limit does the same when the stop is later or missing.
    assert_eq!(end(0, 0x38, 0xF0), Some(0xE0));
    assert_eq!(end(0, 0x38, 0x20), Some(0xE0));
    assert_eq!(end(0, 0x38, 0x38), Some(0xE0));
    // A wide unit runs to its end, and the last one for 8 clocks.
    let wide = BPL32 | BPAGEM;
    assert_eq!(end(wide, 0x38, 0xD0), Some(0xE0));
    assert_eq!(end(wide, 0x38, 0xB8), Some(0xC0));
}

#[test]
fn the_fetch_starts_inside_the_hardware_limits() {
    let start = |start| first_line(control(LORES, 0, 8, start, 0xD0)).map(|(start, _)| start);
    assert_eq!(start(0x10), Some(0x18));
    assert_eq!(start(0x3B), Some(0x3A));
    assert_eq!(start(0xD8), None);
    let unlimited = Control {
        unlimited: true,
        ..control(LORES, 0, 8, 0x10, 0xD8)
    };
    assert_eq!(first_line(unlimited), Some((0x10, 0xE0)));
    assert!(!super::unlimited(0x0020, HIRES));
    assert!(super::unlimited(HARDDIS, LORES));
    assert!(super::unlimited(VARBEAMEN, LORES));
    assert!(super::unlimited(0, SHRES));
}

#[test]
fn a_stop_that_is_never_reached_moves_the_next_start() {
    let mut dma = PlaneDma::default();
    let open = control(LORES, 0, 8, 0x38, 0xE4);
    assert_eq!(span(&line(&mut dma, |_| open)), Some((0x38, 0xE0)));
    assert_eq!(span(&line(&mut dma, |_| open)), Some((0x18, 0xE0)));
    // A normal stop ends that state.
    let normal = control(LORES, 0, 8, 0x38, 0xD0);
    assert_eq!(span(&line(&mut dma, |_| normal)), Some((0x18, 0xD8)));
    assert_eq!(span(&line(&mut dma, |_| normal)), Some((0x38, 0xD8)));
}

#[test]
fn closing_the_window_or_the_dma_ends_the_fetch() {
    let normal = control(LORES, 0, 8, 0x38, 0xD0);
    let window = line(&mut PlaneDma::default(), |clock| Control {
        window: clock < 0x60,
        ..normal
    });
    assert_eq!(span(&window), Some((0x38, 0x62)));
    let dma = line(&mut PlaneDma::default(), |clock| Control {
        dma: clock < 0x60,
        ..normal
    });
    assert_eq!(span(&dma), Some((0x38, 0x60)));
    // Opening late starts a whole pattern where the window opens.
    let late = line(&mut PlaneDma::default(), |clock| Control {
        window: clock >= 0x50,
        ..normal
    });
    assert_eq!(span(&late), Some((0x50, 0xD8)));
    assert_eq!(late[0x50].fetch, Fetch::Plane(7));
}

/// Runs a line and makes every access. Returns the addresses of plane 1.
fn run(dma: &mut PlaneDma, control: Control, fmode: u16, line: u16) -> Vec<u32> {
    let mode = FetchMode::bitplanes(fmode);
    let mut addresses = Vec::new();
    for clock in 0..LINE {
        let step = dma.advance(Slot::short(clock), control);
        if let Fetch::Plane(plane) = step.fetch {
            let modulo = step
                .modulo
                .then(|| modulo_register(plane, fmode, 0x2C81, line));
            let address = dma.fetch(plane, mode, modulo);
            if plane == 0 {
                addresses.push(address);
            }
        }
    }
    addresses
}

#[test]
fn pointers_pass_the_line_and_add_the_modulo_of_their_playfield() {
    let mut dma = PlaneDma {
        modulo: [38, 0xFFD8],
        ..PlaneDma::default()
    };
    for plane in 0..6 {
        dma.write_pointer_high(plane, 0x0002);
        dma.write_pointer_low(plane, u16::from(plane) * 0x1000);
    }
    // The manual's example: 42 bytes and a modulo of 38 for a picture of 80.
    let scrolled = control(LORES, 0, 6, 0x30, 0xD0);
    let addresses = run(&mut dma, scrolled, 0, 0x2C);
    let expected: Vec<u32> = (0..21).map(|word| 0x2_0000 + 2 * word).collect();
    assert_eq!(addresses, expected);
    assert_eq!(dma.pointer[0], 0x2_0000 + 80);
    assert_eq!(dma.pointer[2], 0x2_2000 + 80);
    // Even planes: 42 - 40.
    assert_eq!(dma.pointer[1], 0x2_1000 + 2);
    assert_eq!(dma.pointer[5], 0x2_5000 + 2);
    assert_eq!(dma.pointer[6], 0);
}

#[test]
fn scan_doubling_selects_the_modulo_by_line() {
    // `DIWSTRT` = `$2C81`: the vertical start is even.
    for plane in 0..8 {
        assert_eq!(modulo_register(plane, BSCAN2, 0x2C81, 0x2C), 0);
        assert_eq!(modulo_register(plane, BSCAN2, 0x2C81, 0x2D), 1);
        assert_eq!(
            modulo_register(plane, 0, 0x2C81, 0x2D),
            usize::from(plane % 2)
        );
    }
}

#[test]
fn pointers_stay_in_chip_ram() {
    let mut dma = PlaneDma::default();
    dma.write_pointer_high(7, 0xFFFF);
    dma.write_pointer_low(7, 0xFFFF);
    assert_eq!(dma.fetch(7, FetchMode::Normal, None), 0x1F_FFFE);
    assert_eq!(dma.pointer[7], 0);
    dma.modulo = [0, 0x8001];
    dma.fetch(7, FetchMode::Normal, Some(1));
    assert_eq!(dma.pointer[7], 0x1F_8002);
}

/// Runs a fetch from slot `$38` in which plane 1 is fetched in slot `$3F`,
/// with a call of `write` in every slot. Returns the address of that fetch
/// and the pointer after it.
fn write_at(modulo: bool, write: impl Fn(u8, &mut PlaneDma)) -> (u32, u32) {
    let mut dma = PlaneDma {
        pointer: [0x1_2340; 8],
        modulo: [0x100, 0x200],
        ..PlaneDma::default()
    };
    let control = control(LORES, 0, 1, 0x38, 0xD0);
    let mut address = 0;
    for clock in 0x30..0x42 {
        if dma.advance(Slot::short(clock), control).fetch == Fetch::Plane(0) {
            assert_eq!(clock, 0x3F);
            address = dma.fetch(0, FetchMode::Normal, modulo.then_some(0));
        }
        write(clock, &mut dma);
    }
    (address, dma.pointer[0])
}

#[test]
fn a_pointer_write_in_the_slot_before_the_fetch_is_lost() {
    let low_at = |slot| {
        write_at(false, move |clock, dma| {
            if clock == slot {
                dma.write_pointer_low(0, 0x5000);
            }
        })
    };
    assert_eq!(low_at(0x3D), (0x1_5000, 0x1_5002));
    assert_eq!(low_at(0x3E), (0x1_2340, 0x1_2342));
    // After the fetch the write replaces the moved pointer.
    assert_eq!(low_at(0x40), (0x1_2340, 0x1_5000));
    // The two halves are two writes: here only the high one is in time.
    let both = write_at(false, |clock, dma| match clock {
        0x3D => dma.write_pointer_high(0, 0x0004),
        0x3E => dma.write_pointer_low(0, 0x5000),
        _ => {}
    });
    assert_eq!(both, (0x4_2340, 0x4_2342));
    // A write to another plane works, and does not touch this one.
    let other = write_at(false, |clock, dma| {
        if clock == 0x3E {
            dma.write_pointer_low(1, 0x5000);
            assert_eq!(dma.pointer[1], 0x1_5000);
        }
    });
    assert_eq!(other, (0x1_2340, 0x1_2342));
}

#[test]
fn a_modulo_write_in_the_slot_before_the_fetch_works_from_the_next() {
    let pointer = |slot, index| {
        write_at(true, move |clock, dma| {
            if clock == slot {
                dma.write_modulo(index, 0x0801);
            }
        })
        .1
    };
    assert_eq!(pointer(0x3D, 0), 0x1_2342 + 0x800);
    assert_eq!(pointer(0x3E, 0), 0x1_2342 + 0x100);
    assert_eq!(pointer(0x3D, 1), 0x1_2342 + 0x100);
}

#[test]
fn wide_fetch_modes_suppress_pointer_and_modulo_carries() {
    // 32-bit fetch modes (BPL32 and BPAGEM): 10 fetches of 4 bytes across a line.
    for fmode in [BPL32, BPAGEM] {
        let mut dma = PlaneDma {
            pointer: [0x2_0002, 0x2_1002, 0, 0, 0, 0, 0, 0],
            modulo: [2, 0xFFFE],
            ..PlaneDma::default()
        };
        let cfg = control(LORES, fmode, 2, 0x38, 0xC8);
        let addresses = run(&mut dma, cfg, fmode, 0x2C);
        let expected: Vec<u32> = (0..10).map(|step| 0x2_0002 + 4 * step).collect();
        assert_eq!(addresses, expected);
        // Final fetch at 0x2_0026 + 4 + 2 drops the carry from bit 1 -> 0x2_0028.
        assert_eq!(dma.pointer[0], 0x2_0028);
        // Final fetch at 0x2_1026 + 4 - 2 drops the carry from bit 1 -> 0x2_1024.
        assert_eq!(dma.pointer[1], 0x2_1024);
    }

    // 64-bit fetch mode (BPL32 | BPAGEM): 5 fetches of 8 bytes across a line.
    let wide = BPL32 | BPAGEM;
    let mut dma = PlaneDma {
        pointer: [0x3_0006, 0x3_1004, 0, 0, 0, 0, 0, 0],
        modulo: [2, 0xFFFC],
        ..PlaneDma::default()
    };
    let cfg = control(LORES, wide, 2, 0x38, 0xB8);
    let addresses = run(&mut dma, cfg, wide, 0x2C);
    let expected: Vec<u32> = (0..5).map(|step| 0x3_0006 + 8 * step).collect();
    assert_eq!(addresses, expected);
    // Final fetch at 0x3_0026 + 8 + 2 drops the carry from bit 2 -> 0x3_0028.
    assert_eq!(dma.pointer[0], 0x3_0028);
    // Final fetch at 0x3_1024 + 8 - 4 drops the carry from bit 2 -> 0x3_1020.
    assert_eq!(dma.pointer[1], 0x3_1020);

    // A late modulo write in 64-bit mode (slot n+1, age 1) still uses the
    // previous modulo with carry suppression.
    let mut dma = PlaneDma {
        pointer: [0x4_0006; 8],
        modulo: [2, 0],
        ..PlaneDma::default()
    };
    dma.write_modulo(0, 0x0010);
    dma.late.step();
    assert_eq!(dma.fetch(0, FetchMode::Wide64, Some(0)), 0x4_0006);
    assert_eq!(dma.pointer[0], 0x4_0008);
    // The next slot (n+2, age 0) sees the written modulo.
    dma.late.step();
    assert_eq!(dma.fetch(0, FetchMode::Wide64, Some(0)), 0x4_0008);
    assert_eq!(dma.pointer[0], 0x4_0020);

    // BSCAN2 selects BPL1MOD on lines matching DIWSTRT bit 8 (even line 0x2C)
    // and BPL2MOD on the opposite parity (odd line 0x2D), both with 64-bit
    // carry suppression for every plane.
    let doubled = wide | BSCAN2;
    let mut even_dma = PlaneDma {
        pointer: [0x5_0006, 0x5_1006, 0, 0, 0, 0, 0, 0],
        modulo: [2, 0xFFFC],
        ..PlaneDma::default()
    };
    run(
        &mut even_dma,
        control(LORES, doubled, 2, 0x38, 0xB8),
        doubled,
        0x2C,
    );
    assert_eq!(even_dma.pointer[0], 0x5_0028);
    assert_eq!(even_dma.pointer[1], 0x5_1028);

    let mut odd_dma = PlaneDma {
        pointer: [0x5_0004, 0x5_1004, 0, 0, 0, 0, 0, 0],
        modulo: [2, 0xFFFC],
        ..PlaneDma::default()
    };
    run(
        &mut odd_dma,
        control(LORES, doubled, 2, 0x38, 0xB8),
        doubled,
        0x2D,
    );
    assert_eq!(odd_dma.pointer[0], 0x5_0020);
    assert_eq!(odd_dma.pointer[1], 0x5_1020);
}
