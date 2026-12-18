// SPDX-License-Identifier: MPL-2.0
//! The pure helpers of the integer core, against values derived by hand from the shifter,
//! `AddWithCarry`, `ThumbExpandImm_C`, saturation and `ConditionPassed` pseudo-code.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "test code"
)]

use top_cortexm::alu::{
    C, N, Q, Shift, V, Z, add_with_carry, cond_passed, decode_imm_shift, low_mask, sat_signed,
    sat_unsigned, shift_c, thumb_expand_imm_c,
};

#[test]
fn the_shifter_follows_the_manual() {
    use Shift::{Asr, Lsl, Lsr, Ror, Rrx};
    // (value, kind, amount, carry in) -> (result, carry out)
    let cases = [
        (0x8000_0001, Lsl, 1, false, 0x0000_0002, true),
        (0x8000_0001, Lsl, 0, true, 0x8000_0001, true),
        (0x8000_0001, Lsl, 0, false, 0x8000_0001, false),
        (0x8000_0001, Lsl, 31, true, 0x8000_0000, false),
        (0x8000_0001, Lsl, 32, false, 0, true),
        (0x8000_0001, Lsl, 33, true, 0, false),
        (0x8000_0001, Lsl, 255, true, 0, false),
        (0x8000_0001, Lsr, 1, false, 0x4000_0000, true),
        (0x8000_0001, Lsr, 31, true, 1, false),
        (0x8000_0001, Lsr, 32, false, 0, true),
        (0x8000_0001, Lsr, 33, true, 0, false),
        (0x8000_0001, Asr, 1, false, 0xC000_0000, true),
        (0x8000_0001, Asr, 31, true, 0xFFFF_FFFF, false),
        (0x8000_0001, Asr, 32, false, 0xFFFF_FFFF, true),
        (0x8000_0001, Asr, 200, false, 0xFFFF_FFFF, true),
        (0x7FFF_FFFF, Asr, 31, false, 0, true),
        (0x7FFF_FFFF, Asr, 32, true, 0, false),
        (0x8000_0001, Ror, 4, true, 0x1800_0000, false),
        (0x8000_0001, Ror, 32, false, 0x8000_0001, true),
        (0x8000_0001, Ror, 33, false, 0xC000_0000, true),
        (0x8000_0001, Ror, 0, true, 0x8000_0001, true),
        (0x0000_0003, Rrx, 1, true, 0x8000_0001, true),
        (0x0000_0003, Rrx, 1, false, 0x0000_0001, true),
    ];
    for (value, kind, amount, carry, result, out) in cases {
        assert_eq!(
            shift_c(value, kind, amount, carry),
            (result, out),
            "{value:#x} {kind:?} {amount} carry {carry}"
        );
    }
}

#[test]
fn immediate_shift_amounts_decode_their_special_cases() {
    assert_eq!(decode_imm_shift(0, 0), (Shift::Lsl, 0));
    assert_eq!(decode_imm_shift(0, 7), (Shift::Lsl, 7));
    assert_eq!(decode_imm_shift(1, 0), (Shift::Lsr, 32));
    assert_eq!(decode_imm_shift(2, 0), (Shift::Asr, 32));
    assert_eq!(decode_imm_shift(3, 0), (Shift::Rrx, 1));
    assert_eq!(decode_imm_shift(3, 5), (Shift::Ror, 5));
}

#[test]
fn add_with_carry_reports_carry_and_overflow() {
    // (x, y, carry in) -> (sum, carry out, overflow)
    let cases = [
        (0xFFFF_FFFF, 1, false, 0, true, false),
        (0x7FFF_FFFF, 1, false, 0x8000_0000, false, true),
        (0x8000_0000, 0x8000_0000, false, 0, true, true),
        (0xFFFF_FFFF, 0, true, 0, true, false),
        (5, 0xFFFF_FFFC, true, 2, true, false),
        (0, 0, false, 0, false, false),
        (0x8000_0000, 0xFFFF_FFFF, false, 0x7FFF_FFFF, true, true),
    ];
    for (x, y, carry, sum, out, overflow) in cases {
        assert_eq!(
            add_with_carry(x, y, carry),
            (sum, out, overflow),
            "{x:#x} + {y:#x} + {carry}"
        );
    }
}

