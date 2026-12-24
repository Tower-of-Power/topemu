// SPDX-License-Identifier: MPL-2.0
//! Tests of the keyboard controller.

use alloc::vec::Vec;

use super::*;
use crate::clock::MICROSECOND;

const NOW: u64 = 1_000_000;

fn with_keyboard() -> KeyboardPort {
    let mut port = KeyboardPort::POWER_ON;
    port.plug(Some(Keyboard::POWER_ON), 0);
    port
}

/// Read every byte as soon as it is there, with the time since the last one.
fn drain(port: &mut KeyboardPort, mut now: u64) -> Vec<(u8, u64)> {
    let mut bytes = Vec::new();
    while let Some(next) = port.next_event() {
        port.advance(next - 1);
        assert_eq!(port.read(STATUS, next - 1), 0);
        assert_eq!(port.read(STATUS, next), FULL);
        bytes.push((port.read(DATA, next), next - now));
        now = next;
    }
    assert_eq!(port.read(STATUS, now + 10 * BYTE), 0);
    bytes
}

fn values(port: &mut KeyboardPort, now: u64) -> Vec<u8> {
    drain(port, now).into_iter().map(|(byte, _)| byte).collect()
}

// The speed and the parity are `official` \[1, section 10]; one stop bit is
// `inferred`, U-4756.
#[test]
fn a_byte_takes_eleven_bits_at_9600_bits_per_second() {
    assert_eq!(BYTE / MICROSECOND, 1_145);
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let bytes = drain(&mut port, NOW);
    assert_eq!(bytes, ANSWER.map(|byte| (byte, BYTE)));
}

#[test]
fn the_next_byte_is_sent_after_the_last_one_is_read() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let late = NOW + 20 * BYTE;
    port.advance(late);
    assert_eq!(port.next_event(), None);
    assert_eq!(port.read(DATA, late), ANSWER[0]);
    assert_eq!(port.next_event(), Some(late + BYTE));
    assert_eq!(port.read(DATA, late + BYTE - 1), 0);
    assert_eq!(port.next_event(), Some(late + BYTE));
    assert_eq!(port.read(DATA, late + BYTE), ANSWER[1]);
}

// `consensus` \[3]\[4] for the answers; `single-source (Geartowns)` for the
// first `A1h`.
#[test]
fn a_reset_is_answered_by_four_or_two_bytes() {
    let (long, short) = (&[0xb0, 0x7f, 0xe8, 0x25][..], &[0xb0, 0x7f][..]);
    for (commands, answer) in [
        (&[(STATUS, 0xa0)][..], long),
        (&[(STATUS, 0xa1)], short),
        (&[(STATUS, 0xa0), (STATUS, 0xa1)], long),
        (&[(STATUS, 0xa1), (STATUS, 0xa1)], short),
        (&[(STATUS, 0xa0), (STATUS, 0xa9), (STATUS, 0xa1)], short),
        (&[(STATUS, 0xa0), (DATA, 0x00), (STATUS, 0xa1)], long),
        (&[(DATA, 0xa1)], long),
        (&[(DATA, 0xa2)], long),
        (&[(DATA, 0xa0)], &[]),
        (&[(STATUS, 0xa2)], &[]),
    ] {
        let mut port = with_keyboard();
        for &(at, value) in commands {
            port.write(at, value, NOW);
        }
        assert_eq!(values(&mut port, NOW), answer, "{commands:x?}");
    }
}

#[test]
fn an_answer_replaces_the_bytes_that_wait() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let mut now = NOW + BYTE;
    assert_eq!(port.read(DATA, now), ANSWER[0]);
    // The second byte is in the buffer, two more wait.
    now += BYTE;
    port.write(DATA, RESET, now);
    assert_eq!(port.read(STATUS, now), 0);
    assert_eq!(values(&mut port, now), ANSWER);
}

