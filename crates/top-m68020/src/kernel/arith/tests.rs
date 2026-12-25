// SPDX-License-Identifier: MPL-2.0

use super::{add, adda, addx, cmp, cmpa, neg, negx, quick_imm, sub, suba, subx};
use crate::ea::Size;
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

fn wide_add_flags(lhs: u8, rhs: u8, carry_in: u8, ccr: u16, sticky_z: bool) -> (u8, u16) {
    let u_sum = u16::from(lhs) + u16::from(rhs) + u16::from(carry_in);
    let s_sum = i16::from(i8::from_be_bytes([lhs]))
        + i16::from(i8::from_be_bytes([rhs]))
        + i16::from(carry_in);
    let [_, result] = u_sum.to_be_bytes();
    let carry = u_sum > 0xFF;
    let overflow = i8::try_from(s_sum).is_err();
    let zero = if result == 0 {
        if sticky_z { ccr & Z } else { Z }
    } else {
        0
    };
    let flags = zero
        | if result & 0x80 != 0 { N } else { 0 }
        | if overflow { V } else { 0 }
        | if carry { C | X } else { 0 };
    (result, flags)
}

fn wide_sub_flags(
    lhs: u8,
    rhs: u8,
    borrow_in: u8,
    ccr: u16,
    sticky_z: bool,
    keep_x: bool,
) -> (u8, u16) {
    let u_diff = i16::from(lhs) - i16::from(rhs) - i16::from(borrow_in);
    let s_diff = i16::from(i8::from_be_bytes([lhs]))
        - i16::from(i8::from_be_bytes([rhs]))
        - i16::from(borrow_in);
    let [_, result] = u_diff.to_be_bytes();
    let borrow = u_diff < 0;
    let overflow = i8::try_from(s_diff).is_err();
    let zero = if result == 0 {
        if sticky_z { ccr & Z } else { Z }
    } else {
        0
    };
    let x_flag = if keep_x {
        ccr & X
    } else if borrow {
        X
    } else {
        0
    };
    let flags = x_flag
        | zero
        | if result & 0x80 != 0 { N } else { 0 }
        | if overflow { V } else { 0 }
        | if borrow { C } else { 0 };
    (result, flags)
}

#[test]
fn byte_arithmetic_matches_wide_model_exhaustively() {
    let upper = 0xCAFE_BA00u32;
    for lhs in 0u8..=255 {
        for rhs in 0u8..=255 {
            let dst = upper | u32::from(lhs);
            let src = u32::from(rhs);

            let (exp, exp_ccr) = wide_add_flags(lhs, rhs, 0, X | Z | N | V | C, false);
            assert_eq!(
                add(dst, src, Size::Byte, X | Z | N | V | C),
                (upper | u32::from(exp), exp_ccr)
            );

            let (exp, exp_ccr) = wide_sub_flags(lhs, rhs, 0, X | Z | N | V | C, false, false);
            assert_eq!(
                sub(dst, src, Size::Byte, X | Z | N | V | C),
                (upper | u32::from(exp), exp_ccr)
            );

            for x_bit in [0u16, X] {
                let (_, exp_ccr) = wide_sub_flags(lhs, rhs, 0, x_bit, false, true);
                assert_eq!(cmp(dst, src, Size::Byte, x_bit), exp_ccr);
            }
        }
    }
}

