// SPDX-License-Identifier: MPL-2.0
//! Unit tests. Encodings were produced by `llvm-mc` (LLVM 23.1.5, `-triple=armv6k` and
//! `-triple=thumbv6`); expected values were worked out by hand from the pseudo-code of the
//! page named in each test (ARM DDI 0100I, chapter A4).

use crate::bits::{Extend, clz, extend, pkhbt, pkhtb, rev, rev16, revsh, sel, smm, umaal, usada8};
use crate::decode::{ARM_ROWS, Level, Row, THUMB_ROWS, lookup_arm, lookup_thumb};
use crate::mul::{smla_xy, smlad, smlal_xy, smlald, smlaw_y, smul_xy, smulw_y};
use crate::sat::{qadd, qdadd, qdsub, qsub, sat_operand, ssat, ssat16, usat, usat16};
use crate::simd::{Op, Prefix, parallel};
use crate::{psr, simd};

const ARM_SAMPLES: &[(u32, &str)] = &[
    (0xFE32_15C4, "CDP2"),
    (0xFE62_15D4, "MCR2"),
    (0xFE72_15D4, "MRC2"),
    (0xFD92_1504, "LDC2 offset or pre-indexed"),
    (0xFC72_1504, "LDC2 downward"),
    (0xFC92_1507, "LDC2 upward"),
    (0xFD22_1504, "STC2 offset or pre-indexed"),
    (0xFCE2_1504, "STC2 upward"),
    (0xFC22_1504, "STC2 downward"),
    (0xFC42_1534, "MCRR2"),
    (0xFC52_1534, "MRRC2"),
    (0xFA00_0004, "BLX imm"),
    (0xF551_F004, "PLD immediate"),
    (0xF7D1_F102, "PLD register"),
    (0xF101_0200, "SETEND"),
    (0xF10A_01D3, "CPS"),
    (0xF10C_0080, "CPS"),
    (0xF102_001F, "CPS"),
    (0xF96D_0513, "SRS"),
    (0xF8B3_0A00, "RFE"),
    (0xF57F_F01F, "CLREX"),
    (0xE12F_FF33, "BLX reg"),
    (0xE12F_FF23, "BXJ"),
    (0xE16F_1F12, "CLZ"),
    (0xE121_2374, "BKPT"),
    (0xE103_1052, "QADD"),
    (0xE123_1052, "QSUB"),
    (0xE143_1052, "QDADD"),
    (0xE163_1052, "QDSUB"),
    (0xE101_43A2, "SMLAxy"),
    (0xE121_43C2, "SMLAWy"),
    (0xE121_03A2, "SMULWy"),
    (0xE142_14C3, "SMLALxy"),
    (0xE161_03E2, "SMULxy"),
    (0xE1E4_20D8, "LDRD"),
    (0xE004_20F6, "STRD"),
    (0xEC43_2714, "MCRR"),
    (0xEC53_2714, "MRRC"),
    (0xE042_1493, "UMAAL"),
    (0xE192_1F9F, "LDREX"),
    (0xE183_1F92, "STREX"),
    (0xE1B4_2F9F, "LDREXD"),
    (0xE1A4_1F92, "STREXD"),
    (0xE1D2_1F9F, "LDREXB"),
    (0xE1C3_1F92, "STREXB"),
    (0xE1F2_1F9F, "LDREXH"),
    (0xE1E3_1F92, "STREXH"),
    (0xE6BF_1F32, "REV"),
    (0xE6BF_1FB2, "REV16"),
    (0xE6FF_1FB2, "REVSH"),
    (0xE6A8_1F32, "SSAT16"),
    (0xE6E9_1F32, "USAT16"),
    (0xE682_1FB3, "SEL"),
    (0xE682_1473, "SXTAB16/SXTB16"),
    (0xE68F_1073, "SXTAB16/SXTB16"),
    (0xE6A2_1873, "SXTAB/SXTB"),
    (0xE6AF_1073, "SXTAB/SXTB"),
    (0xE6B2_1C73, "SXTAH/SXTH"),
    (0xE6C2_1073, "UXTAB16/UXTB16"),
    (0xE6E2_1073, "UXTAB/UXTB"),
    (0xE6F2_1073, "UXTAH/UXTH"),
    (0xE682_1F93, "PKHBT"),
    (0xE682_1053, "PKHTB"),
    (0xE6BF_1052, "SSAT"),
    (0xE6FF_1192, "USAT"),
    (0xE612_1F13, "parallel add/sub"),
    (0xE622_1F33, "parallel add/sub"),
    (0xE632_1F53, "parallel add/sub"),
    (0xE652_1F73, "parallel add/sub"),
    (0xE662_1F93, "parallel add/sub"),
    (0xE672_1FF3, "parallel add/sub"),
    (0xE701_4332, "SMLAD/SMUAD"),
    (0xE701_F312, "SMLAD/SMUAD"),
    (0xE701_4352, "SMLSD/SMUSD"),
    (0xE742_1433, "SMLALD"),
    (0xE742_1473, "SMLSLD"),
    (0xE751_4332, "SMMLA/SMMUL"),
    (0xE751_43D2, "SMMLS"),
    (0xE781_4312, "USADA8/USAD8"),
    (0xE781_F312, "USADA8/USAD8"),
];

