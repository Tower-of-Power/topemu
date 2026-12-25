// SPDX-License-Identifier: MPL-2.0

use alloc::vec::Vec;

use super::*;

const TALK_0: u8 = 0x3C;
const FLUSH: u8 = 0x31;
const LISTEN_3: u8 = 0x3B;
const TALK_3: u8 = 0x3F;

/// Ports with a unit in the first.
fn one() -> Ports {
    let mut ports = Ports::new();
    assert!(ports.plug(0, Unit::AppleJack));
    ports
}

fn full(ports: &mut Ports) {
    ports.transact(LISTEN_3, Data::new(&[0, FULL]));
}

fn talk(ports: &mut Ports, command: u8) -> Vec<u8> {
    let data = ports.transact(command, None).data;
    data.map_or_else(Vec::new, |data| data.as_slice().to_vec())
}

fn hold(ports: &mut Ports, switches: u32) {
    let input = Input {
        switches,
        ..Input::default()
    };
    assert!(ports.input(0, input));
}

fn roll(ports: &mut Ports, right: i32, down: i32) {
    let input = Input {
        switches: 0,
        right,
        down,
    };
    assert!(ports.input(0, input));
}

#[test]
fn after_a_reset_it_is_a_mouse() {
    let mut ports = one();
    assert!(talk(&mut ports, TALK_0).is_empty());
    roll(&mut ports, 1, -2);
    assert_eq!(talk(&mut ports, TALK_0), [0xFE, 0x81]);
    assert!(talk(&mut ports, TALK_0).is_empty());
    hold(&mut ports, switch::LEFT_TRIGGER);
    assert_eq!(talk(&mut ports, TALK_0), [0x00, 0x80]);
    hold(&mut ports, switch::RIGHT_TRIGGER);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x00]);
    hold(&mut ports, 0);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x80]);
    // A mouse has no other switches.
    hold(&mut ports, switch::GREEN);
    assert!(talk(&mut ports, TALK_0).is_empty());
    assert_eq!(talk(&mut ports, 0x3D), *b"appl\x01\x2C\x02\x02");
    assert!(talk(&mut ports, 0x3E).is_empty());
}

#[test]
fn the_full_form_has_every_switch() {
    let mut ports = one();
    // A switch that the mouse could not report comes with the full form.
    hold(&mut ports, switch::YELLOW);
    full(&mut ports);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x80, 0xFD, 0xFF]);
    for bit in 0..18 {
        let switches = 1 << bit;
        hold(&mut ports, switches);
        let report = talk(&mut ports, TALK_0);
        if switches & switch::ALL == 0 {
            // The first of them releases the one before.
            assert!(report.is_empty() || report == [0x80, 0x80, 0xFF, 0xFF]);
            continue;
        }
        let word = u32::from_be_bytes(report.try_into().unwrap());
        let expected = match bit {
            16 => 1 << 23,
            17 => 1 << 31,
            _ => switches,
        };
        assert_eq!(!word & 0x8080_FFFF, expected, "switch {bit}");
    }
    // Motion alone has four bytes, too.
    hold(&mut ports, 0);
    talk(&mut ports, TALK_0);
    roll(&mut ports, 2, 0);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x82, 0xFF, 0xFF]);
}

#[test]
fn a_long_motion_takes_several_reports() {
    let mut ports = one();
    roll(&mut ports, 100, -64);
    assert_eq!(talk(&mut ports, TALK_0), [0xC1, 0xBF]);
    assert_eq!(talk(&mut ports, TALK_0), [0xFF, 0xA5]);
    assert!(talk(&mut ports, TALK_0).is_empty());
    roll(&mut ports, i32::MAX, i32::MIN);
    roll(&mut ports, i32::MAX, i32::MIN);
    assert_eq!(talk(&mut ports, TALK_0), [0xC1, 0xBF]);
}

#[test]
fn a_flush_keeps_the_switches_and_a_reset_reports_them_again() {
    let mut ports = one();
    full(&mut ports);
    let input = Input {
        switches: switch::RED,
        right: 9,
        down: 9,
    };
    assert!(ports.input(0, input));
    ports.transact(FLUSH, None);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x80, 0xBF, 0xFF]);
    assert!(talk(&mut ports, TALK_0).is_empty());
    ports.transact(0, None);
    // A mouse again.
    assert!(talk(&mut ports, TALK_0).is_empty());
    full(&mut ports);
    assert_eq!(talk(&mut ports, TALK_0), [0x80, 0x80, 0xBF, 0xFF]);
}

#[test]
fn it_knows_two_handlers() {
    let mut ports = one();
    for (asked, kept) in [(0x46, 0x46), (0x02, 0x46), (0x04, 0x46), (0x01, 0x01)] {
        ports.transact(LISTEN_3, Data::new(&[0, asked]));
        assert_eq!(talk(&mut ports, TALK_3)[1], kept);
    }
}

#[test]
fn two_controllers_get_their_own_addresses() {
    let mut ports = one();
    assert!(ports.plug(1, Unit::AppleJack));
    // The driver moves whichever answered, then asks address 3 again.
    let mut rounds = 0;
    while !talk(&mut ports, TALK_3).is_empty() {
        ports.transact(LISTEN_3, Data::new(&[8 + rounds, 0xFE]));
        rounds += 1;
        assert!(rounds < 8, "the controllers do not separate");
    }
    let [first, second] = ports.0.map(|port| port.unit.link.address);
    assert!(first >= 8 && second >= 8 && first != second);
    // One asks for service while the host talks to the other.
    let right = Input {
        right: 1,
        ..Input::default()
    };
    assert!(ports.input(1, right));
    let outcome = ports.transact(first << 4 | 0xC, None);
    assert_eq!((outcome.data, outcome.service_request), (None, true));
    assert_eq!(talk(&mut ports, second << 4 | 0xC), [0x80, 0x81]);
}

#[test]
fn plugging_in_starts_a_new_unit() {
    let mut ports = one();
    full(&mut ports);
    hold(&mut ports, switch::UP);
    let used = ports;
    assert!(ports.plug(0, Unit::AppleJack));
    assert_eq!(ports, used);
    assert!(ports.plug(0, Unit::Empty));
    assert_eq!(ports, Ports::new());
    assert!(!ports.input(0, Input::default()));
    assert!(!ports.plug(2, Unit::Empty) && !ports.input(2, Input::default()));
    assert_eq!((ports.unit(0), ports.unit(2)), (Some(Unit::Empty), None));
}

#[test]
fn a_state_that_no_port_can_have_is_refused() {
    let good = one().0[0];
    assert!(good.is_valid(0) && Port::empty(1).is_valid(1));
    // Each port has its own seed.
    assert!(!Port::empty(1).is_valid(0));
    let bad = |change: fn(&mut Port)| {
        let mut port = good;
        change(&mut port);
        !port.is_valid(0)
    };
    assert!(bad(|port| port.unit.held = 1 << 3));
    assert!(bad(|port| port.unit.reported = 1 << 18));
    assert!(bad(|port| port.unit.link.handler = 2));
    assert!(bad(|port| port.unit.link.default = [4, MOUSE]));
    assert!(bad(|port| port.unit.link.random = 0));
    assert!(bad(|port| {
        port.plugged = false;
        port.unit.held = switch::UP;
    }));
}