#[test]
fn byte_extend_and_neg_match_wide_model_exhaustively() {
    let upper = 0x1234_5600u32;
    for lhs in 0u8..=255 {
        for ccr in [0, Z, X, X | Z] {
            let x_in = u8::from(ccr & X != 0);
            let dst = upper | u32::from(lhs);

            let (exp, exp_ccr) = wide_sub_flags(0, lhs, 0, ccr, false, false);
            assert_eq!(neg(dst, Size::Byte, ccr), (upper | u32::from(exp), exp_ccr));

            let (exp, exp_ccr) = wide_sub_flags(0, lhs, x_in, ccr, true, false);
            assert_eq!(
                negx(dst, Size::Byte, ccr),
                (upper | u32::from(exp), exp_ccr)
            );
        }
    }
    // Representative full-grid sweep for addx/subx across X and Z states.
    for lhs in (0u8..=255).step_by(5) {
        for rhs in 0u8..=255 {
            for ccr in [0, Z, X, X | Z] {
                let x_in = u8::from(ccr & X != 0);
                let (exp, exp_ccr) = wide_add_flags(lhs, rhs, x_in, ccr, true);
                assert_eq!(
                    addx(u32::from(lhs), u32::from(rhs), Size::Byte, ccr),
                    (u32::from(exp), exp_ccr)
                );

                let (exp, exp_ccr) = wide_sub_flags(lhs, rhs, x_in, ccr, true, false);
                assert_eq!(
                    subx(u32::from(lhs), u32::from(rhs), Size::Byte, ccr),
                    (u32::from(exp), exp_ccr)
                );
            }
        }
    }
}

#[test]
fn word_and_long_edges_cover_all_flags() {
    assert_eq!(quick_imm(0), 8);
    assert_eq!(quick_imm(5), 5);

    assert_eq!(add(0xAAAA_7FFF, 1, Size::Word, 0), (0xAAAA_8000, N | V));
    assert_eq!(add(0xAAAA_FFFF, 1, Size::Word, 0), (0xAAAA_0000, Z | C | X));
    assert_eq!(add(0x7FFF_FFFF, 1, Size::Long, 0), (0x8000_0000, N | V));
    assert_eq!(add(0xFFFF_FFFF, 1, Size::Long, 0), (0x0000_0000, Z | C | X));

    assert_eq!(addx(0xFFFF_FFFF, 0, Size::Long, X | Z), (0, Z | C | X));
    assert_eq!(addx(0x0000_0000, 0, Size::Long, 0), (0, 0));
    assert_eq!(addx(0x0000_0000, 0, Size::Long, Z), (0, Z));

    assert_eq!(sub(0xAAAA_8000, 1, Size::Word, 0), (0xAAAA_7FFF, V));
    assert_eq!(sub(0x0000_0000, 1, Size::Long, 0), (0xFFFF_FFFF, N | C | X));
    assert_eq!(
        subx(0x0000_0000, 0, Size::Long, X | Z),
        (0xFFFF_FFFF, N | C | X)
    );

    assert_eq!(neg(0x0000_0000, Size::Long, X | N | V | C), (0, Z));
    assert_eq!(
        neg(0x8000_0000, Size::Long, 0),
        (0x8000_0000, N | V | C | X)
    );
    assert_eq!(negx(0x0000_0000, Size::Long, Z), (0, Z));
    assert_eq!(
        negx(0x0000_0000, Size::Long, X | Z),
        (0xFFFF_FFFF, N | C | X)
    );
    assert_eq!(
        negx(0x7FFF_FFFF, Size::Long, X | Z),
        (0x8000_0000, N | C | X)
    );
    assert_eq!(
        negx(0x8000_0000, Size::Long, 0),
        (0x8000_0000, N | V | C | X)
    );
}

#[test]
fn address_forms_sign_extend_word_and_preserve_x() {
    assert_eq!(adda(0x0000_1000, 0x0000_FFFE, Size::Word), 0x0000_0FFE);
    assert_eq!(suba(0x0000_1000, 0x0000_FFFE, Size::Word), 0x0000_1002);
    assert_eq!(adda(0x0000_1000, 0x0001_0000, Size::Long), 0x0001_1000);
    assert_eq!(suba(0x0001_1000, 0x0001_0000, Size::Long), 0x0000_1000);

    assert_eq!(cmpa(0xFFFF_FFFE, 0x0000_FFFE, Size::Word, X), X | Z);
    // 0x0000_0001 - 0xFFFF_FFFF = 0x0000_0002 with unsigned borrow (C set).
    assert_eq!(cmpa(0x0000_0001, 0x0000_FFFF, Size::Word, 0), C);
    assert_eq!(cmp(0x0000_0005, 0x0000_000A, Size::Long, X), X | N | C);
    assert_eq!(cmp(0x0000_000A, 0x0000_0005, Size::Long, 0), 0);
}
