// SPDX-License-Identifier: MPL-2.0
use super::*;
use Intent::{Execute, Read, Write};

/// One breakpoint at `address`, enabled with its global bit.
fn one(index: u32, address: u32, usage: u32, length: u32) -> Registers {
    let mut r = Registers::reset();
    r.breakpoint[index as usize] = address;
    r.dr7 = 2 << (2 * index) | (length << 2 | usage) << (16 + 4 * index);
    r
}

#[test]
fn the_field_is_aligned_and_one_byte_is_enough() {
    // The example of the data sheet: address 5 with each length.
    for (length, first, last) in [(0, 5, 5), (1, 4, 5), (3, 4, 7)] {
        let r = one(2, 5, 1, length);
        for linear in 0..12 {
            for bytes in [1, 2, 4] {
                let expected = linear <= last && linear + bytes > first;
                assert_eq!(
                    hits(&r, linear, bytes, Write),
                    u32::from(expected) << 2,
                    "length {length}, {bytes} bytes at {linear}"
                );
            }
        }
    }
    // Around the end of the address space.
    assert_eq!(hits(&one(0, 1, 1, 0), u32::MAX, 4, Write), 1);
}

#[test]
fn each_use_has_its_accesses() {
    for (usage, expected) in [
        (0, [1, 0, 0]),
        (1, [0, 0, 1]),
        (2, [0, 0, 0]),
        (3, [0, 1, 1]),
    ] {
        let r = one(0, 0x1234, usage, 0);
        let found = [Execute, Read, Write].map(|intent| hits(&r, 0x1234, 1, intent));
        assert_eq!(found, expected, "use {usage}");
    }
}

#[test]
fn a_disabled_breakpoint_shows_only_beside_an_enabled_one() {
    let mut r = one(0, 0x100, 1, 0);
    r.breakpoint = [0x100, 0x100, 0x100, 0x200];
    r.dr7 = 0x1111_0000;
    assert_eq!(hits(&r, 0x100, 1, Write), 0);
    for index in 0..3 {
        for enable in 1..4 {
            r.dr7 = 0x1111_0000 | enable << (2 * index);
            assert_eq!(hits(&r, 0x100, 1, Write), 7);
        }
    }
    r.dr7 = 0x1111_00c0;
    assert_eq!(hits(&r, 0x100, 1, Write), 0);
    assert_eq!(hits(&r, 0x200, 1, Write), 8);
}
