// SPDX-License-Identifier: MPL-2.0
//! Encodings pinned to NEC's user's manual U10504E, figure 16-1 (integer unit
//! and CP0), section 17.6 (coprocessor 1), and tables 3-12 and 7-14 (clocks).

use top_vr4300::{Format, Op, clocks, decode, float_clocks};

const fn special(function: u32) -> u32 {
    function
}

const fn regimm(code: u32) -> u32 {
    (1 << 26) | (code << 16)
}

const fn cop(unit: u32, sub: u32, rt: u32, function: u32) -> u32 {
    ((16 + unit) << 26) | (sub << 21) | (rt << 16) | function
}

#[test]
fn primary_map_corners() {
    for (row, op) in [
        (2, Op::J),
        (4, Op::Beq),
        (7, Op::Bgtz),
        (9, Op::Addiu),
        (15, Op::Lui),
        (19, Op::Rsvd),
        (20, Op::Beql),
        (25, Op::Daddiu),
        (26, Op::Ldl),
        (31, Op::Rsvd),
        (34, Op::Lwl),
        (39, Op::Lwu),
        (44, Op::Sdl),
        (46, Op::Swr),
        (47, Op::Cache),
        (48, Op::Ll),
        (50, Op::Cop2),
        (52, Op::Lld),
        (55, Op::Ld),
        (56, Op::Sc),
        (61, Op::Sdc1),
        (63, Op::Sd),
    ] {
        assert_eq!(decode(row << 26), op, "row {row}");
    }
}

#[test]
fn special_map() {
    for (function, op) in [
        (0, Op::Sll),
        (1, Op::Rsvd),
        (3, Op::Sra),
        (9, Op::Jalr),
        (12, Op::Syscall),
        (15, Op::Sync),
        (20, Op::Dsllv),
        (23, Op::Dsrav),
        (27, Op::Divu),
        (31, Op::Ddivu),
        (39, Op::Nor),
        (43, Op::Sltu),
        (47, Op::Dsubu),
        (52, Op::Teq),
        (54, Op::Tne),
        (60, Op::Dsll32),
        (63, Op::Dsra32),
    ] {
        assert_eq!(decode(special(function)), op, "function {function}");
    }
}

#[test]
fn regimm_map() {
    for (code, op) in [
        (0, Op::Bltz),
        (3, Op::Bgezl),
        (4, Op::Rsvd),
        (12, Op::Teqi),
        (13, Op::Rsvd),
        (14, Op::Tnei),
        (17, Op::Bgezal),
        (19, Op::Bgezall),
        (31, Op::Rsvd),
    ] {
        assert_eq!(decode(regimm(code)), op, "code {code}");
    }
}

#[test]
fn coprocessor_zero_map() {
    assert_eq!(decode(cop(0, 0, 0, 0)), Op::Mfc0);
    assert_eq!(decode(cop(0, 5, 0, 0)), Op::Dmtc0);
    assert_eq!(decode(cop(0, 16, 0, 8)), Op::Tlbp);
    assert_eq!(decode(cop(0, 16, 0, 24)), Op::Eret);
    // Code 16 raises the reserved-instruction exception; the other unused
    // codes do nothing.
    assert_eq!(decode(cop(0, 16, 0, 16)), Op::Rsvd);
    assert_eq!(decode(cop(0, 16, 0, 0)), Op::Cop0Invalid);
    assert_eq!(decode(cop(0, 16, 0, 63)), Op::Cop0Invalid);
}

#[test]
fn coprocessor_one_map() {
    assert_eq!(decode(cop(1, 2, 0, 0)), Op::Cfc1);
    assert_eq!(decode(cop(1, 8, 3, 0)), Op::Bc1tl);
    assert_eq!(decode(cop(1, 8, 4, 0)), Op::Rsvd);
    assert_eq!(decode(cop(1, 16, 0, 0)), Op::FAdd);
    assert_eq!(decode(cop(1, 17, 0, 15)), Op::FloorW);
    assert_eq!(decode(cop(1, 17, 0, 37)), Op::CvtL);
    assert_eq!(decode(cop(1, 16, 0, 48)), Op::FCmp);
    assert_eq!(decode(cop(1, 20, 0, 33)), Op::CvtD);
    assert_eq!(decode(cop(1, 21, 0, 0)), Op::Rsvd);
}

#[test]
fn multiply_and_divide_clocks() {
    for (op, expected) in [
        (Op::Mult, 5),
        (Op::Dmultu, 8),
        (Op::Div, 37),
        (Op::Ddivu, 69),
        (Op::Addu, 1),
    ] {
        assert_eq!(clocks(op), expected);
    }
}

#[test]
fn floating_point_clocks() {
    for (op, format, expected) in [
        (Op::FAdd, Format::Single, Some(3)),
        (Op::FMul, Format::Double, Some(8)),
        (Op::FDiv, Format::Single, Some(29)),
        (Op::FSqrt, Format::Double, Some(58)),
        (Op::FNeg, Format::Double, Some(1)),
        (Op::TruncL, Format::Single, Some(5)),
        (Op::CvtS, Format::Double, Some(2)),
        (Op::CvtS, Format::Single, None),
        (Op::CvtD, Format::Single, Some(1)),
        (Op::CvtD, Format::Long, Some(5)),
        (Op::FCmp, Format::Single, Some(1)),
        (Op::FAdd, Format::Word, None),
    ] {
        assert_eq!(float_clocks(op, format), expected, "{op:?} {format:?}");
    }
}
