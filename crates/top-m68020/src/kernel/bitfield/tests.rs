// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

#[test]
fn every_register_width_and_offset_matches_a_bit_model() {
    let original = 0x96a3_c87b_u32;
    let replacement = 0xa53c_f021_u32;
    for width in 1..=32_u8 {
        for offset in 0..64_u32 {
            let mut field = 0;
            let mut updated = original;
            for step in 0..u32::from(width) {
                let position = 31 - ((offset + step) % 32);
                field = (field << 1) | ((original >> position) & 1);
                let bit = (replacement >> (u32::from(width) - 1 - step)) & 1;
                updated = (updated & !(1 << position)) | (bit << position);
            }
            assert_eq!(register_field(original, offset, width), field);
            assert_eq!(
                replace_register_field(original, offset, width, replacement),
                updated
            );
        }
    }
    assert_eq!(
        register_field(original, u32::MAX, 0),
        original.rotate_right(1)
    );
}

#[test]
fn every_memory_width_and_start_bit_matches_a_bit_model() {
    let original = [0x9e, 0xa5, 0x38, 0x6b, 0xc3];
    let replacement = 0x385c_a26d_u32;
    for width in 1..=32_u8 {
        for offset in 0..8_u8 {
            let end = usize::from(offset) + usize::from(width);
            let len = end.div_ceil(8);
            let mut field = 0;
            let mut updated = original;
            for step in 0..width {
                let bit_index = usize::from(offset + step);
                let byte_index = bit_index / 8;
                let position = 7 - bit_index % 8;
                field = (field << 1) | u32::from((original[byte_index] >> position) & 1);
                let bit = u8::from((replacement >> (width - 1 - step)) & 1 != 0);
                updated[byte_index] = (updated[byte_index] & !(1 << position)) | (bit << position);
            }
            assert_eq!(memory_field(&original[..len], offset, width), Some(field));
            let result =
                replace_memory_field(&original[..len], offset, width, replacement).unwrap();
            assert_eq!(&result[..len], &updated[..len]);
            assert!(result[len..].iter().all(|&byte| byte == 0));
            assert_eq!(memory_field(&original[..len - 1], offset, width), None);
        }
    }
    assert_eq!(memory_field(&original, 8, 1), None);
    assert_eq!(replace_memory_field(&[0; 6], 0, 1, 0), None);
    assert_eq!(memory_field(&original[..4], 0, 0), Some(0x9ea5_386b));
}

#[test]
fn memory_offsets_round_down_to_the_addressed_byte() {
    for (offset, expected) in [
        (i32::MIN, (-268_435_456, 0)),
        (-9, (-2, 7)),
        (-8, (-1, 0)),
        (-1, (-1, 7)),
        (0, (0, 0)),
        (7, (0, 7)),
        (8, (1, 0)),
        (i32::MAX, (268_435_455, 7)),
    ] {
        assert_eq!(memory_offset(offset), expected);
    }
}

#[test]
fn field_values_and_flags_follow_the_instruction_operand() {
    let incoming = X | N | Z | V | C;
    assert_eq!(extract(0x84, 3, false, incoming), (4, X | N));
    assert_eq!(extract(0x84, 3, true, incoming), (0xffff_fffc, X | N));
    assert_eq!(
        extract(0x8000_0000, 0, true, incoming),
        (0x8000_0000, X | N)
    );
    assert_eq!(test(0x80, 3, incoming), X | Z);
    assert_eq!(clear(4, 3, incoming), (0, X | N));
    assert_eq!(set(0, 3, incoming), (7, X | Z));
    assert_eq!(change(4, 3, incoming), (3, X | N));
    assert_eq!(insert(4, 8, 3, incoming), (0, X | Z));
    assert_eq!(insert(0, 13, 3, incoming), (5, X | N));
}

#[test]
fn first_one_uses_the_original_offset_and_zero_advances_through_the_field() {
    for (field, offset, width, expected) in [
        (0, 99, 32, (131, X | Z)),
        (0b0100, 32, 4, (33, X)),
        (0b1000, 67, 4, (67, X | N)),
        (0b0010, u32::MAX, 4, (1, X)),
        (0x8000_0000, 1, 32, (1, X | N)),
    ] {
        assert_eq!(find_first_one(field, offset, width, X | V | C), expected);
    }
}
