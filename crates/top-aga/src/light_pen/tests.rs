// SPDX-License-Identifier: MPL-2.0

use super::{LPEN, LPENDIS, LightPen};
use crate::beam::Standard;
use crate::counter::{Blank, Counter, LOF, LOL};

const HIT: Counter = Counter {
    line: 0x0123,
    clock: 0x98,
    long_field: false,
    long_line: false,
};
const LIVE: Counter = Counter {
    line: 0x0210,
    clock: 0x40,
    long_field: true,
    long_line: true,
};

#[test]
fn first_falling_edge_freezes_both_coordinates_with_live_status_bits() {
    let mut pen = LightPen::RESET;
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x1040);
    pen.step(&HIT, LPEN, false, Blank::Outside);
    pen.step(&LIVE, LPEN, true, Blank::Outside);
    pen.step(&LIVE, LPEN, false, Blank::Outside);

    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x2398);
    assert_eq!(
        pen.vposr(&LIVE, Standard::Ntsc, LPEN, 0),
        LOF | LOL | 0x3301
    );
    assert_eq!(pen.vhposr(&LIVE, LPEN, LPENDIS), 0x1040);
    assert_eq!(
        pen.vposr(&LIVE, Standard::Pal, LPEN, LPENDIS),
        LOF | LOL | 0x2302
    );
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x2398);
}

#[test]
fn disabling_lpen_releases_and_a_held_low_pin_does_not_retrigger() {
    let mut pen = LightPen::RESET;
    pen.step(&HIT, 0, false, Blank::Outside);
    pen.step(&HIT, LPEN, false, Blank::Outside);
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x1040);
    pen.step(&HIT, LPEN, true, Blank::Outside);
    pen.step(&HIT, LPEN, false, Blank::Outside);
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x2398);
    pen.step(&HIT, 0, false, Blank::Outside);
    pen.step(&HIT, LPEN, false, Blank::Outside);
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x1040);
}

#[test]
fn blank_freezes_without_a_pen_and_releases_at_its_end() {
    let mut pen = LightPen::RESET;
    pen.step(&HIT, LPEN, true, Blank::Inside);
    pen.step(&LIVE, LPEN, true, Blank::Inside);
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x2398);
    pen.step(&LIVE, LPEN, false, Blank::Last);
    pen.step(&HIT, LPEN, false, Blank::Outside);
    assert_eq!(pen.vhposr(&LIVE, LPEN, 0), 0x1040);
}
