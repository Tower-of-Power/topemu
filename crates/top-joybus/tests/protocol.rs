// SPDX-License-Identifier: MPL-2.0
//! Checks, commands and frame parsing against references 1 and 2 of the
//! crate header.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_joybus::{
    Command, Controller, NO_PAK_CRC, PIF_RAM_BYTES, address_check, address_valid, address_word,
    button, data_crc, marker, parse,
};

#[test]
fn address_checks() {
    // One table entry per address bit, from bit 15 down.
    let terms = [
        0x01, 0x1a, 0x0d, 0x1c, 0x0e, 0x07, 0x19, 0x16, 0x0b, 0x1f, 0x15,
    ];
    for (index, term) in terms.iter().enumerate() {
        assert_eq!(address_check(0x8000 >> index), *term);
    }
    assert_eq!(address_word(0x8000), 0x8001);
    assert_eq!(address_word(0xc000), 0xc01b);
    for block in 0..0x800u16 {
        let word = address_word(block << 5);
        assert!(address_valid(word));
        assert!(!address_valid(word ^ 1));
    }
}

/// Remainder of `data`, followed by eight zero bits, divided by the
/// polynomial, one bit at a time.
fn long_division(data: &[u8]) -> u8 {
    let mut remainder = 0u16;
    for byte in data.iter().chain(&[0]) {
        for bit in (0..8).rev() {
            remainder = remainder << 1 | u16::from(byte >> bit & 1);
            if remainder & 0x100 != 0 {
                remainder ^= 0x185;
            }
        }
    }
    remainder as u8
}

#[test]
fn data_check() {
    assert_eq!(data_crc(&[0; 32]), 0);
    assert_eq!(data_crc(&[0; 32]) ^ 0xff, NO_PAK_CRC);
    // The check of each single bit, from reference 3 of the crate header.
    let single = [0x85, 0x8f, 0x9b, 0xb3, 0xe3, 0x43, 0x86, 0x89];
    for (bit, check) in single.into_iter().enumerate() {
        assert_eq!(data_crc(&[1 << bit]), check);
    }
    let mut data = [0u8; 32];
    for (index, slot) in data.iter_mut().enumerate() {
        *slot = (index as u8).wrapping_mul(0x9d) ^ 0x35;
    }
    assert_eq!(data_crc(&data), long_division(&data));
}

#[test]
fn command_lengths() {
    let lengths = [
        (0x00, 1, 3),
        (0x01, 1, 4),
        (0x02, 3, 33),
        (0x03, 35, 1),
        (0x04, 2, 8),
        (0x05, 10, 1),
        (0x06, 1, 3),
        (0x07, 2, 9),
        (0x08, 10, 1),
        (0x13, 2, 7),
        (0xff, 1, 3),
    ];
    for byte in 0..=0xffu8 {
        let expected = lengths.iter().find(|row| row.0 == byte);
        let command = Command::decode(byte);
        assert_eq!(
            command.map(|c| (c as u8, c.sent(), c.received())),
            expected.copied()
        );
    }
}

#[test]
fn controller_answer() {
    let mut pad = Controller {
        buttons: button::A | button::START | button::C_RIGHT,
        stick_x: 0x7f,
        stick_y: 0x80,
        ..Controller::default()
    };
    assert_eq!(pad.state(), [0x90, 0x01, 0x7f, 0x80]);
}

fn frame(bytes: &[u8]) -> [u8; PIF_RAM_BYTES] {
    let mut ram = [0; PIF_RAM_BYTES];
    ram[..bytes.len()].copy_from_slice(bytes);
    ram
}

#[test]
fn a_frame_with_markers() {
    // Padding, a transfer on channel 0, a skipped channel 1, a reset
    // channel 2, a transfer on channel 3, end.
    let f = parse(&frame(&[
        0xff, 0x01, 0x04, 0x01, 0, 0, 0, 0, 0x00, 0xfd, 0x01, 0x03, 0x00, 0, 0, 0, 0xfe, 0x01, 0x03,
    ]));
    let first = f.transfers[0].unwrap();
    assert_eq!((first.send_length_at, first.receive_length_at), (1, 2));
    assert_eq!((first.send_at, first.send_bytes), (3, 1));
    assert_eq!((first.receive_at, first.receive_bytes), (4, 4));
    assert_eq!((f.transfers[1], f.transfers[2]), (None, None));
    assert_eq!(f.resets, 0b100);
    assert_eq!(f.transfers[3].unwrap().receive_at, 13);
    assert_eq!(f.transfers[4], None);
}

#[test]
fn length_flags_are_not_part_of_the_length() {
    let f = parse(&frame(&[
        marker::SKIP_FLAG | 2,
        marker::NO_DEVICE | marker::TIMEOUT | 1,
        0x04,
        0x00,
        0x00,
        0xfe,
    ]));
    let transfer = f.transfers[0].unwrap();
    assert_eq!((transfer.send_bytes, transfer.receive_bytes), (2, 1));
    assert_eq!(f.transfers[1], None);
}

#[test]
fn a_transfer_that_does_not_fit_ends_the_frame() {
    let mut ram = frame(&[0x01, 0x03, 0x00, 0, 0, 0, 0x23, 0x3f]);
    let f = parse(&ram);
    assert!(f.transfers[0].is_some());
    assert_eq!(f.transfers[1..], [None; 4]);
    // The largest transfer that fits.
    ram = frame(&[0x03, 0x3a]);
    assert!(parse(&ram).transfers[0].is_some());
    ram = frame(&[0x03, 0x3b]);
    assert_eq!(parse(&ram).transfers[0], None);
}

#[test]
fn only_five_channels_are_parsed() {
    let f = parse(&frame(&[0, 0, 0, 0, 0x01, 0x03, 0xff, 0, 0, 0, 0x01, 0x03]));
    assert_eq!(f.transfers[4].unwrap().send_at, 6);
    assert_eq!(f.transfers[..4], [None; 4]);
}