#[test]
fn thumb_expand_imm_covers_the_patterns() {
    // Plain byte, the three replications, a rotated byte, and the unpredictable zero byte.
    assert_eq!(thumb_expand_imm_c(0x0AB, true), Some((0x0000_00AB, true)));
    assert_eq!(thumb_expand_imm_c(0x1AB, false), Some((0x00AB_00AB, false)));
    assert_eq!(thumb_expand_imm_c(0x2AB, true), Some((0xAB00_AB00, true)));
    assert_eq!(thumb_expand_imm_c(0x3AB, false), Some((0xABAB_ABAB, false)));
    assert_eq!(thumb_expand_imm_c(0x000, true), Some((0, true)));
    assert_eq!(thumb_expand_imm_c(0x4FF, true), Some((0x7F80_0000, false)));
    assert_eq!(thumb_expand_imm_c(0x400, false), Some((0x8000_0000, true)));
    assert_eq!(thumb_expand_imm_c(0xFFF, false), Some((0x0000_01FE, false)));
    assert_eq!(thumb_expand_imm_c(0x100, true), None);
    assert_eq!(thumb_expand_imm_c(0x200, true), None);
    assert_eq!(thumb_expand_imm_c(0x300, true), None);
}

#[test]
fn saturation_clips_and_reports() {
    assert_eq!(sat_signed(200, 8), (127, true));
    assert_eq!(sat_signed(-200, 8), (0xFFFF_FF80, true));
    assert_eq!(sat_signed(127, 8), (127, false));
    assert_eq!(sat_signed(-128, 8), (0xFFFF_FF80, false));
    assert_eq!(sat_signed(5, 1), (0, true));
    assert_eq!(sat_signed(-5, 1), (0xFFFF_FFFF, true));
    assert_eq!(sat_signed(i32::MIN, 32), (0x8000_0000, false));
    assert_eq!(sat_unsigned(300, 8), (255, true));
    assert_eq!(sat_unsigned(-1, 8), (0, true));
    assert_eq!(sat_unsigned(255, 8), (255, false));
    assert_eq!(sat_unsigned(5, 0), (0, true));
    assert_eq!(sat_unsigned(0, 0), (0, false));
    assert_eq!(sat_unsigned(i32::MAX, 31), (0x7FFF_FFFF, false));
}

#[test]
fn conditions_follow_the_flags() {
    // eq ne cs cc mi pl vs vc hi ls ge lt gt le, per flag state.
    let states: [(u32, [bool; 14]); 5] = [
        (
            Z | C,
            [
                true, false, true, false, false, true, false, true, false, true, true, false,
                false, true,
            ],
        ),
        (
            N,
            [
                false, true, false, true, true, false, false, true, false, true, false, true,
                false, true,
            ],
        ),
        (
            N | V,
            [
                false, true, false, true, true, false, true, false, false, true, true, false, true,
                false,
            ],
        ),
        (
            C,
            [
                false, true, true, false, false, true, false, true, true, false, true, false, true,
                false,
            ],
        ),
        (
            C | V,
            [
                false, true, true, false, false, true, true, false, true, false, false, true,
                false, true,
            ],
        ),
    ];
    for (flags, taken) in states {
        for (cond, want) in taken.iter().enumerate() {
            assert_eq!(
                cond_passed(cond as u32, flags),
                *want,
                "cond {cond} flags {flags:#x}"
            );
        }
        assert!(cond_passed(14, flags) && cond_passed(15, flags));
    }
    assert!(
        !cond_passed(0, Q),
        "the Q flag takes no part in a condition"
    );
}

#[test]
fn low_masks() {
    assert_eq!(low_mask(1), 1);
    assert_eq!(low_mask(8), 0xFF);
    assert_eq!(low_mask(31), 0x7FFF_FFFF);
    assert_eq!(low_mask(32), 0xFFFF_FFFF);
}
