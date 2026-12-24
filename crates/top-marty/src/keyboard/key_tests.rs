// SPDX-License-Identifier: MPL-2.0
//! Tests of the keys: codes, messages and repeat.

use alloc::vec::Vec;

use super::keys::{ALT, CTRL, SHIFT, is_key, keys};
use super::*;

const NOW: u64 = 1_000_000;
const MS: u64 = 1_000 * MICROSECOND;
const A: u8 = 0x1e;
const S: u8 = 0x1f;

fn with_keyboard() -> KeyboardPort {
    let mut port = KeyboardPort::POWER_ON;
    port.plug(Some(Keyboard::POWER_ON), 0);
    port
}

/// Read each byte as soon as it is there until this time, with its time.
fn listen(port: &mut KeyboardPort, end: u64) -> Vec<(u8, u64)> {
    let mut bytes = Vec::new();
    while let Some(next) = port.next_event().filter(|&next| next <= end) {
        if port.read(STATUS, next) == FULL {
            bytes.push((port.read(DATA, next), next));
        }
    }
    port.advance(end);
    bytes
}

fn values(port: &mut KeyboardPort, end: u64) -> Vec<u8> {
    listen(port, end)
        .into_iter()
        .map(|(byte, _)| byte)
        .collect()
}

/// Times of the repeats that the port gives until this time.
fn repeats(port: &mut KeyboardPort, end: u64) -> Vec<u64> {
    let bytes = listen(port, end);
    let times = bytes.iter().filter(|(byte, _)| *byte == REPEAT);
    // The first byte arrives one byte time after the repeat.
    times.map(|(_, time)| time - BYTE).collect()
}

#[test]
fn every_key_has_one_code_and_one_name() {
    let all: Vec<_> = keys().collect();
    assert_eq!(all.len(), 117);
    for (index, (code, name)) in all.iter().enumerate() {
        assert!(is_key(*code));
        for (other, other_name) in &all[..index] {
            assert!(other < code && other_name != name, "{name}");
        }
    }
    assert_eq!((0..=0xff).filter(|&code| is_key(code)).count(), all.len());
}

// `consensus` \[3]\[4].
#[test]
fn the_keys_have_the_codes_of_the_references() {
    for (name, code) in [
        ("escape", 0x01),
        ("backspace", 0x0f),
        ("tab", 0x10),
        ("return", 0x1d),
        ("a", 0x1e),
        ("bracket-right", 0x29),
        ("z", 0x2a),
        ("space", 0x35),
        ("pad-7", 0x3a),
        ("pad-6", 0x40),
        ("pad-1", 0x42),
        ("pad-point", 0x47),
        ("insert", 0x48),
        ("delete", 0x4b),
        ("up", 0x4d),
        ("left", 0x4f),
        ("down", 0x50),
        ("right", 0x51),
        ("control", CTRL),
        ("shift", SHIFT),
        ("capitals", 0x55),
        ("katakana", 0x5a),
        ("pf-12", 0x5b),
        ("alt", ALT),
        ("pf-1", 0x5d),
        ("pf-10", 0x66),
        ("pf-11", 0x69),
        ("page-back", 0x6e),
        ("page-forward", 0x70),
        ("execute", 0x73),
        ("break", 0x7c),
        ("copy", 0x7d),
    ] {
        assert!(keys().any(|key| key == (code, name)), "{name}");
    }
}

#[test]
fn a_key_sends_two_bytes_when_pressed_and_when_released() {
    let mut port = with_keyboard();
    port.write(INTERRUPT, 1, NOW);
    assert!(port.press(A, NOW));
    assert!(port.press(A, NOW));
    port.advance(NOW + BYTE);
    assert!(port.interrupt());
    assert_eq!(port.read(DATA, NOW + BYTE), 0xa0);
    assert_eq!(values(&mut port, NOW + 5 * BYTE), [A]);
    port.release(A, NOW + 5 * BYTE);
    port.release(A, NOW + 5 * BYTE);
    assert_eq!(values(&mut port, NOW + 9 * BYTE), [0xb0, A]);
}

