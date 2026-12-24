// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;

use super::*;

const US: u64 = MICROSECOND;
const BOTH: u8 = WITH_INTERRUPT | WITH_ANSWER;

fn send(cd: &mut Cd, command: u8) {
    for _ in 0..PARAMETERS {
        cd.write(0x04c4, 0);
    }
    cd.write(0x04c2, command);
}

/// Run the pending command.
fn finish(cd: &mut Cd) {
    let Some(time) = cd.next_event() else {
        panic!("no command runs");
    };
    cd.advance(time);
}

fn packets(cd: &mut Cd) -> Vec<[u8; 4]> {
    let mut packets = Vec::new();
    while cd.peek(0x04c0) & ANSWER != 0 {
        packets.push([(); 4].map(|()| cd.read(0x04c2)));
    }
    packets
}

fn answer(cd: &mut Cd, command: u8) -> Vec<[u8; 4]> {
    send(cd, command);
    finish(cd);
    packets(cd)
}

#[test]
fn each_command_answers_after_its_time() {
    for (code, micros, packet) in [
        (0x80, 1500, [0x00, 0x00, 0, 0]),
        (0x81, 1500, [0x00, 0x00, 0, 0]),
        (0x85, 1500, [0x00, 0x00, 0, 0]),
        (0x87, 1500, [0x01, 0x00, 0, 0]),
        (0x86, 2000, [0x00, 0x00, 0, 0]),
        (0x1f, 2000, [0x00, 0x00, 0, 0]),
        (0x9f, 2000, [0x01, 0x00, 0, 0]),
    ] {
        let mut cd = Cd::new(true);
        cd.advance(7 * US);
        assert_eq!(cd.read(0x04c0), READY);
        send(&mut cd, code | WITH_ANSWER);
        cd.advance((6 + micros) * US);
        assert_eq!((cd.read(0x04c0), cd.read(0x04c2)), (0, 0xff), "{code:02x}");
        cd.advance((7 + micros) * US);
        assert_eq!(cd.read(0x04c0), READY | ANSWER, "{code:02x}");
        assert_eq!(packets(&mut cd), [packet], "{code:02x}");
        assert_eq!(cd.read(0x04c0), READY);
    }
}

#[test]
fn an_unknown_command_is_refused_and_changes_nothing() {
    for code in [0x07, 0x1e, 0x82, 0x88, 0x9e] {
        let mut cd = Cd::new(true);
        cd.set_disc(true);
        assert_eq!(answer(&mut cd, code | WITH_ANSWER), [[0x01, 0, 0, 0]]);
        // The change is still to be reported.
        assert_eq!(answer(&mut cd, 0xa0), [[0x21, 0x08, 0, 0]]);
    }
}

#[test]
fn a_missing_or_changed_disc_is_reported() {
    let mut cd = Cd::new(false);
    for command in [0xa0, 0xa1, 0xa5, 0xa6, 0xa7, 0x3f] {
        assert_eq!(
            answer(&mut cd, command),
            [[0x00, 0x09, 0, 0]],
            "{command:02x}"
        );
    }
    assert_eq!(answer(&mut cd, 0xbf), [[0x01, 0x09, 0, 0]]);
    cd.set_disc(true);
    assert_eq!(answer(&mut cd, 0xa0), [[0x21, 0x08, 0, 0]]);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, 0x00, 0, 0]]);
    // Without a disc the change waits.
    cd.set_disc(false);
    assert_eq!(answer(&mut cd, 0xa0), [[0x00, 0x09, 0, 0]]);
    cd.set_disc(true);
    assert_eq!(answer(&mut cd, 0xa7), [[0x21, 0x08, 0, 0]]);
}

#[test]
fn a_command_without_the_answer_bit_is_silent() {
    for command in [0x80, 0x80 | WITH_INTERRUPT, 0x82 | WITH_INTERRUPT] {
        let mut cd = Cd::new(true);
        cd.write(0x04c0, REQUEST_ENABLE);
        send(&mut cd, command);
        assert_eq!(cd.read(0x04c0), 0);
        finish(&mut cd);
        assert_eq!((cd.read(0x04c0), cd.interrupt()), (READY, false));
    }
}

#[test]
fn the_interrupt_needs_its_bit_and_its_enable() {
    let mut cd = Cd::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    assert_eq!(answer(&mut cd, 0x80 | WITH_ANSWER).len(), 1);
    assert!(!cd.interrupt());
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    assert!(cd.interrupt());
    assert_eq!(cd.read(0x04c0), READY | ANSWER | REQUEST);
    // Reading the packet leaves the request, and so does the enable.
    packets(&mut cd);
    cd.write(0x04c0, 0);
    assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY | REQUEST));
    cd.write(0x04c0, REQUEST_ENABLE);
    assert!(cd.interrupt());
    cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    assert_eq!((cd.interrupt(), cd.read(0x04c0)), (false, READY));
}

#[test]
fn every_packet_left_requests_the_interrupt_again() {
    let mut cd = Cd::new(true);
    cd.write(0x04c0, REQUEST_ENABLE);
    for _ in 0..2 {
        send(&mut cd, 0x80 | BOTH);
        finish(&mut cd);
        cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    }
    for _ in 0..3 {
        cd.read(0x04c2);
        assert!(!cd.interrupt());
    }
    cd.read(0x04c2);
    assert!(cd.interrupt());
    cd.write(0x04c0, REQUEST | REQUEST_ENABLE);
    assert_eq!(packets(&mut cd).len(), 1);
    assert!(!cd.interrupt());
}

