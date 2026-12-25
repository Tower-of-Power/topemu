// SPDX-License-Identifier: MPL-2.0

use super::{abcd, nbcd, pack, sbcd, unpack};
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

fn decimal_byte(value: i16) -> u8 {
    let value = u8::try_from(value.rem_euclid(100)).unwrap();
    (value / 10) << 4 | (value % 10)
}

fn expected(value: i16, carry: bool, in_flags: u16) -> (u8, u16) {
    let packed = decimal_byte(value);
    let status = if carry { C | X } else { 0 }
        | if packed == 0 { in_flags & Z } else { 0 }
        | if packed >= 0x80 { N } else { 0 };
    (packed, status)
}

#[test]
fn all_valid_operands_match_integer_decimal_arithmetic() {
    for extend in 0..=1 {
        for zero in [0, Z] {
            let flags = (if extend == 0 { 0 } else { X }) | zero | N | V | C;
            for dst in 0..100 {
                let negative = -dst - extend;
                assert_eq!(
                    nbcd(decimal_byte(dst), flags),
                    expected(negative, negative < 0, flags),
                    "nbcd {dst} with x={extend}, z={zero}"
                );
                for src in 0..100 {
                    let sum = dst + src + extend;
                    let difference = dst - src - extend;
                    assert_eq!(
                        abcd(decimal_byte(src), decimal_byte(dst), flags),
                        expected(sum, sum >= 100, flags),
                        "abcd {dst},{src} with x={extend}, z={zero}"
                    );
                    assert_eq!(
                        sbcd(decimal_byte(src), decimal_byte(dst), flags),
                        expected(difference, difference < 0, flags),
                        "sbcd {dst},{src} with x={extend}, z={zero}"
                    );
                }
            }
        }
    }
}

#[test]
fn invalid_digits_follow_the_68020_byte_corrections() {
    for (src, dst, flags, sum, difference) in [
        (0x0f, 0x10, Z | V, (0x25, 0), (0xfb, N | C | X)),
        (0xa0, 0, N | V, (0x00, C | X), (0x00, C | X)),
        (0xff, 0, X | Z | V, (0x66, C | X), (0x9a, N | C | X)),
    ] {
        assert_eq!(abcd(src, dst, flags), sum);
        assert_eq!(sbcd(src, dst, flags), difference);
        if dst == 0 {
            assert_eq!(nbcd(src, flags), difference);
        }
    }
    assert_eq!(nbcd(0, C | N | V | Z), (0, Z));
}

#[test]
fn packing_adjusts_before_extracting_and_unpacking_adjusts_after_expanding() {
    for (input, adjust, output) in [
        (0x3132, 0, 0x12),
        (0x000f, 0x00f1, 0x10),
        (0x1234, 0xffff, 0x23),
        (0xffff, 1, 0),
    ] {
        assert_eq!(pack(input, adjust), output);
    }

    for (input, adjust, output) in [
        (0x12, 0x3030, 0x3132),
        (0x00, 0xffff, 0xffff),
        (0xab, 0, 0x0a0b),
        (0xff, 0xf0f1, 0),
    ] {
        assert_eq!(unpack(input, adjust), output);
    }
}