#[test]
fn control_and_shift_mark_the_messages_of_other_keys_and_their_own_press() {
    let mut port = with_keyboard();
    let mut expected = Vec::new();
    for (code, press, flags) in [
        (CTRL, true, 0xa8),
        (SHIFT, true, 0xac),
        (A, true, 0xac),
        (CTRL, false, 0xb4),
        (A, false, 0xb4),
        (ALT, true, 0xa4),
        (SHIFT, false, 0xb0),
        (ALT, false, 0xb0),
    ] {
        if press {
            assert!(port.press(code, NOW));
        } else {
            port.release(code, NOW);
        }
        expected.extend([flags, code]);
    }
    assert_eq!(values(&mut port, NOW + 100 * MS), expected);
}

#[test]
fn a_held_key_repeats_until_its_release() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    let first = NOW + 400 * MS;
    let end = first + 100 * MS;
    let times = [0, 30, 60, 90].map(|step| first + step * MS);
    assert_eq!(repeats(&mut port, end), times);
    port.release(A, end);
    assert_eq!(values(&mut port, end + 2_000 * MS), [0xb0, A]);
    assert_eq!(port.next_event(), None);
}

#[test]
fn a_repeat_shows_control_and_shift() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    port.press(SHIFT, NOW);
    let end = NOW + 410 * MS;
    assert_eq!(values(&mut port, end), [0xa0, A, 0xa4, SHIFT, 0xf4, A]);
}

#[test]
fn the_last_key_pressed_repeats() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    port.press(S, NOW + 100 * MS);
    // The release of the other key does not stop it.
    port.release(A, NOW + 200 * MS);
    let end = NOW + 510 * MS;
    let bytes = values(&mut port, end);
    assert_eq!(bytes, [0xa0, A, 0xa0, S, 0xb0, A, 0xf0, S]);
    port.release(S, end);
    assert_eq!(values(&mut port, end + 1_000 * MS), [0xb0, S]);
}

#[test]
fn control_shift_and_alt_do_not_repeat() {
    for code in [CTRL, SHIFT, ALT] {
        let mut port = with_keyboard();
        port.press(code, NOW);
        assert_eq!(listen(&mut port, NOW + 2_000 * MS).len(), 2);
    }
}

#[test]
fn commands_choose_the_delay_and_the_time_between_repeats() {
    for (command, delay, interval) in [
        (0xa9, 400, 30),
        (0xaa, 500, 30),
        (0xab, 300, 30),
        (0xac, 400, 50),
        (0xad, 400, 30),
        (0xae, 400, 20),
        // These are none, and a reset goes back to the first choice.
        (0xa8, 400, 30),
        (0xaf, 400, 30),
    ] {
        let mut port = with_keyboard();
        port.write(STATUS, command, NOW);
        port.press(A, NOW);
        let first = NOW + delay * MS;
        let times = [first, first + interval * MS];
        let end = first + (interval + 5) * MS;
        assert_eq!(repeats(&mut port, end), times, "{command:x}");
        port.release(A, end);
        port.write(STATUS, RESET, end);
        assert_eq!(values(&mut port, end + 100 * MS), ANSWER[..2]);
        port.press(A, NOW + 10_000 * MS);
        let first = NOW + 10_400 * MS;
        let times = [first, first + 30 * MS];
        assert_eq!(repeats(&mut port, first + 40 * MS), times);
    }
}

#[test]
fn the_queue_keeps_room_for_the_release_of_each_key_held() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    // Nobody reads: the key repeats until only its release fits.
    let end = NOW + 5_000 * MS;
    port.advance(end);
    assert!(!port.press(S, end));
    port.release(A, end);
    // One byte was in the buffer and 31 in the queue.
    let mut bytes = Vec::from([port.read(DATA, end)]);
    bytes.extend(values(&mut port, end + 1_000 * MS));
    assert_eq!(bytes.len(), 32);
    assert_eq!(bytes[30..], [0xb0, A]);
    let messages: Vec<_> = bytes.chunks(2).collect();
    assert!(messages.iter().all(|message| message[1] == A));
    // The key that did not fit can be pressed again.
    assert!(port.press(S, end + 1_000 * MS));
}

