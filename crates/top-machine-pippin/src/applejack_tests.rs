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
    assert_eq!(ports.switches(2), None);
    assert_eq!(ports.keys(2), None);
    assert_eq!(ports.mouse_button(2), None);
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

#[test]
fn mouse_and_applejack_contend_then_move_apart() {
    let mut ports = one();
    assert!(ports.plug(1, Unit::Mouse));
    assert!(!ports.input(1, Input::default()));
    assert!(!ports.mouse(0, true, 0, 0));
    roll(&mut ports, 5, 6);
    assert!(ports.mouse(1, true, 70, 0));
    // The pressed button wins the first collision. Move only that mouse.
    assert_eq!(talk(&mut ports, TALK_0), [0, 0xBF]);
    ports.transact(LISTEN_3, Some(Data::word(0x08FE)));
    assert_eq!(talk(&mut ports, TALK_0), [0x86, 0x85]);
    assert_eq!(talk(&mut ports, 0x8C), [0, 0x87]);
    full(&mut ports);
    assert_eq!(talk(&mut ports, TALK_3)[1], FULL);
    assert_eq!(talk(&mut ports, 0x8F)[1], MOUSE);
    assert!(ports.plug(1, Unit::Keyboard));
    assert!(ports.keys(1).is_some());
    assert_eq!(ports.mouse_button(1), None);
    assert!(talk(&mut ports, 0x8F).is_empty());
}

#[test]
fn a_port_refuses_multiple_devices_or_hidden_controller_state() {
    let mut ports = one();
    assert!(ports.plug(0, Unit::Keyboard));
    assert!(ports.plug(1, Unit::Mouse));
    let [mut keys, mut mouse] = ports.0;
    assert!(keys.is_valid(0) && mouse.is_valid(1));
    keys.mouse = mouse.mouse;
    assert!(!keys.is_valid(0));
    mouse.unit.right = 1;
    assert!(!mouse.is_valid(1));
    assert!(!ports.set_keys(1, [1, 0]));
    assert!(ports.plug(0, Unit::Empty));
    assert!(!ports.set_keys(0, [1, 0]));
}
