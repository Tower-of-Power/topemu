// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the converter and the I²C line model.

use crate::cd::{checksum, command_length};
use crate::{CHUNKY_PIXELS, ChunkyToPlanar, I2C_CLOCK, I2C_DATA, I2cLines};

mod eeprom;

/// Pixels 0 to 31 hold their own index.
fn counted() -> ChunkyToPlanar {
    let mut converter = ChunkyToPlanar::new();
    for word in [
        0x0001_0203,
        0x0405_0607,
        0x0809_0A0B,
        0x0C0D_0E0F,
        0x1011_1213,
        0x1415_1617,
        0x1819_1A1B,
        0x1C1D_1E1F,
    ] {
        converter.write(word);
    }
    converter
}

#[test]
fn converter_returns_planes_in_order() {
    let mut converter = counted();
    let planes = [
        0x5555_5555,
        0x3333_3333,
        0x0F0F_0F0F,
        0x00FF_00FF,
        0x0000_FFFF,
        0,
        0,
        0,
    ];
    for plane in planes {
        assert_eq!(converter.read(), plane);
    }
    assert_eq!(converter.read(), 0x5555_5555);
}

#[test]
fn converter_write_restarts_reading() {
    let mut converter = counted();
    assert_eq!(converter.read(), 0x5555_5555);
    assert_eq!(converter.read(), 0x3333_3333);
    converter.write(0xFFFF_FFFF);
    assert_eq!(converter.read(), 0xF555_5555);
    assert_eq!(converter.plane(7), 0xF000_0000);
}

#[test]
fn converter_read_restarts_writing() {
    let mut converter = ChunkyToPlanar::new();
    converter.write(0xFFFF_FFFF);
    assert_eq!(converter.read(), 0xF000_0000);
    converter.write(0);
    assert_eq!(converter.write_index, 1);
    assert_eq!(converter.read(), 0);
}

#[test]
fn packets_add_up_to_ff() {
    // The first packet of the drive, and an identify command.
    assert_eq!(checksum(&[0x0A, 0x01]), 0xF4);
    assert_eq!(checksum(&[0x17]), 0xE8);
    let packet = [0x24, 0xFF, 0x99, 0x80];
    let sum = packet
        .iter()
        .fold(checksum(&packet), |sum, &byte| sum.wrapping_add(byte));
    assert_eq!(sum, 0xFF);
}

#[test]
fn command_lengths_ignore_the_counter() {
    let lengths: [Option<u8>; 16] =
        core::array::from_fn(|code| command_length(0xA0 | u8::try_from(code).unwrap_or(0xF)));
    let mut expected = [None; 16];
    for (slot, length) in expected.iter_mut().zip([1, 2, 1, 1, 12, 2, 1, 1, 4, 1, 2]) {
        *slot = Some(length);
    }
    assert_eq!(lengths, expected);
}

#[test]
fn i2c_lines_are_open_drain() {
    let mut lines = I2cLines::released();
    assert!(lines.clock_level());
    assert!(lines.data_level(false));
    assert!(!lines.data_level(true));
    lines.direction = I2C_CLOCK | I2C_DATA;
    assert!(!lines.clock_level());
    assert!(!lines.data_level(false));
    lines.output = I2C_DATA;
    assert!(!lines.clock_level());
    assert!(lines.data_level(false));
}

#[test]
fn converter_moves_every_bit_of_a_block() {
    for pixel in 0..CHUNKY_PIXELS {
        for bit in 0..8 {
            let mut block = [0; CHUNKY_PIXELS];
            block[pixel] = 1 << bit;
            let mut converter = ChunkyToPlanar::new();
            for long in block.chunks_exact(4) {
                converter.write(u32::from_be_bytes([long[0], long[1], long[2], long[3]]));
            }
            for plane in 0..8 {
                let expected = if plane == bit { 1 << (31 - pixel) } else { 0 };
                assert_eq!(converter.read(), expected, "pixel {pixel} bit {bit}");
            }
        }
    }
}
