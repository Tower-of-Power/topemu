// SPDX-License-Identifier: MPL-2.0

use super::{
    ShiftKind, and, andi_ccr, andi_sr, asl, asr, eor, eori_ccr, eori_sr, lsl, lsr, not, or,
    ori_ccr, ori_sr, rol, ror, roxl, roxr, shift_memory, tst,
};
use crate::ea::Size;
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

#[test]
fn logical_and_test_preserve_x_and_clear_vc() {
    assert_eq!(
        and(0xAABB_CCFF, 0x00, Size::Byte, X | N | V | C),
        (0xAABB_CC00, X | Z)
    );
    assert_eq!(
        or(0xAABB_0000, 0x8000, Size::Word, X | Z | V | C),
        (0xAABB_8000, X | N)
    );
    assert_eq!(eor(0xFFFF_FFFF, 0xFFFF_FFFF, Size::Long, V | C), (0, Z));
    assert_eq!(
        not(0x1234_FF00, Size::Byte, X | Z | V | C),
        (0x1234_FFFF, X | N)
    );
    assert_eq!(tst(0x8000, Size::Word, X | Z | V | C), X | N);
    assert_eq!(tst(0x0000, Size::Long, N | V | C), Z);

    assert_eq!(andi_ccr(0x271F, 0x05), 0x2705);
    assert_eq!(ori_ccr(0x2700, 0xFF), 0x271F);
    assert_eq!(eori_ccr(0x270A, 0x0F), 0x2705);
    assert_eq!(eori_ccr(0x2700, 0xFF), 0x271F);
    assert_eq!(andi_sr(0xFFFF, 0x271F), 0x271F);
    assert_eq!(ori_sr(0x0000, 0xFFFF), 0xF71F);
    assert_eq!(eori_sr(0x271F, 0x0700), 0x201F);
}

fn nz_bits(value: u32, sign: u32) -> u16 {
    if value == 0 {
        Z
    } else if value & sign != 0 {
        N
    } else {
        0
    }
}

fn check_shifts(pattern: u32, size: Size, ccr: u16, count: u32) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let upper = pattern & !mask;

    let (mut v, mut carry, mut ovf) = (pattern & mask, false, false);
    for _ in 0..count {
        let prev = v & sign != 0;
        carry = prev;
        v = (v << 1) & mask;
        if (v & sign != 0) != prev {
            ovf = true;
        }
    }
    let expected = if count == 0 {
        (ccr & X) | nz_bits(v, sign)
    } else {
        nz_bits(v, sign) | if ovf { V } else { 0 } | if carry { C | X } else { 0 }
    };
    assert_eq!(asl(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut carry) = (pattern & mask, false);
    let fill = if v & sign != 0 { sign } else { 0 };
    for _ in 0..count {
        carry = v & 1 != 0;
        v = (v >> 1) | fill;
    }
    let expected = if count == 0 {
        (ccr & X) | nz_bits(v, sign)
    } else {
        nz_bits(v, sign) | if carry { C | X } else { 0 }
    };
    assert_eq!(asr(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut carry) = (pattern & mask, false);
    for _ in 0..count {
        carry = v & sign != 0;
        v = (v << 1) & mask;
    }
    let expected = if count == 0 {
        (ccr & X) | nz_bits(v, sign)
    } else {
        nz_bits(v, sign) | if carry { C | X } else { 0 }
    };
    assert_eq!(lsl(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut carry) = (pattern & mask, false);
    for _ in 0..count {
        carry = v & 1 != 0;
        v >>= 1;
    }
    let expected = if count == 0 {
        (ccr & X) | nz_bits(v, sign)
    } else {
        nz_bits(v, sign) | if carry { C | X } else { 0 }
    };
    assert_eq!(lsr(pattern, count, size, ccr), (upper | v, expected));
}

fn check_rotates(pattern: u32, size: Size, ccr: u16, count: u32) {
    let mask = size.mask();
    let sign = size.sign_bit();
    let upper = pattern & !mask;

    let (mut v, mut carry) = (pattern & mask, false);
    for _ in 0..count {
        carry = v & sign != 0;
        v = ((v << 1) | u32::from(carry)) & mask;
    }
    let expected = (ccr & X) | nz_bits(v, sign) | if count > 0 && carry { C } else { 0 };
    assert_eq!(rol(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut carry) = (pattern & mask, false);
    for _ in 0..count {
        carry = v & 1 != 0;
        v = (v >> 1) | if carry { sign } else { 0 };
    }
    let expected = (ccr & X) | nz_bits(v, sign) | if count > 0 && carry { C } else { 0 };
    assert_eq!(ror(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut x) = (pattern & mask, ccr & X != 0);
    for _ in 0..count {
        let next_x = v & sign != 0;
        v = ((v << 1) | u32::from(x)) & mask;
        x = next_x;
    }
    let expected = nz_bits(v, sign) | if x { C | X } else { 0 };
    assert_eq!(roxl(pattern, count, size, ccr), (upper | v, expected));

    let (mut v, mut x) = (pattern & mask, ccr & X != 0);
    for _ in 0..count {
        let next_x = v & 1 != 0;
        v = (v >> 1) | if x { sign } else { 0 };
        x = next_x;
    }
    let expected = nz_bits(v, sign) | if x { C | X } else { 0 };
    assert_eq!(roxr(pattern, count, size, ccr), (upper | v, expected));
}

#[test]
fn shift_and_rotate_counts_0_to_63_match_step_models() {
    let patterns = [
        0x0000_0000,
        0x0000_0001,
        0x8000_0000,
        0x5A5A_A5C3,
        0xFFFF_FFFF,
    ];
    for size in [Size::Byte, Size::Word, Size::Long] {
        for pattern in patterns {
            for ccr in [0u16, X, C, X | C | V] {
                for count in 0u32..=63 {
                    check_shifts(pattern, size, ccr, count);
                    check_rotates(pattern, size, ccr, count);
                }
            }
        }
    }
}

#[test]
fn memory_shifts_are_one_bit_word_operations() {
    assert_eq!(
        shift_memory(0x4000, ShiftKind::Arithmetic, true, X),
        (0x8000, N | V)
    );
    assert_eq!(
        shift_memory(0x8001, ShiftKind::Arithmetic, false, 0),
        (0xC000, N | C | X)
    );
    assert_eq!(
        shift_memory(0x8000, ShiftKind::Logical, true, 0),
        (0x0000, Z | C | X)
    );
    assert_eq!(
        shift_memory(0x0001, ShiftKind::Logical, false, 0),
        (0x0000, Z | C | X)
    );
    assert_eq!(
        shift_memory(0x0000, ShiftKind::RotateExtend, true, X),
        (0x0001, 0)
    );
    assert_eq!(
        shift_memory(0x0001, ShiftKind::RotateExtend, false, 0),
        (0x0000, Z | C | X)
    );
    assert_eq!(
        shift_memory(0x8000, ShiftKind::Rotate, true, X),
        (0x0001, X | C)
    );
    assert_eq!(
        shift_memory(0x0001, ShiftKind::Rotate, false, 0),
        (0x8000, N | C)
    );
}
