// SPDX-License-Identifier: MPL-2.0

use super::{Div, apply_div_l, apply_mul_l, div_l, div_w, mul_l, mul_w, pack_div_w};
use crate::state::{CCR_C as C, CCR_N as N, CCR_V as V, CCR_X as X, CCR_Z as Z};

#[test]
fn pack_div_w_places_remainder_above_quotient() {
    assert_eq!(pack_div_w(0x1234, 0x5678), 0x5678_1234);
    assert_eq!(pack_div_w(0xffff_1234, 0xabcd_5678), 0x5678_1234);
    assert_eq!(pack_div_w(0, 0), 0);
}

#[test]
fn word_products_use_all_32_bits_for_result_and_flags() {
    for (src, dst, signed, product, flags) in [
        (0, 0xffff, false, 0, X | Z),
        (0xffff, 0, false, 0, X | Z),
        (1, 0xffff, false, 0x0000_ffff, X),
        (0xffff, 0xffff, false, 0xfffe_0001, X | N),
        (0, 0x8000, true, 0, X | Z),
        (0xffff, 2, true, 0xffff_fffe, X | N),
        (0x8000, 1, true, 0xffff_8000, X | N),
        (0x8000, 0xffff, true, 0x0000_8000, X),
        (0x7fff, 0x7fff, true, 0x3fff_0001, X),
        (0x8000, 0x8000, true, 0x4000_0000, X),
    ] {
        assert_eq!(mul_w(src, dst, signed, X | N | Z | V | C), (product, flags));
    }
    assert_eq!(mul_w(0x8000, 0x8000, true, 0), (0x4000_0000, 0));
}

#[test]
fn long_products_use_the_selected_width_and_return_both_halves() {
    for (src, dst, signed, wide, expected) in [
        (0, u32::MAX, false, true, (0, 0, Z)),
        (u32::MAX, 1, false, false, (0, u32::MAX, N)),
        (u32::MAX, u32::MAX, false, false, (0xffff_fffe, 1, V)),
        (0x8000_0000, 2, false, false, (1, 0, Z | V)),
        (0x8000_0000, 2, true, false, (u32::MAX, 0, Z | V)),
        (0x8000_0000, u32::MAX, true, false, (0, 0x8000_0000, N | V)),
        (0x8000_0000, 1, true, false, (u32::MAX, 0x8000_0000, N)),
        (0x8000_0000, 2, false, true, (1, 0, 0)),
        (0x8000_0000, 2, true, true, (u32::MAX, 0, N)),
        (0x8000_0000, u32::MAX, true, true, (0, 0x8000_0000, 0)),
        (0x8000_0000, 0x8000_0000, true, true, (0x4000_0000, 0, 0)),
        (u32::MAX, u32::MAX, false, true, (0xffff_fffe, 1, N)),
    ] {
        assert_eq!(mul_l(src, dst, signed, wide, N | Z | V | C), expected);
    }
}

#[test]
fn apply_mul_l_writes_high_half_last_on_alias() {
    let mut regs = [0xaaaa_aaaa; 8];
    apply_mul_l(&mut regs, 2, 1, 0x1111_2222, 0x3333_4444, false);
    assert_eq!(regs[1], 0x3333_4444);
    assert_eq!(regs[2], 0xaaaa_aaaa);

    apply_mul_l(&mut regs, 2, 1, 0x1111_2222, 0x3333_4444, true);
    assert_eq!(regs[1], 0x3333_4444);
    assert_eq!(regs[2], 0x1111_2222);

    apply_mul_l(&mut regs, 3, 3, 0x1111_2222, 0x3333_4444, true);
    assert_eq!(regs[3], 0x1111_2222);
}

#[test]
fn apply_div_l_prefers_quotient_on_alias_and_preserves_regs_on_fault() {
    let mut regs = [0xdead_beef; 8];
    let result = ok(0x1234_5678, 0x9abc_def0, X);

    apply_div_l(&mut regs, 2, 1, result, false);
    assert_eq!(regs[1], 0x1234_5678);
    assert_eq!(regs[2], 0xdead_beef);

    apply_div_l(&mut regs, 2, 1, result, true);
    assert_eq!(regs[1], 0x1234_5678);
    assert_eq!(regs[2], 0x9abc_def0);

    apply_div_l(&mut regs, 3, 3, result, true);
    assert_eq!(regs[3], 0x1234_5678);

    let before = regs;
    apply_div_l(&mut regs, 4, 5, overflow(X | V), true);
    assert_eq!(regs, before);
    apply_div_l(&mut regs, 4, 5, zero(X | Z), true);
    assert_eq!(regs, before);
}

const fn ok(quotient: u32, remainder: u32, ccr: u16) -> Div {
    Div::Ok {
        quotient,
        remainder,
        ccr,
    }
}

const fn overflow(ccr: u16) -> Div {
    Div::Overflow { ccr }
}

const fn zero(ccr: u16) -> Div {
    Div::DivideByZero { ccr }
}

#[test]
fn word_division_uses_quotient_width_and_dividend_remainder_sign() {
    for (dividend, divisor, signed, expected) in [
        (3, 5, false, ok(0, 3, Z | X)),
        (0x0001_fffe, 2, false, ok(0xffff, 0, N | X)),
        (0xfffe_0001, 0xffff, false, ok(0xffff, 0, N | X)),
        (0xffff_fff9, 3, true, ok(0xfffe, 0xffff, N | X)),
        (7, 0xfffd, true, ok(0xfffe, 1, N | X)),
        (0xffff_8000, 1, true, ok(0x8000, 0, N | X)),
        (0x0000_7fff, 1, true, ok(0x7fff, 0, X)),
        (0xffff_ffff, 0xffff, true, ok(1, 0, X)),
        (0, 0xffff, true, ok(0, 0, Z | X)),
    ] {
        assert_eq!(
            div_w(dividend, divisor, signed, X | N | Z | V | C),
            expected
        );
    }
}

