// SPDX-License-Identifier: MPL-2.0
//! Tests of the mouse, through a pad port.

use super::*;
use crate::pad::{OUTPUT, PORT_2, PadPorts, Unit};

/// A usual time between two edges.
const STEP: u64 = 100 * MICROSECOND;
/// A pause between two reports.
const FRAME: u64 = 16_000 * MICROSECOND;

/// A mouse in the second port, and the console that reads it.
struct Desk {
    ports: PadPorts,
    now: u64,
    common: bool,
}

impl Desk {
    fn new() -> Self {
        Self {
            ports: PadPorts::new([Unit::Empty, Unit::Mouse(Mouse::IDLE)]),
            now: FRAME,
            common: false,
        }
    }

    fn mouse(&mut self) -> &mut Mouse {
        match &mut self.ports.units[1] {
            Unit::Mouse(mouse) => mouse,
            _ => panic!("the mouse is in the second port"),
        }
    }

    /// Change the common line of the second port after a pause, and read the
    /// data lines.
    fn edge(&mut self, pause: u64) -> u8 {
        self.now += pause;
        self.common = !self.common;
        let output = if self.common { 0x2f } else { 0x0f };
        self.ports.write(OUTPUT, output, self.now);
        self.ports.read(PORT_2) & DATA
    }

    /// A report whose edges come after these pauses, as X and Y.
    fn report(&mut self, pauses: [u64; 4]) -> [i8; 2] {
        let [a, b, c, d] = pauses.map(|pause| self.edge(pause));
        [a << 4 | b, c << 4 | d].map(|byte| i8::from_le_bytes([byte]))
    }

    fn usual(&mut self) -> [i8; 2] {
        self.report([FRAME, STEP, STEP, STEP])
    }
}

// `official` \[1, section 10].
#[test]
fn a_report_has_four_parts_and_right_and_down_are_negative() {
    let mut desk = Desk::new();
    desk.mouse().move_by(0x25, -0x13);
    let parts = [FRAME, STEP, STEP, STEP].map(|pause| desk.edge(pause));
    assert_eq!(parts, [0x0d, 0x0b, 0x01, 0x03]);
    assert_eq!(desk.usual(), [0, 0]);
    desk.mouse().move_by(-1, 1);
    assert_eq!(desk.usual(), [1, -1]);
}

#[test]
fn a_large_movement_is_reported_once_and_whole() {
    let mut desk = Desk::new();
    desk.mouse().move_by(300, -200);
    let reports = [desk.usual(), desk.usual(), desk.usual(), desk.usual()];
    assert_eq!(reports, [[-127, 127], [-127, 73], [-46, 0], [0, 0]]);
}

#[test]
fn a_movement_during_a_report_waits_for_the_next_one() {
    let mut desk = Desk::new();
    desk.mouse().move_by(3, 0);
    let first = desk.edge(FRAME);
    desk.mouse().move_by(4, 5);
    let rest = [desk.edge(STEP), desk.edge(STEP), desk.edge(STEP)];
    assert_eq!((first, rest), (0x0f, [0x0d, 0x00, 0x00]));
    assert_eq!(desk.usual(), [-4, -5]);
}

// 150 us is `official` \[1, section 10]; that it is for the third edge, and the
// 1 ms, are `single-source (Geartowns)`, U-4755.
#[test]
fn a_long_pause_starts_a_new_report() {
    let us = MICROSECOND;
    for (edges, limit) in [(1, 1000 * us), (2, 150 * us), (3, 1000 * us)] {
        for late in [false, true] {
            let mut desk = Desk::new();
            desk.mouse().move_by(-0x12, -0x34);
            desk.edge(FRAME);
            for _ in 1..edges {
                desk.edge(STEP);
            }
            desk.mouse().move_by(-0x56, 0);
            let next = desk.edge(limit + u64::from(late));
            let on = [0x01, 0x02, 0x03, 0x04][edges];
            assert_eq!(next, if late { 0x05 } else { on });
            if late {
                // The rest of the new report; what the old one had is gone.
                let rest = [desk.edge(STEP), desk.edge(STEP), desk.edge(STEP)];
                assert_eq!(rest, [0x06, 0x00, 0x00]);
            }
        }
    }
}

// Reports can follow each other without a pause.
#[test]
fn the_fifth_edge_starts_the_next_report() {
    let mut desk = Desk::new();
    desk.mouse().move_by(-200, 0);
    assert_eq!(desk.usual(), [127, 0]);
    assert_eq!(desk.report([STEP; 4]), [73, 0]);
}

#[test]
fn only_an_edge_of_its_own_common_line_moves_a_mouse_on() {
    let mut desk = Desk::new();
    desk.mouse().move_by(-0x12, 0);
    assert_eq!(desk.edge(FRAME), 0x01);
    let now = desk.now;
    // The other port's common line, the trigger lines, the same value again.
    for output in [0x3f, 0x3c, 0x2f, 0x2f] {
        desk.ports.write(OUTPUT, output, now);
        assert_eq!(desk.ports.read(PORT_2) & DATA, 0x01);
    }
    assert_eq!(desk.edge(STEP), 0x02);
}

// `consensus` \[3]\[4].
#[test]
fn mouse_buttons_are_the_trigger_lines() {
    let mut desk = Desk::new();
    let mut read = |held, output| {
        desk.mouse().buttons = held;
        desk.ports.write(OUTPUT, output, FRAME);
        desk.ports.read(PORT_2)
    };
    assert_eq!(read(Buttons::NONE, 0x0f), 0x30);
    assert_eq!(read(Buttons::A, 0x0f), 0x20);
    assert_eq!(read(Buttons::B, 0x0f), 0x10);
    assert_eq!(read(Buttons::NONE, 0x07), 0x10);
    assert_eq!(read(Buttons::A, 0x07), 0x00);
    assert_eq!(read(Buttons::A, 0x0b), 0x20);
    assert_eq!(read(Buttons::NONE, 0x2f), 0x70);
}

#[test]
fn a_reset_forgets_the_movement() {
    let mut desk = Desk::new();
    desk.mouse().move_by(500, 500);
    desk.mouse().buttons = Buttons::A;
    desk.edge(FRAME);
    desk.ports.reset();
    desk.common = false;
    assert_eq!(desk.ports.read(PORT_2), 0x20);
    assert_eq!(desk.usual(), [0, 0]);
}

#[test]
fn a_huge_movement_stops_at_the_end_of_the_count() {
    let mut desk = Desk::new();
    desk.mouse().move_by(i32::MIN, i32::MAX);
    desk.mouse().move_by(i32::MIN, i32::MAX);
    assert_eq!(desk.usual(), [127, -127]);
    assert_eq!(desk.usual(), [127, -127]);
}

#[test]
fn a_loaded_mouse_is_checked() {
    let mouse = Mouse {
        part: 3,
        edge: 5,
        ..Mouse::IDLE
    };
    assert!(mouse.validate(5).is_ok());
    assert!(mouse.validate(4).is_err());
    assert!(Mouse { part: 4, ..mouse }.validate(5).is_err());
    let buttons = Buttons::from_bits(0x8000);
    assert!(Mouse { buttons, ..mouse }.validate(5).is_err());
}
