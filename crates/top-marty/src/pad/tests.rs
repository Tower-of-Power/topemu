// SPDX-License-Identifier: MPL-2.0
//! Tests of the pad ports.

use super::*;

/// Outputs with both trigger lines high, and each level of the common lines.
const COMMON_LOW: u8 = 0x0f;
const COMMON_HIGH: u8 = 0x3f;

const DIRECTIONS: [(Buttons, u8); 4] = [
    (Buttons::UP, 0x01),
    (Buttons::DOWN, 0x02),
    (Buttons::LEFT, 0x04),
    (Buttons::RIGHT, 0x08),
];

/// Read the unit in the first port with this output.
fn read(unit: Unit, output: u8) -> u8 {
    let mut ports = PadPorts::new([unit, Unit::Empty]);
    ports.write(OUTPUT, output, 0);
    ports.read(PORT_1)
}

// `consensus` \[3]\[4].
#[test]
fn an_empty_port_returns_its_outputs() {
    let mut ports = PadPorts::new([Unit::Empty; 2]);
    assert_eq!([ports.read(PORT_1), ports.read(PORT_2)], [0x3f, 0x3f]);
    for (output, values) in [
        (0x00, [0x0f, 0x0f]),
        (0x01, [0x1f, 0x0f]),
        (0x02, [0x2f, 0x0f]),
        (0x04, [0x0f, 0x1f]),
        (0x08, [0x0f, 0x2f]),
        (0x10, [0x4f, 0x0f]),
        (0x20, [0x0f, 0x4f]),
        (0xc0, [0x0f, 0x0f]),
    ] {
        ports.write(OUTPUT, output, 0);
        assert_eq!([ports.read(PORT_1), ports.read(PORT_2)], values);
        assert_eq!(ports.output(), output);
    }
    assert_eq!(ports.read(OUTPUT), 0xff);
    ports.write(PORT_1, 0x3f, 0);
    ports.write(PORT_2, 0x3f, 0);
    assert_eq!(ports.output(), 0xc0);
}

// `single-source (Geartowns)`.
#[test]
fn a_board_reset_releases_the_trigger_lines_only() {
    let mut ports = PadPorts::new([Unit::Empty; 2]);
    ports.write(OUTPUT, 0x30, 0);
    ports.reset();
    assert_eq!(ports.output(), 0x0f);
}

// `official` \[1, section 10].
#[test]
fn run_and_select_are_pairs_of_directions() {
    for unit in [Unit::Console, Unit::SixButton] {
        let data = |held| read(unit(held), COMMON_LOW) & 0x3f;
        assert_eq!(data(Buttons::NONE), 0x3f);
        for (held, line) in DIRECTIONS {
            assert_eq!(data(held), 0x3f - line);
        }
        assert_eq!(data(Buttons::SELECT), 0x3c);
        assert_eq!(data(Buttons::RUN), 0x33);
        assert_eq!(data(Buttons::RUN.with(Buttons::UP)), 0x32);
        assert_eq!(data(Buttons::A), 0x2f);
        assert_eq!(data(Buttons::B), 0x1f);
    }
}

// `consensus` \[3]\[4].
#[test]
fn the_console_pad_ignores_the_common_line_but_for_zoom() {
    for (held, value) in [
        (Buttons::NONE, 0x3f),
        (Buttons::UP, 0x3e),
        (Buttons::RUN, 0x33),
        (Buttons::A, 0x2f),
        (Buttons::C, 0x3f),
    ] {
        assert_eq!(read(Unit::Console(held), COMMON_LOW), value);
        assert_eq!(read(Unit::Console(held), COMMON_HIGH), value);
        let both = held.with(Buttons::ZOOM);
        assert_eq!(read(Unit::Console(both), COMMON_LOW), value);
        assert_eq!(read(Unit::Console(both), COMMON_HIGH), value + 0x40);
    }
}

