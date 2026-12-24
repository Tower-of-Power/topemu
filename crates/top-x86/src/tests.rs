// SPDX-License-Identifier: MPL-2.0
//! Each function is compared with a model written another way: arithmetic bit
//! by bit, shifts as one wide operation instead of single steps.

use super::{
    AF, Base16, CF, Disp16, Ea16, Flagged, Index16, OF, PF, SF, Width, ZF, add, binary, ea16,
    logic, shift, step, sub, szp,
};

const WIDTHS: [Width; 3] = [Width::Byte, Width::Word, Width::Dword];
const EDGES: [u32; 16] = [
    0,
    1,
    2,
    0x0f,
    0x10,
    0x7f,
    0x80,
    0xff,
    0x100,
    0x7fff,
    0x8000,
    0xffff,
    0x1234_5678,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
];
/// Flag bits this crate never touches, in a 32-bit flags word.
const OTHERS: u32 = !(CF | PF | AF | ZF | SF | OF);

fn flag(bit: u32, on: bool) -> u32 {
    if on { bit } else { 0 }
}

fn model_szp(value: u32, width: Width) -> u32 {
    let mut odd = false;
    for bit in 0..8 {
        odd ^= value >> bit & 1 != 0;
    }
    flag(ZF, value == 0) | flag(SF, value >> (width.bits() - 1) & 1 != 0) | flag(PF, !odd)
}

/// A chain of full adders. Subtraction adds the complement and reads the
/// carries inverted.
fn model_add(a: u32, b: u32, carry: bool, subtract: bool, width: Width) -> Flagged {
    let mut carry = carry != subtract;
    let (mut value, mut into_top, mut half) = (0, false, false);
    for bit in 0..width.bits() {
        let x = a >> bit & 1 != 0;
        let y = (b >> bit & 1 != 0) != subtract;
        into_top = carry;
        value |= u32::from(x ^ y ^ carry) << bit;
        carry = (x && y) || (carry && (x || y));
        if bit == 3 {
            half = carry;
        }
    }
    Flagged {
        value,
        flags: flag(CF, carry != subtract)
            | flag(AF, half != subtract)
            | flag(OF, carry != into_top)
            | model_szp(value, width),
    }
}

fn check_add_sub(a: u32, b: u32, width: Width) {
    for carry in [false, true] {
        let context = (a, b, carry, width);
        assert_eq!(
            add(0, a, b, carry, width),
            model_add(a, b, carry, false, width),
            "add {context:x?}"
        );
        assert_eq!(
            sub(0, a, b, carry, width),
            model_add(a, b, carry, true, width),
            "sub {context:x?}"
        );
    }
}

#[test]
fn widths() {
    for (width, bytes) in WIDTHS.into_iter().zip([1, 2, 4]) {
        assert_eq!(width.bytes(), bytes);
        assert_eq!(width.bits(), bytes * 8);
        assert_eq!(width.mask().count_ones(), width.bits());
        assert_eq!(width.sign(), 1 << (width.bits() - 1));
    }
    assert_eq!(Width::Byte.sign_extend(0x1280), 0xffff_ff80);
    assert_eq!(Width::Byte.sign_extend(0xff7f), 0x7f);
    assert_eq!(Width::Word.sign_extend(0x8000), 0xffff_8000);
    assert_eq!(Width::Word.sign_extend(0x7fff), 0x7fff);
    assert_eq!(Width::Dword.sign_extend(0x8000_0000), 0x8000_0000);
}

#[test]
fn every_byte_sum_and_difference() {
    for a in 0..=0xff {
        for b in 0..=0xff {
            check_add_sub(a, b, Width::Byte);
        }
    }
}

#[test]
fn sums_and_differences_at_the_edges() {
    for width in WIDTHS {
        for a in EDGES {
            for b in EDGES {
                check_add_sub(a, b, width);
            }
        }
    }
}

/// The two cases a 32-bit compare gets wrong.
#[test]
fn dword_carry_and_borrow() {
    let sum = add(0, 0xffff_ffff, 0xffff_ffff, true, Width::Dword);
    assert_eq!((sum.value, sum.flags & CF), (0xffff_ffff, CF));
    let difference = sub(0, 5, 0xffff_ffff, true, Width::Dword);
    assert_eq!((difference.value, difference.flags & CF), (5, CF));
}

#[test]
fn logic_and_result_flags() {
    for width in WIDTHS {
        for value in EDGES {
            let masked = value & width.mask();
            let expected = model_szp(masked, width);
            assert_eq!(szp(0, value, width), expected);
            assert_eq!(
                logic(CF | OF | AF, value, width),
                Flagged {
                    value: masked,
                    flags: expected
                }
            );
        }
    }
}

#[test]
fn binary_selects_the_operation() {
    let (a, b, width) = (0x81, 0x7f, Width::Byte);
    for flags in [0, CF] {
        let carry = flags != 0;
        let expected = [
            add(flags, a, b, false, width),
            logic(flags, a | b, width),
            add(flags, a, b, carry, width),
            sub(flags, a, b, carry, width),
            logic(flags, a & b, width),
            sub(flags, a, b, false, width),
            logic(flags, a ^ b, width),
            sub(flags, a, b, false, width),
        ];
        for (op, expected) in (0u8..8).zip(expected) {
            assert_eq!(binary(flags, op, a, b, width), (expected, op != 7));
            assert_eq!(binary(flags, op | 8, a, b, width), (expected, op != 7));
        }
    }
}