#[test]
fn word_divide_by_zero_bit_patterns_match_68020_profile() {
    for (dividend, signed, expected) in [
        (0x8000_0001, true, zero(X | Z)),
        (0, true, zero(X | Z)),
        (0x8000_0001, false, zero(X | N | V)),
        (0x0000_0001, false, zero(X | Z | V)),
        (0, false, zero(X | Z | V)),
        (0x0001_0000, false, zero(X | V)),
    ] {
        assert_eq!(div_w(dividend, 0, signed, X | N | Z | V | C), expected);
    }
}

#[test]
fn word_quotient_overflow_bit_patterns_match_68020_profile() {
    for (dividend, divisor, signed, expected) in [
        (0x8000_0000, 1, false, overflow(X | V | N)),
        (0xffff_ffff, 0xffff, false, overflow(X | V | N)),
        (0x0001_0000, 1, false, overflow(X | V)),
        (0x0000_8000, 1, true, overflow(X | V | Z)),
        (0xffff_8000, 0xffff, true, overflow(X | V | Z)),
        (0x0000_807f, 1, true, overflow(X | V)),
        (0x0000_8080, 1, true, overflow(X | V | N)),
        (0x0001_0000, 1, true, overflow(X | V)),
        (0x8000_0000, 1, true, overflow(X | V)),
        (0x8000_0000, 0xffff, true, overflow(X | V)),
    ] {
        assert_eq!(div_w(dividend, divisor, signed, X | N | Z | C), expected);
    }
}

#[test]
fn long_division_supports_quotient_only_and_both_remainder_forms() {
    for (high, low, divisor, signed, wide, keep, expected) in [
        (0, 7, 3, false, false, false, ok(2, 0, X)),
        (u32::MAX, 7, 3, false, false, true, ok(2, 1, X)),
        (
            0,
            0xffff_fff9,
            3,
            true,
            false,
            true,
            ok(0xffff_fffe, u32::MAX, X | N),
        ),
        (
            0,
            0xffff_fff9,
            3,
            true,
            false,
            false,
            ok(0xffff_fffe, 0, X | N),
        ),
        (1, 1, 2, false, true, true, ok(0x8000_0000, 1, X | N)),
        (
            u32::MAX,
            0xffff_fffb,
            2,
            true,
            true,
            true,
            ok(0xffff_fffe, u32::MAX, X | N),
        ),
        (0, 2, 3, true, true, true, ok(0, 2, X | Z)),
        (0, 0, u32::MAX, true, false, true, ok(0, 0, X | Z)),
        (
            u32::MAX,
            0x8000_0000,
            1,
            true,
            true,
            true,
            ok(0x8000_0000, 0, X | N),
        ),
        (
            0xffff_fffe,
            1,
            u32::MAX,
            false,
            true,
            true,
            ok(u32::MAX, 0, X | N),
        ),
    ] {
        assert_eq!(
            div_l(high, low, divisor, signed, wide, keep, X | N | Z | V | C),
            expected
        );
    }
}

#[test]
fn long_divide_by_zero_uses_low_half_and_preserves_signed_v() {
    for (low, signed, wide, ccr, expected) in [
        (0x8000_0000, false, false, X | Z | C, zero(X | N | V)),
        (0, false, true, X | N | C, zero(X | Z | V)),
        (7, true, false, X | V | C, zero(X | V | Z)),
        (0, true, true, X | N | C, zero(X | Z)),
    ] {
        assert_eq!(div_l(u32::MAX, low, 0, signed, wide, true, ccr), expected);
    }
}

#[test]
fn long_unsigned_and_narrow_signed_overflow_use_low_half_for_nz() {
    for (high, low, divisor, signed, wide, expected) in [
        (1, 0, 1, false, true, overflow(X | Z | V)),
        (1, 0x8000_0000, 1, false, true, overflow(X | N | V)),
        (u32::MAX, u32::MAX, 1, false, true, overflow(X | N | V)),
        (0, 0x8000_0000, u32::MAX, true, false, overflow(X | N | V)),
    ] {
        assert_eq!(
            div_l(high, low, divisor, signed, wide, true, X | C),
            expected
        );
    }
}

#[test]
fn signed_wide_overflow_tracks_half_signs_and_keeps_incoming_z() {
    for (high, low, divisor, ccr, expected) in [
        (0, 0x8000_0000, 1, X | N | Z, overflow(X | Z | V)),
        (1, 0x8000_0000, 1, X | C, overflow(X | N | V)),
        (0xffff_fffe, 1, 0xffff_fffd, X | N | C, overflow(X | V)),
        (0x8000_0000, 0, u32::MAX, X | N | Z, overflow(X | Z | V)),
        (0x8000_0000, 0, u32::MAX, X | N, overflow(X | V)),
        (0x8000_0000, 0, 1, X | N | Z, overflow(X | Z | V)),
        (0x8000_0000, 0, 0x8000_0000, X | N | C, overflow(X | V)),
    ] {
        assert_eq!(div_l(high, low, divisor, true, true, true, ccr), expected);
    }
}