#[test]
fn the_last_command_decides_the_requests_of_the_packets_left() {
    let mut cd = Cd::new(true);
    for command in [0x80 | BOTH, 0x80 | BOTH, 0x80] {
        send(&mut cd, command);
        finish(&mut cd);
        cd.write(0x04c0, REQUEST);
    }
    assert_eq!(packets(&mut cd).len(), 2);
    assert_eq!(cd.read(0x04c0), READY);
}

#[test]
fn a_command_before_the_acknowledge_keeps_the_request_bits() {
    let mut cd = Cd::new(true);
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    packets(&mut cd);
    assert_eq!(answer(&mut cd, 0x80).len(), 1);
    cd.write(0x04c0, REQUEST);
    assert_eq!(answer(&mut cd, 0x80).len(), 0);
}

#[test]
fn a_command_starts_with_its_eighth_parameter() {
    let mut cd = Cd::new(true);
    cd.write(0x04c2, 0xa0);
    for value in 1..=8 {
        assert_eq!(cd.next_event(), None);
        cd.write(0x04c4, value);
    }
    assert_eq!(cd.next_event(), Some(1500 * US));
    finish(&mut cd);
    // The window keeps the last eight.
    for value in 1..=10 {
        cd.write(0x04c4, value);
    }
    assert_eq!(cd.parameters, [3, 4, 5, 6, 7, 8, 9, 10]);
    // The table of contents does not wait for them.
    let mut cd = Cd::new(true);
    cd.write(0x04c2, TABLE_OF_CONTENTS | WITH_ANSWER);
    assert_eq!(cd.next_event(), Some(2000 * US));
}

#[test]
fn a_new_command_replaces_one_without_an_answer() {
    let mut cd = Cd::new(true);
    send(&mut cd, 0xa0);
    cd.advance(1000 * US);
    send(&mut cd, 0xa2);
    assert_eq!(cd.next_event(), Some(3000 * US));
    cd.advance(3000 * US);
    assert_eq!(packets(&mut cd), [[0x01, 0, 0, 0]]);
}

#[test]
fn a_reset_drops_the_command_and_the_answers() {
    let mut cd = Cd::new(true);
    cd.set_disc(true);
    // Refused, so the change of the disc stays to be reported.
    send(&mut cd, 0x82 | BOTH);
    finish(&mut cd);
    send(&mut cd, 0x80 | BOTH);
    cd.write(0x04c4, 9);
    cd.write(0x04c0, RESET | REQUEST_ENABLE);
    assert_eq!((cd.read(0x04c0), cd.next_event()), (READY, None));
    assert!(!cd.interrupt());
    assert!(cd.validate(2000 * US).is_ok());
    send(&mut cd, 0x80 | BOTH);
    finish(&mut cd);
    // The enable came with the reset.
    assert!(cd.interrupt());
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
}

#[test]
fn a_reset_or_a_new_disc_before_the_answer() {
    let mut cd = Cd::new(true);
    send(&mut cd, 0xa0);
    cd.advance(1500 * US - 1);
    cd.set_disc(true);
    finish(&mut cd);
    assert_eq!(packets(&mut cd), [[0x21, 0x08, 0, 0]]);
    let now = cd.now;
    send(&mut cd, 0xa0);
    cd.advance(now + 1500 * US - 1);
    cd.write(0x04c0, RESET);
    cd.advance(now + 1500 * US);
    assert_eq!(cd.read(0x04c0), READY);
}

#[test]
fn an_answer_past_the_end_of_the_clock_stops_at_its_end() {
    let mut cd = Cd::new(true);
    cd.advance(u64::MAX - 1);
    send(&mut cd, 0xa0);
    assert_eq!(cd.next_event(), Some(u64::MAX));
    assert!(cd.validate(u64::MAX - 1).is_ok());
}

#[test]
fn a_full_queue_loses_the_packet() {
    let mut cd = Cd::new(true);
    // Start in the middle, so the ring wraps.
    for _ in 0..100 {
        answer(&mut cd, 0xa0);
    }
    for _ in 0..256 {
        send(&mut cd, 0xa0);
        finish(&mut cd);
    }
    send(&mut cd, 0xa2);
    finish(&mut cd);
    let all = packets(&mut cd);
    assert_eq!(all.len(), 256);
    assert!(all.iter().all(|packet| *packet == [0; 4]));
}

#[test]
fn state_validation() {
    let mut cd = Cd::new(true);
    cd.advance(10 * US);
    send(&mut cd, 0xa0);
    let ok = |cd: Cd, now| cd.validate(now).is_ok();
    assert!(ok(cd, 10 * US));
    assert!(!ok(cd, 11 * US));
    for time in [10 * US, 2011 * US] {
        let answer_at = Some(time);
        assert!(!ok(Cd { answer_at, ..cd }, 10 * US));
    }
    assert!(!ok(Cd { enables: 4, ..cd }, 10 * US));
    assert!(!ok(Cd { head: 1, ..cd }, 10 * US));
    assert!(!ok(Cd { head: QUEUE, ..cd }, 10 * US));
    assert!(!ok(
        Cd {
            waiting: QUEUE + 4,
            ..cd
        },
        10 * US
    ));
    let parameter_count = 9;
    assert!(!ok(
        Cd {
            parameter_count,
            ..cd
        },
        10 * US
    ));
    let (pending, parameter_count) = (true, 8);
    assert!(!ok(
        Cd {
            pending,
            parameter_count,
            ..cd
        },
        10 * US
    ));
}