#[test]
fn step_keeps_the_carry() {
    for width in WIDTHS {
        for value in EDGES {
            for flags in [0, CF] {
                let up = step(flags, value, false, width);
                let sum = add(0, value, 1, false, width);
                assert_eq!(up.value, sum.value);
                assert_eq!(up.flags, (sum.flags & !CF) | flags);
                let down = step(flags, value, true, width);
                let difference = sub(0, value, 1, false, width);
                assert_eq!(down.value, difference.value);
                assert_eq!(down.flags, (difference.flags & !CF) | flags);
            }
        }
    }
}

/// Value and carry of a shift, computed in one operation on a wider number.
fn model_shift(op: u8, value: u32, count: u8, carry: bool, width: Width) -> (u32, bool) {
    let bits = width.bits();
    let count = u32::from(count);
    let v = u64::from(value & width.mask());
    let rotate_left = |ring: u64, size: u32, by: u32| {
        let by = by % size;
        ((ring << by) | (ring >> ((size - by) % size))) & ((1 << size) - 1)
    };
    let ring = v | u64::from(carry) << bits;
    let (wide, out) = match op {
        0 => {
            let turned = rotate_left(v, bits, count);
            (turned, turned & 1 != 0)
        }
        1 => {
            let turned = rotate_left(v, bits, bits - count % bits);
            (turned, turned >> (bits - 1) & 1 != 0)
        }
        2 | 3 => {
            let size = bits + 1;
            let by = if op == 2 { count } else { size - count % size };
            let turned = rotate_left(ring, size, by);
            (turned, turned >> bits & 1 != 0)
        }
        4..=6 if count > bits => (0, false),
        4 | 6 => (v << count, v << count >> bits & 1 != 0),
        5 => (v >> count, v >> (count - 1) & 1 != 0),
        _ => {
            // The sign fills all 64 bits, and again those the shift empties.
            let top = v >> (bits - 1) & 1 != 0;
            let fill = if top { u64::MAX } else { 0 };
            let extended = v | fill << bits;
            let by = count.min(63);
            let shifted = extended >> by | fill << (64 - by);
            (shifted, extended >> (by - 1) & 1 != 0)
        }
    };
    let value = u32::try_from(wide & u64::from(width.mask())).expect("masked to 32 bits");
    (value, out)
}

#[test]
fn shifts_and_rotates() {
    for width in WIDTHS {
        for op in 0..8 {
            for value in EDGES {
                for start in [OTHERS | AF, OTHERS | AF | CF] {
                    for count in 1..=0xff {
                        let context = (op, value, count, start & CF, width);
                        let carry = start & CF != 0;
                        let (expected, out) = model_shift(op, value, count, carry, width);
                        let got = shift(start, op, value, count, width);
                        assert_eq!(got.value, expected, "value {context:x?}");
                        let top = expected & width.sign() != 0;
                        let next = expected & (width.sign() >> 1) != 0;
                        let overflow = match op {
                            0 | 2 | 4 | 6 => top != out,
                            1 | 3 => top != next,
                            // The top bit before the last step.
                            5 => count == 1 && value & width.sign() != 0,
                            _ => false,
                        };
                        let mut flags = OTHERS | AF | flag(CF, out) | flag(OF, overflow);
                        if op >= 4 {
                            flags |= model_szp(expected, width);
                        }
                        assert_eq!(got.flags, flags, "flags {context:x?}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_count_of_zero_changes_nothing() {
    for flags in [0, 0xffff_ffff] {
        for op in 0..8 {
            assert_eq!(
                shift(flags, op, 0xabcd, 0, Width::Byte),
                Flagged { value: 0xcd, flags }
            );
        }
    }
}

#[test]
fn other_flag_bits_are_kept() {
    let width = Width::Word;
    for flags in [OTHERS, 0] {
        let kept = |result: Flagged| assert_eq!(result.flags & OTHERS, flags);
        for op in 0..8 {
            kept(binary(flags, op, 0x8001, 0x7fff, width).0);
            kept(shift(flags, op, 0x8001, 3, width));
        }
        kept(step(flags, 0xffff, false, width));
        kept(step(flags, 0, true, width));
    }
}

/// All 256 bytes, against the table of the manual: registers as numbers so
/// that a sum shows which ones took part.
#[test]
fn memory_operands() {
    let (bx, bp, si, di) = (0x1000, 0x0200, 0x0030, 0x0004);
    let sums = [
        0x1030, 0x1004, 0x0230, 0x0204, 0x0030, 0x0004, 0x0200, 0x1000,
    ];
    for modrm in 0..=0xffu8 {
        let (mode, rm) = (modrm >> 6, modrm & 7);
        let Some(found) = ea16(modrm) else {
            assert_eq!(mode, 3);
            continue;
        };
        let offset = found.offset(bx, bp, si, di, 0);
        if mode == 0 && rm == 6 {
            assert_eq!(
                found,
                Ea16 {
                    base: Base16::None,
                    index: Index16::None,
                    disp: Disp16::Word,
                    stack: false,
                }
            );
            assert_eq!(offset, 0);
            continue;
        }
        assert_eq!(offset, sums[usize::from(rm)]);
        assert_eq!(found.disp.bytes(), mode);
        assert_eq!(found.stack, offset & 0x0f00 != 0);
        assert_eq!(found.two_registers(), rm < 4);
    }
}

#[test]
fn offsets_wrap_at_64_kib() {
    let found = ea16(0x40).expect("a memory operand");
    assert_eq!(found.offset(0xffff, 0, 2, 0, 0xffff), 0);
}