// `official` \[1, section 10].
#[test]
fn a_low_trigger_output_hides_its_button() {
    let held = |output| read(Unit::Console(Buttons::NONE), output);
    assert_eq!([held(0x00), held(0x01), held(0x02)], [0x0f, 0x1f, 0x2f]);
    let held = |output| read(Unit::Console(Buttons::A), output);
    assert_eq!([held(0x00), held(0x01), held(0x02)], [0x0f, 0x0f, 0x2f]);
}

// The buttons are `consensus` \[3]\[4]; bit 7 and the triggers are U-4754.
#[test]
fn the_common_line_selects_the_other_buttons_of_the_six_button_pad() {
    for (held, line) in [
        (Buttons::NONE, 0),
        (Buttons::Z, 0x01),
        (Buttons::Y, 0x02),
        (Buttons::X, 0x04),
        (Buttons::C, 0x08),
    ] {
        assert_eq!(read(Unit::SixButton(held), COMMON_LOW), 0xbf);
        assert_eq!(read(Unit::SixButton(held), COMMON_HIGH), 0xff - line);
    }
    for (held, _) in DIRECTIONS {
        assert_eq!(read(Unit::SixButton(held), COMMON_HIGH), 0xff);
    }
    for held in [Buttons::RUN, Buttons::SELECT, Buttons::ZOOM] {
        assert_eq!(read(Unit::SixButton(held), COMMON_HIGH), 0xff);
    }
    let both = Buttons::A.with(Buttons::B);
    for (held, lines) in [
        (Buttons::NONE, 0x30),
        (Buttons::A, 0x20),
        (Buttons::B, 0x10),
        (both, 0x00),
    ] {
        for triggers in 0..4 {
            let pad = Unit::SixButton(held);
            assert_eq!(read(pad, triggers), 0x8f | lines);
            assert_eq!(read(pad, 0x30 | triggers), 0xcf | lines);
        }
    }
}

#[test]
fn units_can_change_places() {
    let mut ports = PadPorts::new([Unit::Console(Buttons::UP), Unit::SixButton(Buttons::Z)]);
    ports.write(OUTPUT, 0x2f, 0);
    assert_eq!([ports.read(PORT_1), ports.read(PORT_2)], [0x3e, 0xfe]);
    ports.write(OUTPUT, 0x1f, 0);
    assert_eq!([ports.read(PORT_1), ports.read(PORT_2)], [0x3e, 0xbf]);
    ports.units.swap(0, 1);
    assert_eq!([ports.read(PORT_1), ports.read(PORT_2)], [0xfe, 0x3e]);
}

#[test]
fn loaded_buttons_are_checked() {
    assert!(Buttons::from_bits(0x1fff).validate().is_ok());
    assert!(Buttons::from_bits(0x2000).validate().is_err());
}

#[test]
fn a_unit_comes_back_from_its_state() {
    let held = Buttons::UP.with(Buttons::Z);
    let mut mouse = Mouse::IDLE;
    mouse.move_by(3, -4);
    mouse.common_edge(5);
    let units = [
        Unit::Empty,
        Unit::Console(held),
        Unit::SixButton(held),
        Unit::Mouse(mouse),
    ];
    for unit in units {
        assert_eq!(UnitState::from(unit).unit(5), Ok(unit));
    }
    // A mouse that knows a later edge, and what a unit does not have.
    assert!(UnitState::from(Unit::Mouse(mouse)).unit(4).is_err());
    let empty = UnitState::EMPTY;
    for state in [
        UnitState { kind: 4, ..empty },
        UnitState { held, ..empty },
        UnitState { mouse, ..empty },
        UnitState {
            kind: 1,
            mouse,
            ..empty
        },
        UnitState {
            kind: 3,
            held,
            ..empty
        },
        UnitState {
            kind: 1,
            held: Buttons::from_bits(0x8000),
            ..empty
        },
    ] {
        assert!(state.unit(5).is_err(), "{state:?}");
    }
}