#[test]
fn a_reset_with_many_keys_held_loses_no_release() {
    let mut port = with_keyboard();
    let mut now = NOW;
    let mut held = Vec::new();
    for (code, _) in keys() {
        if port.press(code, now) {
            held.push(code);
        }
        now += 10 * MS;
        values(&mut port, now);
    }
    // 4 + 2 * (2 + 12) = 32: the thirteenth is the last.
    assert_eq!(held.len(), 13);
    port.write(DATA, RESET, now);
    for &code in &held {
        port.release(code, now);
    }
    let bytes = values(&mut port, now + 1_000 * MS);
    let releases: Vec<_> = held.iter().flat_map(|&code| [0xb0, code]).collect();
    assert!(bytes.ends_with(&releases));
}

// `choice`, U-4758: the keys held follow the answer.
#[test]
fn a_reset_reports_the_keys_that_are_held_and_ends_the_repeat() {
    for reset in [RESET_ALL, RESET] {
        let mut port = with_keyboard();
        port.press(S, NOW);
        port.press(A, NOW);
        port.write(STATUS, reset, NOW);
        let bytes = values(&mut port, NOW + 1_000 * MS);
        let start = if reset == RESET { 2 } else { 4 };
        assert_eq!(bytes[..start], ANSWER[..start]);
        assert_eq!(bytes[start..], [0xa0, A, 0xa0, S]);
        port.release(A, NOW + 1_000 * MS);
        assert_eq!(values(&mut port, NOW + 1_010 * MS), [0xb0, A]);
    }
}

#[test]
fn a_reset_on_the_data_port_keeps_the_repeat() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    port.write(DATA, RESET, NOW);
    let bytes = values(&mut port, NOW + 410 * MS);
    assert_eq!(bytes, [0xb0, 0x7f, 0xe8, 0x25, 0xa0, A, 0xf0, A]);
}

#[test]
fn a_board_reset_keeps_the_keys_held() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    port.reset();
    assert_eq!(port.next_event(), None);
    assert!(port.state().1.unwrap().is_held(A));
    port.release(A, NOW);
    assert_eq!(values(&mut port, NOW + 10 * MS), [0xb0, A]);
}

#[test]
fn no_such_key_and_no_keyboard() {
    let mut port = with_keyboard();
    for code in [0x00, 0x41, 0x54, 0x7e, 0x80 | A, 0xff] {
        assert!(!port.press(code, NOW), "{code:x}");
        port.release(code, NOW);
    }
    assert_eq!(port.next_event(), None);
    let mut port = KeyboardPort::POWER_ON;
    assert!(!port.press(A, NOW));
}

// The owner may bring the port up to date as rarely or as often as it likes.
#[test]
fn the_steps_of_the_owner_do_not_matter() {
    let run = |step: u64| {
        let mut port = with_keyboard();
        port.press(A, NOW);
        port.press(SHIFT, NOW + 3 * BYTE);
        let end = NOW + 600 * MS;
        let mut now = NOW + 3 * BYTE;
        while now < end {
            now = (now + step).min(end);
            port.advance(now);
        }
        (port.clone(), values(&mut port, end + 100 * MS))
    };
    assert_eq!(run(600 * MS), run(MS / 3));
}

#[test]
fn a_loaded_keyboard_is_checked() {
    let mut port = with_keyboard();
    port.press(A, NOW);
    let good = *port.state().1.unwrap();
    assert!(good.validate(NOW).is_ok());
    let due = NOW + 400 * MS;
    let mut held = Held::NONE;
    held.set(0x41, true);
    // A reset and then the releases would not fit.
    let mut many = Held::NONE;
    for (code, _) in keys().take(15) {
        many.set(code, true);
    }
    let mut control = Held::NONE;
    control.set(CTRL, true);
    for bad in [
        Keyboard {
            held: many,
            repeat_at: None,
            count: 0,
            ..good
        },
        Keyboard {
            held: control,
            repeat_key: CTRL,
            ..good
        },
        Keyboard {
            repeat_at: Some(NOW),
            ..good
        },
        Keyboard {
            repeat_at: Some(due + 101 * MS),
            ..good
        },
        Keyboard {
            repeat_key: S,
            ..good
        },
        Keyboard { count: 31, ..good },
        Keyboard { delay: 0, ..good },
        Keyboard {
            interval: 0,
            ..good
        },
        Keyboard {
            held,
            repeat_at: None,
            ..good
        },
    ] {
        assert!(bad.validate(NOW).is_err());
    }
}