const THUMB_SAMPLES: &[(u16, &str)] = &[
    (0x47C8, "BLX reg"),
    (0xE880, "BLX suffix"),
    (0xBE12, "BKPT"),
    (0x4611, "CPY"),
    (0xB211, "SXTH"),
    (0xB251, "SXTB"),
    (0xB291, "UXTH"),
    (0xB2D1, "UXTB"),
    (0xBA11, "REV"),
    (0xBA51, "REV16"),
    (0xBAD1, "REVSH"),
    (0xB658, "SETEND"),
    (0xB650, "SETEND"),
    (0xB667, "CPS"),
    (0xB672, "CPS"),
];

fn name(row: Option<&'static Row>) -> Option<&'static str> {
    row.map(|r| r.name)
}

#[test]
fn every_row_matches_its_assembled_sample() {
    for &(word, expected) in ARM_SAMPLES {
        assert_eq!(
            name(lookup_arm(word, Level::V6K)),
            Some(expected),
            "{word:08x}"
        );
    }
    for &(half, expected) in THUMB_SAMPLES {
        assert_eq!(
            name(lookup_thumb(half, Level::V6K)),
            Some(expected),
            "{half:04x}"
        );
    }
    for row in ARM_ROWS {
        assert!(ARM_SAMPLES.iter().any(|s| s.1 == row.name), "{}", row.name);
    }
    for row in THUMB_ROWS {
        assert!(
            THUMB_SAMPLES.iter().any(|s| s.1 == row.name),
            "{}",
            row.name
        );
    }
}

fn unconditional(row: &Row) -> bool {
    row.mask >> 28 == 0xF && row.value >> 28 == 0xF
}

#[test]
fn rows_are_well_formed_and_disjoint() {
    for rows in [ARM_ROWS, THUMB_ROWS] {
        for (i, a) in rows.iter().enumerate() {
            assert_eq!(a.value & !a.mask, 0, "{}", a.name);
            for b in &rows[i + 1..] {
                if unconditional(a) == unconditional(b) {
                    assert_ne!(
                        (a.value ^ b.value) & a.mask & b.mask,
                        0,
                        "{} / {}",
                        a.name,
                        b.name
                    );
                }
            }
        }
    }
}

#[test]
fn lookup_respects_level_condition_and_unallocated_space() {
    // CLREX is ARMv6K, REV is ARMv6, CLZ is ARMv5T.
    assert_eq!(lookup_arm(0xF57F_F01F, Level::V6), None);
    assert_eq!(lookup_arm(0xE6BF_1F32, Level::V5TEJ), None);
    assert_eq!(name(lookup_arm(0xE16F_1F12, Level::V5T)), Some("CLZ"));
    // The same words with condition 1111 are not these instructions.
    assert_eq!(lookup_arm(0xF16F_1F12, Level::V6K), None);
    // Parallel prefix 000 and operation 101 are unallocated.
    assert_eq!(lookup_arm(0xE602_1F13, Level::V6K), None);
    assert_eq!(lookup_arm(0xE612_1FB3, Level::V6K), None);
    // LDRD and STRD with an odd Rd are undefined (A4.1.26, A4.1.102).
    assert_eq!(name(lookup_arm(0xE1E4_20D8, Level::V6K)), Some("LDRD"));
    assert_eq!(lookup_arm(0xE1E4_30D8, Level::V6K), None);
    assert_eq!(lookup_arm(0xE004_30F6, Level::V6K), None);
    // Coprocessor space with P, U, N and W clear, and the space above CDP2.
    assert_eq!(lookup_arm(0xFC12_1504, Level::V6K), None);
    assert_eq!(lookup_arm(0xFF00_0000, Level::V6K), None);
    // PLD with a register offset has bit 4 clear (addressing mode 2).
    assert_eq!(
        name(lookup_arm(0xF7D1_F102, Level::V6K)),
        Some("PLD register")
    );
    assert_eq!(lookup_arm(0xF7D1_F112, Level::V6K), None);
    // A Thumb BLX suffix with bit 0 set is undefined.
    assert_eq!(lookup_thumb(0xE801, Level::V6K), None);
    // ARMv4T instructions are not additions: MOV r0, r0; MUL; LDRH; BX.
    for word in [0xE1A0_0000, 0xE000_0291, 0xE1D1_00B0, 0xE12F_FF11] {
        assert_eq!(lookup_arm(word, Level::V6K), None, "{word:08x}");
    }
}

#[test]
fn psr_fields() {
    // Table A4-1, row 6: UserMask 0xF80F0200.
    assert_eq!(psr::USER_WRITE_MASK, 0xF80F_0200);
    assert_eq!(psr::with_ge(0xFFFF_FFFF, 0b0101), 0xFFF5_FFFF);
    assert_eq!(psr::ge(psr::with_ge(0, 0b1010)), 0b1010);
}

// A4.1.46, A4.1.52, A4.1.50, A4.1.51.
#[test]
fn saturating_add_and_subtract() {
    const MAX: u32 = 0x7FFF_FFFF;
    const MIN: u32 = 0x8000_0000;
    assert_eq!(qadd(MAX, 1), (MAX, true));
    assert_eq!(qadd(MIN, u32::MAX), (MIN, true));
    assert_eq!(qadd(MAX, u32::MAX), (MAX - 1, false));
    assert_eq!(qsub(MIN, 1), (MIN, true));
    assert_eq!(qsub(0, MIN), (MAX, true));
    assert_eq!(qsub(5, 7), (0xFFFF_FFFE, false));
    // The doubling saturates, the sum does not: Q is still set.
    assert_eq!(qdadd(u32::MAX, 0x4000_0000), (MAX - 1, true));
    assert_eq!(qdadd(1, 0x3FFF_FFFF), (MAX, false));
    // 0 - 2 * -2^30 = 2^31 saturates in the subtraction only.
    assert_eq!(qdsub(0, 0xC000_0000), (MAX, true));
    assert_eq!(qdsub(u32::MAX, 0xC000_0000), (MAX, false));
}

// A4.1.91, A4.1.92, A4.1.138, A4.1.139.
#[test]
fn saturate_to_a_bit_position() {
    assert_eq!(sat_operand(0x8000_0000, true, 0), -1);
    assert_eq!(sat_operand(0x7FFF_FFFF, true, 0), 0);
    assert_eq!(sat_operand(0x8000_0000, true, 4), -0x0800_0000);
    assert_eq!(sat_operand(1, false, 31), i32::MIN);
    assert_eq!(ssat(127, 7), (127, false));
    assert_eq!(ssat(128, 7), (127, true));
    assert_eq!(ssat(-129, 7), (0xFFFF_FF80, true));
    assert_eq!(ssat(i32::MIN, 31), (0x8000_0000, false));
    assert_eq!(ssat(1, 0), (0, true));
    assert_eq!(usat(256, 8), (255, true));
    assert_eq!(usat(-1, 8), (0, true));
    assert_eq!(usat(255, 8), (255, false));
    assert_eq!(usat(1, 0), (0, true));
    assert_eq!(usat(i32::MAX, 31), (0x7FFF_FFFF, false));
    assert_eq!(ssat16(0x0080_FF7F, 7), (0x007F_FF80, true));
    assert_eq!(ssat16(0x8000_7FFF, 15), (0x8000_7FFF, false));
    assert_eq!(usat16(0xFFFF_0100, 8), (0x0000_00FF, true));
    assert_eq!(usat16(0x00FF_0001, 8), (0x00FF_0001, false));
}

// A4.1.62 (SADD16) and following pages.
#[test]
fn parallel_sixteen_bit() {
    use Op::{Add16, AddSubX, Sub16, SubAddX};
    let run = |p, o| parallel(p, o, 0x7FFF_8000, 0x0001_FFFF);
    // Low lane: -32768 + -1; high lane: 32767 + 1.
    assert_eq!(run(Prefix::Signed, Add16), (0x8000_7FFF, Some(0b1100)));
    assert_eq!(run(Prefix::SignedSaturating, Add16), (0x7FFF_8000, None));
    assert_eq!(run(Prefix::SignedHalving, Add16), (0x4000_BFFF, None));
    // Unsigned low lane: 0x8000 + 0xFFFF carries; high lane does not.
    assert_eq!(run(Prefix::Unsigned, Add16), (0x8000_7FFF, Some(0b0011)));
    assert_eq!(run(Prefix::UnsignedSaturating, Add16), (0x8000_FFFF, None));
    assert_eq!(run(Prefix::UnsignedHalving, Add16), (0x4000_BFFF, None));
    // Unsigned 0x8000 - 0xFFFF borrows; 0x7FFF - 1 does not.
    assert_eq!(run(Prefix::Unsigned, Sub16), (0x7FFE_8001, Some(0b1100)));
    assert_eq!(run(Prefix::UnsignedSaturating, Sub16), (0x7FFE_0000, None));
    assert_eq!(run(Prefix::UnsignedHalving, Sub16), (0x3FFF_C000, None));
    // Exchange: ADDSUBX adds Rm's low half to the high lane, subtracts its high half below.
    let x = |p, o| parallel(p, o, 0x0005_0003, 0x0004_0002);
    assert_eq!(x(Prefix::Signed, AddSubX), (0x0007_FFFF, Some(0b1100)));
    assert_eq!(x(Prefix::Signed, SubAddX), (0x0003_0007, Some(0b1111)));
    // Quirk 7: "no borrow" polarity on the exchanged unsigned forms.
    assert_eq!(x(Prefix::Unsigned, AddSubX), (0x0007_FFFF, Some(0b0000)));
    assert_eq!(x(Prefix::Unsigned, SubAddX), (0x0003_0007, Some(0b1100)));
}

// A4.1.63, A4.1.119, A4.1.125, A4.1.141.
#[test]
fn parallel_eight_bit() {
    use Op::{Add8, Sub8};
    let run = |p, o| parallel(p, o, 0x7F80_FF01, 0x01FF_0102);
    assert_eq!(run(Prefix::Signed, Add8), (0x807F_0003, Some(0b1011)));
    assert_eq!(run(Prefix::SignedSaturating, Add8), (0x7F80_0003, None));
    assert_eq!(run(Prefix::Unsigned, Add8), (0x807F_0003, Some(0b0110)));
    assert_eq!(run(Prefix::UnsignedSaturating, Add8), (0x80FF_FF03, None));
    assert_eq!(run(Prefix::Unsigned, Sub8), (0x7E81_FEFF, Some(0b1010)));
    assert_eq!(run(Prefix::UnsignedHalving, Sub8), (0x3FC0_7FFF, None));
    assert_eq!(run(Prefix::SignedHalving, Sub8), (0x3FC0_FFFF, None));
}

#[test]
fn parallel_has_thirty_six_forms() {
    let prefixes = (0..8).filter_map(simd::Prefix::from_bits).count();
    let ops = (0..8).filter_map(simd::Op::from_bits).count();
    assert_eq!(prefixes * ops, 36);
}

// A4.1.56, A4.1.57, A4.1.58, A4.1.13.
#[test]
fn reversal_and_clz() {
    assert_eq!(rev(0x1234_5678), 0x7856_3412);
    assert_eq!(rev16(0x1234_5678), 0x3412_7856);
    assert_eq!(revsh(0x1234_5680), 0xFFFF_8056);
    assert_eq!(revsh(0xFFFF_8012), 0x0000_1280);
    assert_eq!((clz(0), clz(1), clz(u32::MAX)), (32, 31, 0));
}

// A4.1.110 to A4.1.115 and A4.1.143 to A4.1.148.
#[test]
fn extension() {
    let rm = 0x8001_7F80;
    assert_eq!(extend(Extend::SignedByte, rm, 0, None), 0xFFFF_FF80);
    assert_eq!(extend(Extend::SignedByte, rm, 1, None), 0x7F);
    assert_eq!(extend(Extend::SignedHalf, rm, 2, Some(1)), 0xFFFF_8002);
    assert_eq!(extend(Extend::UnsignedByte, rm, 3, None), 0x80);
    assert_eq!(extend(Extend::UnsignedHalf, rm, 1, None), 0x017F);
    // Bytes 0 and 2 of the rotated operand; each lane wraps alone.
    assert_eq!(extend(Extend::SignedByte16, rm, 0, None), 0x0001_FF80);
    assert_eq!(
        extend(Extend::UnsignedByte16, rm, 1, Some(0xFFFF_FFFF)),
        0x007F_007E
    );
}

// A4.1.43, A4.1.44, A4.1.66.
#[test]
fn packing_and_selection() {
    assert_eq!(pkhbt(0xAAAA_1111, 0x0000_2222, 16), 0x2222_1111);
    assert_eq!(pkhtb(0xAAAA_1111, 0x2222_0000, 16), 0xAAAA_2222);
    assert_eq!(pkhtb(0xAAAA_1111, 0x8000_0000, 0), 0xAAAA_FFFF);
    assert_eq!(pkhtb(0xAAAA_1111, 0x7FFF_FFFF, 0), 0xAAAA_0000);
    assert_eq!(sel(0b0101, 0x1122_3344, 0xAABB_CCDD), 0xAA22_CC44);
}

// A4.1.127, A4.1.136, A4.1.137, A4.1.82 to A4.1.84.
#[test]
fn long_and_high_multiplies() {
    assert_eq!(
        umaal(u32::MAX, u32::MAX, u32::MAX, u32::MAX),
        (u32::MAX, u32::MAX)
    );
    assert_eq!(usada8(0x00FF_1020, 0xFF00_2010, 0), 0x21E);
    assert_eq!(usada8(1, 0, u32::MAX), 0);
    assert_eq!(
        smm(0x8000_0000, 0x8000_0000, None, false, false),
        0x4000_0000
    );
    // 1 * 0x80000000 as signed: -2^31, high word -1; rounding brings it to 0.
    assert_eq!(smm(1, 0x8000_0000, None, false, false), u32::MAX);
    assert_eq!(smm(1, 0x8000_0000, None, false, true), 0);
    assert_eq!(smm(1, 1, Some(5), true, false), 4);
    assert_eq!(smm(1, 1, Some(5), true, true), 5);
}

// A4.1.86, A4.1.74, A4.1.77: SMULxy, SMLAxy, SMLALxy.
#[test]
fn halfword_multiplies() {
    let (rm, rs) = (0x8000_0002, 0x8000_FFFF);
    assert_eq!(smul_xy(rm, false, rs, false), 0xFFFF_FFFE);
    assert_eq!(smul_xy(rm, true, rs, false), 0x0000_8000);
    assert_eq!(smul_xy(rm, false, rs, true), 0xFFFF_0000);
    assert_eq!(smul_xy(rm, true, rs, true), 0x4000_0000);
    // Overflow of the accumulation sets Q and wraps; it does not saturate.
    assert_eq!(
        smla_xy(rm, true, rs, true, 0x4000_0000),
        (0x8000_0000, true)
    );
    assert_eq!(
        smla_xy(rm, true, rs, true, 0x3FFF_FFFF),
        (0x7FFF_FFFF, false)
    );
    assert_eq!(
        smla_xy(rm, false, rs, false, 0x8000_0000),
        (0x7FFF_FFFE, true)
    );
    assert_eq!(smlal_xy(rm, false, rs, false, (1, 0)), (u32::MAX, u32::MAX));
    assert_eq!(
        smlal_xy(rm, true, rs, true, (0xC000_0000, 0x7FFF_FFFF)),
        (0, 0x8000_0000)
    );
}

// A4.1.88, A4.1.79: SMULWy, SMLAWy.
#[test]
fn word_by_halfword_multiplies() {
    assert_eq!(smulw_y(0x0001_0000, 0x1234_FFFE, false), 0xFFFF_FFFE);
    assert_eq!(smulw_y(0x0001_0000, 0x1234_FFFE, true), 0x1234);
    // The 48-bit product is truncated towards minus infinity.
    assert_eq!(smulw_y(1, 0x0000_FFFF, false), u32::MAX);
    assert_eq!(smulw_y(0x8000_0000, 0x8000_0000, true), 0x4000_0000);
    assert_eq!(
        smlaw_y(0x8000_0000, 0x8000_0000, true, 0x4000_0000),
        (0x8000_0000, true)
    );
    assert_eq!(smlaw_y(0x0001_0000, 5, false, 10), (15, false));
}

// A4.1.85, A4.1.89, A4.1.75, A4.1.80, A4.1.78, A4.1.81.
#[test]
fn dual_multiplies() {
    // Halves: Rm = (3, 2), Rs = (7, 5), written (top, bottom).
    let (rm, rs) = (0x0003_0002, 0x0007_0005);
    assert_eq!(smlad(rm, rs, 0, false, false), (31, false));
    assert_eq!(smlad(rm, rs, 0, true, false), (29, false));
    assert_eq!(smlad(rm, rs, 0, false, true), (0xFFFF_FFF5, false));
    assert_eq!(smlad(rm, rs, 100, true, true), (99, false));
    let min = 0x8000_8000;
    assert_eq!(smlad(min, min, 0, false, false), (0x8000_0000, true));
    assert_eq!(
        smlad(min, min, u32::MAX, false, false),
        (0x7FFF_FFFF, false)
    );
    assert_eq!(smlad(min, min, 0, false, true), (0, false));
    assert_eq!(smlald(min, min, (0, 0), false, false), (0x8000_0000, 0));
    assert_eq!(smlald(rm, rs, (0, 0), false, true), (0xFFFF_FFF5, u32::MAX));
    assert_eq!(smlald(rm, rs, (u32::MAX, u32::MAX), false, false), (30, 0));
}

/// One lane of the parallel family, as chapter A4 defines it, in the lane's own integer types:
/// the stored bits and the GE value, for an addition and for a subtraction.
macro_rules! lane_model {
    ($name:ident, $signed:ty, $unsigned:ty) => {
        fn $name(prefix: Prefix, add: bool, a: $unsigned, b: $unsigned) -> (u32, Option<bool>) {
            let (sa, sb) = (a as $signed, b as $signed);
            let half = |x: i32, y: i32| (if add { x + y } else { x - y }).div_euclid(2);
            let modulo = if add {
                a.wrapping_add(b)
            } else {
                a.wrapping_sub(b)
            };
            let (stored, ge) = match (prefix, add) {
                // A sum that overflows has the sign of its operands.
                (Prefix::Signed, true) => (
                    modulo,
                    Some(sa.checked_add(sb).map_or(sa >= 0, |sum| sum >= 0)),
                ),
                (Prefix::Signed, false) => (modulo, Some(sa >= sb)),
                (Prefix::Unsigned, true) => (modulo, Some(a.checked_add(b).is_none())),
                (Prefix::Unsigned, false) => (modulo, Some(a >= b)),
                (Prefix::SignedSaturating, true) => (sa.saturating_add(sb) as $unsigned, None),
                (Prefix::SignedSaturating, false) => (sa.saturating_sub(sb) as $unsigned, None),
                (Prefix::UnsignedSaturating, true) => (a.saturating_add(b), None),
                (Prefix::UnsignedSaturating, false) => (a.saturating_sub(b), None),
                (Prefix::SignedHalving, _) => (half(sa.into(), sb.into()) as $unsigned, None),
                (Prefix::UnsignedHalving, _) => (half(a.into(), b.into()) as $unsigned, None),
            };
            (stored.into(), ge)
        }
    };
}

lane_model!(byte_lane, i8, u8);
lane_model!(half_lane, i16, u16);

fn prefixes() -> impl Iterator<Item = Prefix> {
    (0..8).filter_map(Prefix::from_bits)
}

/// Every pair of bytes, in each lane, with other values beside it.
#[test]
fn every_byte_pair_in_every_lane() {
    let pairs = (0..=u8::MAX).flat_map(|a| (0..=u8::MAX).map(move |b| (a, b)));
    for (a, b) in pairs {
        let rn = [a, b, !a, 0x80];
        let rm = [b, a, 0x7F, !b];
        for prefix in prefixes() {
            for (op, add) in [(Op::Add8, true), (Op::Sub8, false)] {
                let (mut rd, mut ge) = (0, None);
                for i in 0..4 {
                    let (bits, flag) = byte_lane(prefix, add, rn[i], rm[i]);
                    rd |= bits << (8 * i);
                    if let Some(flag) = flag {
                        *ge.get_or_insert(0) |= u8::from(flag) << i;
                    }
                }
                let got = parallel(prefix, op, u32::from_le_bytes(rn), u32::from_le_bytes(rm));
                assert_eq!(got, (rd, ge), "{prefix:?} {op:?} {rn:02x?} {rm:02x?}");
            }
        }
    }
}

/// Edge values in both halves, straight and exchanged. A half writes two GE bits.
#[test]
fn halfword_edges_in_both_lanes() {
    const EDGES: [u16; 8] = [0, 1, 2, 0x7FFE, 0x7FFF, 0x8000, 0x8001, 0xFFFF];
    // Operation, Rm exchanged, high lane adds, low lane adds.
    let ops = [
        (Op::Add16, false, true, true),
        (Op::AddSubX, true, true, false),
        (Op::SubAddX, true, false, true),
        (Op::Sub16, false, false, false),
    ];
    for i in 0..8_usize.pow(4) {
        let [n_hi, n_lo, m_hi, m_lo] = [i >> 9, i >> 6, i >> 3, i].map(|e| EDGES[e & 7]);
        let word = |hi, lo| u32::from(hi) << 16 | u32::from(lo);
        for prefix in prefixes() {
            for (op, exchanged, add_hi, add_lo) in ops {
                let (b_hi, b_lo) = if exchanged {
                    (m_lo, m_hi)
                } else {
                    (m_hi, m_lo)
                };
                let (hi, ge_hi) = half_lane(prefix, add_hi, n_hi, b_hi);
                let (lo, ge_lo) = half_lane(prefix, add_lo, n_lo, b_lo);
                let ge = ge_hi
                    .zip(ge_lo)
                    .map(|(hi, lo)| (u8::from(hi) * 0b1100) | (u8::from(lo) * 0b0011));
                let got = parallel(prefix, op, word(n_hi, n_lo), word(m_hi, m_lo));
                assert_eq!(
                    got,
                    (hi << 16 | lo, ge),
                    "{prefix:?} {op:?} {n_hi:04x} {n_lo:04x} {m_hi:04x} {m_lo:04x}"
                );
            }
        }
    }
}

// A4.1.66: each GE bit chooses its own byte.
#[test]
fn selection_by_every_flag_pattern() {
    let (rn, rm) = ([1, 2, 3, 4], [5, 6, 7, 8]);
    for ge in 0..16_u8 {
        let want = core::array::from_fn(|i| if ge >> i & 1 == 1 { rn[i] } else { rm[i] });
        let got = sel(ge, u32::from_le_bytes(rn), u32::from_le_bytes(rm));
        assert_eq!(got, u32::from_le_bytes(want), "GE {ge:04b}");
    }
}
