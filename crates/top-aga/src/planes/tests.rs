// SPDX-License-Identifier: MPL-2.0
//! Tests of the bit-plane sequencer. The word counts are those of the
//! hardware manual, chapter 3, tables 3-13 and 3-14.

extern crate std;

use std::vec::Vec;

use super::*;
use crate::lisa::{BPAGEM, BPL32, HIRES, SHRES};
use crate::slot::words_per_slot;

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
    let mut addresses = Vec::new();
    for clock in 0..LINE {
        let step = dma.advance(Slot::short(clock), control);
        if let Fetch::Plane(plane) = step.fetch {
            let modulo = step
                .modulo
                .then(|| modulo_register(plane, fmode, 0x2C81, line));
            let address = dma.fetch(plane, 1, modulo);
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
    assert_eq!(dma.fetch(7, 1, None), 0x1F_FFFE);
    assert_eq!(dma.pointer[7], 0);
    dma.modulo = [0, 0x8001];
    dma.fetch(7, 1, Some(1));
    assert_eq!(dma.pointer[7], 0x1F_8002);
}