#[test]
fn the_interrupt_needs_its_enable_and_a_byte() {
    let mut port = with_keyboard();
    port.write(INTERRUPT, 1, NOW);
    port.write(DATA, RESET, NOW);
    assert_eq!((port.interrupt(), port.read(INTERRUPT, NOW)), (false, 0));
    let mut now = NOW + BYTE;
    port.advance(now);
    assert_eq!((port.interrupt(), port.read(INTERRUPT, now)), (true, CAUSE));
    // The enable hides the request and keeps the cause.
    port.write(INTERRUPT, 0xfe, now);
    assert_eq!(
        (port.interrupt(), port.read(INTERRUPT, now)),
        (false, CAUSE)
    );
    port.write(INTERRUPT, 0xff, now);
    assert!(port.interrupt());
    // Reading the byte takes it back until the next one arrives.
    port.read(DATA, now);
    assert_eq!((port.interrupt(), port.read(INTERRUPT, now)), (false, 0));
    now += BYTE;
    port.advance(now);
    assert!(port.interrupt());
}

#[test]
fn resets_on_the_command_port_disable_the_interrupt() {
    for (at, value, enabled) in [
        (STATUS, RESET_ALL, false),
        (STATUS, RESET, false),
        (STATUS, 0xa9, true),
        (DATA, RESET, true),
        (DATA, RESET_DATA, true),
    ] {
        let mut port = with_keyboard();
        port.write(INTERRUPT, 1, NOW);
        port.write(at, value, NOW);
        assert_eq!(port.state().0.enabled, enabled, "{value:x}");
    }
}

// `choice`, U-4757.
#[test]
fn without_a_keyboard_no_byte_arrives() {
    let mut port = KeyboardPort::POWER_ON;
    port.write(INTERRUPT, 1, NOW);
    for (at, value) in [(STATUS, RESET_ALL), (STATUS, RESET), (DATA, RESET)] {
        port.write(at, value, NOW);
        assert_eq!(port.next_event(), None);
        assert_eq!(
            [DATA, STATUS, INTERRUPT].map(|at| port.read(at, NOW)),
            [0; 3]
        );
    }
    assert!(!port.interrupt());
}

#[test]
fn a_keyboard_can_come_and_go() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let mut now = NOW + BYTE;
    // One byte is in the buffer and stays.
    port.plug(None, now);
    assert_eq!(port.read(DATA, now), ANSWER[0]);
    assert_eq!(port.next_event(), None);
    now += BYTE;
    port.plug(Some(Keyboard::POWER_ON), now);
    assert_eq!(port.next_event(), None);
    port.write(STATUS, RESET_ALL, now);
    assert_eq!(values(&mut port, now), ANSWER);
}

#[test]
fn a_board_reset_empties_the_port() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    port.write(INTERRUPT, 1, NOW);
    port.advance(NOW + BYTE);
    port.reset();
    assert_eq!(port, with_keyboard());
}

#[test]
fn a_port_outside_the_three_reads_ones() {
    assert_eq!(with_keyboard().read(0x0606, NOW), 0xff);
}

#[test]
fn a_loaded_state_goes_on_and_is_checked() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let now = NOW + BYTE + 7;
    port.read(DATA, now);
    let (registers, keyboard) = port.state();
    let mut copy = KeyboardPort::POWER_ON;
    assert!(copy.restore(registers, keyboard, now).is_ok());
    assert_eq!(copy, port);
    assert_eq!(values(&mut copy, now), ANSWER[1..]);

    let (registers, keyboard) = (*registers, *keyboard.unwrap());
    let mut refused = |registers: &Registers, keyboard: Option<&Keyboard>, now| {
        assert!(copy.restore(registers, keyboard, now).is_err());
    };
    // Late, too early, no byte to send, no time for a byte, a full buffer.
    refused(&registers, Some(&keyboard), now + BYTE);
    refused(&registers, Some(&keyboard), now - 1);
    refused(&registers, None, now);
    refused(&registers, Some(&Keyboard::POWER_ON), now);
    refused(&Registers::POWER_ON, Some(&keyboard), now);
    let full = Registers {
        full: true,
        ..registers
    };
    refused(&full, Some(&keyboard), now);
    for (first, count) in [(32, 1), (0, 33)] {
        let bad = Keyboard {
            first,
            count,
            ..keyboard
        };
        refused(&registers, Some(&bad), now);
    }
}

#[test]
fn a_keyboard_with_queued_bytes_sends_them_when_plugged_in() {
    let mut port = with_keyboard();
    port.write(STATUS, RESET_ALL, NOW);
    let keyboard = port.state().1.copied();
    let mut other = KeyboardPort::POWER_ON;
    other.plug(keyboard, NOW);
    assert_eq!(values(&mut other, NOW), ANSWER);
}
