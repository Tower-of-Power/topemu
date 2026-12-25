// SPDX-License-Identifier: MPL-2.0
//! Vector computations against the expected results of n64-systemtest
//! (reference 2 of the crate header). The file named in each comment is
//! relative to that suite's `src/tests/rsp/`.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "expected values are written as fixed-width bit patterns"
)]

use top_rsp::{Function, Vector, VectorUnit, divide, execute_vector, select};

const VMULF: u32 = 0;
const VMULU: u32 = 1;
const VRNDP: u32 = 2;
const VMULQ: u32 = 3;
const VMUDL: u32 = 4;
const VMUDM: u32 = 5;
const VMUDN: u32 = 6;
const VMUDH: u32 = 7;
const VMACF: u32 = 8;
const VMACU: u32 = 9;
const VRNDN: u32 = 10;
const VMACQ: u32 = 11;
const VMADL: u32 = 12;
const VMADM: u32 = 13;
const VMADN: u32 = 14;
const VMADH: u32 = 15;
const VADD: u32 = 16;
const VSUB: u32 = 17;
const VABS: u32 = 19;
const VADDC: u32 = 20;
const VSUBC: u32 = 21;
const VSAR: u32 = 29;
const VLT: u32 = 32;
const VGE: u32 = 35;
const VCL: u32 = 36;
const VCH: u32 = 37;
const VCR: u32 = 38;
const VMRG: u32 = 39;
const VRCP: u32 = 48;
const VRCPL: u32 = 49;
const VRCPH: u32 = 50;
const VMOV: u32 = 51;
const VRSQ: u32 = 52;
const VRSQL: u32 = 53;
const VRSQH: u32 = 54;

const A: Vector = [0, 0, 0, 0xe000, 0x8001, 0x8000, 0x7fff, 0x8000];
const B: Vector = [0, 1, 0xffff, 0xffff, 0x8000, 0x7fff, 0x7fff, 0x8000];
/// First operand of the `N` forms.
const A_MIXED: Vector = [0, 0x8000, 0xffff, 0x8000, 0x8001, 0x8000, 0x7fff, 0x8000];

/// Runs `op vd, vs, vt[selector]`.
fn run(unit: &mut VectorUnit, op: u32, vd: u32, vs: u32, vt: u32, selector: u32) {
    let word = 18 << 26 | 1 << 25 | selector << 21 | vt << 16 | vs << 11 | vd << 6 | op;
    execute_vector(unit, word);
}

/// A unit with `vt` in register 0 and `vs` in register 1.
fn unit(vt: Vector, vs: Vector) -> VectorUnit {
    let mut unit = VectorUnit::default();
    unit.registers[0] = vt;
    unit.registers[1] = vs;
    unit
}

/// Checks register 2 and the accumulator.
#[track_caller]
fn expect(unit: &VectorUnit, result: Vector, high: Vector, middle: Vector, low: Vector) {
    assert_eq!(unit.registers[2], result, "result");
    assert_eq!(unit.accumulator.high, high, "high");
    assert_eq!(unit.accumulator.middle, middle, "middle");
    assert_eq!(unit.accumulator.low, low, "low");
}

const ZERO: Vector = [0; 8];

#[test]
fn multiplies_replace_the_accumulator() {
    // op_vmulf.rs
    let mut u = unit(A, B);
    run(&mut u, VMULF, 2, 1, 0, 0);
    expect(
        &u,
        [0, 0, 0, 0, 0x7fff, 0x8001, 0x7ffe, 0x7fff],
        [0, 0, 0, 0, 0, 0xffff, 0, 0],
        [0, 0, 0, 0, 0x7fff, 0x8001, 0x7ffe, 0x8000],
        [
            0x8000, 0x8000, 0x8000, 0xc000, 0x8000, 0x8000, 0x8002, 0x8000,
        ],
    );
    // op_vmulu.rs
    let mut first = A;
    first[2] = 0x10;
    let mut u = unit(first, B);
    run(&mut u, VMULU, 2, 1, 0, 0);
    expect(
        &u,
        [0, 0, 0, 0, 0x7fff, 0, 0x7ffe, 0xffff],
        [0, 0, 0, 0, 0, 0xffff, 0, 0],
        [0, 0, 0, 0, 0x7fff, 0x8001, 0x7ffe, 0x8000],
        [
            0x8000, 0x8000, 0x7fe0, 0xc000, 0x8000, 0x8000, 0x8002, 0x8000,
        ],
    );
    // op_vmudl.rs
    let mut u = unit(A, B);
    run(&mut u, VMUDL, 2, 1, 0, 0);
    let low = [0, 0, 0, 0xdfff, 0x4000, 0x3fff, 0x3fff, 0x4000];
    expect(&u, low, ZERO, ZERO, low);
    // op_vmudm.rs
    let mut u = unit(A, B);
    run(&mut u, VMUDM, 2, 1, 0, 0);
    let middle = [0, 0, 0, 0xffff, 0xbfff, 0x3fff, 0x3fff, 0xc000];
    expect(
        &u,
        middle,
        [0, 0, 0, 0xffff, 0xffff, 0, 0, 0xffff],
        middle,
        [0, 0, 0, 0x2000, 0x8000, 0x8000, 1, 0],
    );
    // op_vmudn.rs
    let mut u = unit(A_MIXED, B);
    run(&mut u, VMUDN, 2, 1, 0, 0);
    let low = [0, 0x8000, 1, 0x8000, 0x8000, 0x8000, 1, 0];
    expect(
        &u,
        low,
        [0, 0xffff, 0xffff, 0xffff, 0xffff, 0xffff, 0, 0xffff],
        [0, 0xffff, 0xffff, 0x8000, 0xc000, 0xc000, 0x3fff, 0xc000],
        low,
    );
    // op_vmudh.rs
    let mut u = unit(A, B);
    run(&mut u, VMUDH, 2, 1, 0, 0);
    expect(
        &u,
        [0, 0, 0, 0x2000, 0x7fff, 0x8000, 0x7fff, 0x7fff],
        [0, 0, 0, 0, 0x3fff, 0xc000, 0x3fff, 0x4000],
        [0, 0, 0, 0x2000, 0x8000, 0x8000, 1, 0],
        ZERO,
    );
}

/// The accumulator after `VMULF` of the operands, then `op` on them.
fn after_fraction(op: u32, vt: Vector) -> VectorUnit {
    let mut u = unit(vt, B);
    u.registers[3] = A;
    run(&mut u, VMULF, 2, 1, 3, 0);
    run(&mut u, op, 2, 1, 0, 0);
    u
}

#[test]
fn accumulating_multiplies_add_to_the_accumulator() {
    // op_vmacf.rs, op_vmacu.rs
    let high = [0, 0, 0, 0, 0, 0xffff, 0, 1];
    let middle = [0, 0, 0, 1, 0xfffe, 2, 0xfffc, 0];
    let low = [0x8000, 0x8000, 0x8000, 0, 0x8000, 0x8000, 0x8004, 0x8000];
    let signed = [0, 0, 0, 1, 0x7fff, 0x8000, 0x7fff, 0x7fff];
    expect(&after_fraction(VMACF, A), signed, high, middle, low);
    let unsigned = [0, 0, 0, 1, 0xffff, 0, 0xffff, 0xffff];
    expect(&after_fraction(VMACU, A), unsigned, high, middle, low);
    // op_vmadl.rs
    expect(
        &after_fraction(VMADL, A),
        [
            0x8000, 0x8000, 0x8000, 0x9fff, 0xc000, 0xbfff, 0xc001, 0xffff,
        ],
        [0, 0, 0, 0, 0, 0xffff, 0, 0],
        [0, 0, 0, 1, 0x7fff, 0x8001, 0x7ffe, 0x8000],
        [
            0x8000, 0x8000, 0x8000, 0x9fff, 0xc000, 0xbfff, 0xc001, 0xc000,
        ],
    );
    // op_vmadm.rs
    expect(
        &after_fraction(VMADM, A),
        [0, 0, 0, 0xffff, 0x3fff, 0xc001, 0x7fff, 0x4000],
        [0, 0, 0, 0xffff, 0, 0xffff, 0, 0],
        [0, 0, 0, 0xffff, 0x3fff, 0xc001, 0xbffd, 0x4000],
        [0x8000, 0x8000, 0x8000, 0xe000, 0, 0, 0x8003, 0x8000],
    );
    // op_vmadh.rs
    expect(
        &after_fraction(VMADH, A),
        [0, 0, 0, 0x2000, 0x7fff, 0x8000, 0x7fff, 0x7fff],
        [0, 0, 0, 0, 0x3fff, 0xc000, 0x3fff, 0x4000],
        [0, 0, 0, 0x2000, 0xffff, 1, 0x7fff, 0x8000],
        [
            0x8000, 0x8000, 0x8000, 0xc000, 0x8000, 0x8000, 0x8002, 0x8000,
        ],
    );
    // op_vmadn.rs: both steps use the mixed operands.
    let mut u = unit(A_MIXED, B);
    run(&mut u, VMULF, 2, 1, 0, 0);
    run(&mut u, VMADN, 2, 1, 0, 0);
    expect(
        &u,
        [0x8000, 0, 0x8003, 0, 0, 0, 0xffff, 0x8000],
        [0, 0xffff, 0xffff, 0xffff, 0, 0xffff, 0, 0],
        [0, 0xffff, 0xffff, 0x8002, 0x4000, 0x4002, 0xbffd, 0x4000],
        [0x8000, 0, 0x8003, 0, 0, 0, 0x8003, 0x8000],
    );
}

#[test]
fn quantised_multiply() {
    // op_vmulq.rs
    let mut u = unit(
        [0, 1, 0x7fff, 0x7fff, 0x8000, 0x8000, 0xfffe, 0xffff],
        [0, 1, 0x7fff, 0xffff, 0x7fff, 0x7fff, 1, 1],
    );
    run(&mut u, VMULQ, 2, 1, 0, 0);
    expect(
        &u,
        [0, 0, 0x7ff0, 0xc010, 0x8000, 0x8000, 0, 0],
        [0, 0, 0x3fff, 0xffff, 0xc000, 0xc000, 0, 0],
        [0, 1, 1, 0x8020, 0x801f, 0x801f, 0x1d, 0x1e],
        ZERO,
    );
}

#[test]
fn quantised_accumulate_moves_towards_zero() {
    // op_vmacq.rs: (upper 32 bits before, after, result).
    let cases: [(u32, u32, u16); 10] = [
        (0, 0, 0),
        (0x1f, 0x1f, 0),
        (0x20, 0x20, 0x10),
        (0x40, 0x20, 0x10),
        (0x60, 0x60, 0x30),
        (0x0001_0000, 0x0000_ffe0, 0x7ff0),
        (0x7fff_ffc0, 0x7fff_ffa0, 0x7ff0),
        (0x8000_0000, 0x8000_0020, 0x8000),
        (0xffff_ffc0, 0xffff_ffe0, 0xfff0),
        (0xffff_ffe0, 0xffff_ffe0, 0xfff0),
    ];
    for (before, after, result) in cases {
        let mut u = unit(A, B);
        u.accumulator.high = [(before >> 16) as u16; 8];
        u.accumulator.middle = [before as u16; 8];
        u.accumulator.low = [0x1234; 8];
        run(&mut u, VMACQ, 2, 1, 0, 0);
        assert_eq!(u.accumulator.high, [(after >> 16) as u16; 8], "{before:x}");
        assert_eq!(u.accumulator.middle, [after as u16; 8], "{before:x}");
        assert_eq!(u.accumulator.low, [0x1234; 8]);
        assert_eq!(u.registers[2], [result; 8], "{before:x}");
    }
}

/// `VMUDH` and `VMADL` of the suite's operands, then a rounding of register
/// 4 with `vs_field`.
fn round(op: u32, vs_field: u32) -> VectorUnit {
    let mut u = unit(
        [0, 1, 1, 0x7fff, 0xffff, 0x7fff, 0x3fff, 0x8000],
        [0, 1, 0xffff, 0xffff, 0xffff, 0x7fff, 0x7fff, 0x7fff],
    );
    u.registers[4] = [0, 1, 2, 0x7fff, 0xffff, 0x8000, 0x8001, 0x8002];
    run(&mut u, VMUDH, 2, 1, 0, 0);
    run(&mut u, VMADL, 2, 1, 0, 0);
    run(&mut u, op, 2, vs_field, 4, 0);
    u
}

#[test]
fn roundings_act_on_one_sign() {
    // op_vrndp.rs
    expect(
        &round(VRNDP, 6),
        [0, 1, 0xffff, 0x8001, 1, 0x7fff, 0x7fff, 0x8000],
        [0, 0, 0xffff, 0xffff, 0, 0x3fff, 0x1fff, 0xc000],
        [0, 1, 0xffff, 0x8001, 1, 0, 0x4000, 0x8000],
        [0, 1, 0, 0x7ffe, 0xfffd, 0xbfff, 0xa000, 0x3fff],
    );
    expect(
        &round(VRNDP, 7),
        [0, 2, 0xffff, 0x8001, 0, 0x7fff, 0x7fff, 0x8000],
        [0, 0, 0xffff, 0xffff, 0, 0x3ffe, 0x1ffe, 0xc000],
        [0, 2, 0xffff, 0x8001, 0, 0x8001, 0xc002, 0x8000],
        [0, 0, 0, 0x7ffe, 0xfffe, 0x3fff, 0x1fff, 0x3fff],
    );
    // op_vrndn.rs
    expect(
        &round(VRNDN, 6),
        [0, 1, 0xffff, 0x8001, 1, 0x7fff, 0x7fff, 0x8000],
        [0, 0, 0xffff, 0xffff, 0, 0x3fff, 0x1fff, 0xc000],
        [0, 1, 0xffff, 0x8001, 1, 1, 0x4001, 0x7fff],
        [0, 0, 2, 0xfffd, 0xfffe, 0x3fff, 0x1fff, 0xc001],
    );
    expect(
        &round(VRNDN, 7),
        [0, 1, 1, 0, 1, 0x7fff, 0x7fff, 0x8000],
        [0, 0, 0, 0, 0, 0x3fff, 0x1fff, 0xc000],
        [0, 1, 1, 0, 1, 1, 0x4001, 2],
        [0, 0, 0, 0x7ffe, 0xfffe, 0x3fff, 0x1fff, 0x3fff],
    );
}

#[test]
fn the_accumulator_wraps_at_48_bits() {
    // op_vrndp.rs, "accumulator itself overflowed"
    let mut u = unit(
        [0x8000, 0x7fff, 0x7fff, 0, 0, 0, 0, 0],
        [0x8000, 0x8000, 0x7fff, 0, 0, 0, 0, 0],
    );
    run(&mut u, VMUDH, 2, 1, 0, 0);
    for _ in 0..32769 {
        run(&mut u, VRNDP, 2, 1, 0, 0);
    }
    expect(
        &u,
        [0x8000, 0x8000, 0x7fff, 0, 0, 0, 0, 0],
        [0xffff, 0xc000, 0x7fff, 0, 0, 0, 0, 0],
        [0x8000, 0x8000, 0, 0, 0, 0, 0, 0],
        ZERO,
    );
    for _ in 0..3 {
        run(&mut u, VRNDP, 2, 1, 0, 0);
    }
    expect(
        &u,
        [0x8000, 0x8000, 0x8000, 0, 0, 0, 0, 0],
        [0xffff, 0xc000, 0x8000, 0, 0, 0, 0, 0],
        [0x8000, 0x8000, 0x7ffd, 0, 0, 0, 0, 0],
        ZERO,
    );
}

#[test]
fn element_selectors() {
    let v = [0, 1, 2, 3, 4, 5, 6, 7];
    assert_eq!(select(v, 0), v);
    assert_eq!(select(v, 1), v);
    assert_eq!(select(v, 2), [0, 0, 2, 2, 4, 4, 6, 6]);
    assert_eq!(select(v, 3), [1, 1, 3, 3, 5, 5, 7, 7]);
    assert_eq!(select(v, 4), [0, 0, 0, 0, 4, 4, 4, 4]);
    assert_eq!(select(v, 7), [3, 3, 3, 3, 7, 7, 7, 7]);
    assert_eq!(select(v, 8), [0; 8]);
    assert_eq!(select(v, 15), [7; 8]);
}

#[test]
fn add_and_subtract_use_and_clear_the_carry() {
    let mut u = unit([1; 8], [0x7fff, 1, 0x8000, 0, 5, 5, 5, 5]);
    u.vco = 0xff02;
    run(&mut u, VADD, 2, 1, 0, 0);
    assert_eq!(u.registers[2][..4], [0x7fff, 3, 0x8001, 1]);
    assert_eq!(u.accumulator.low[..4], [0x8000, 3, 0x8001, 1]);
    assert_eq!(u.vco, 0);
    u.vco = 0x0002;
    run(&mut u, VSUB, 2, 1, 0, 0);
    assert_eq!(u.registers[2][..4], [0x7ffe, 0xffff, 0x8000, 0xffff]);
    assert_eq!(u.accumulator.low[2], 0x7fff);
}

#[test]
fn carry_producers_set_vco() {
    let mut u = unit([1; 8], [0xffff, 1, 0, 0, 0, 0, 0, 0]);
    run(&mut u, VADDC, 2, 1, 0, 0);
    assert_eq!(u.registers[2][..3], [0, 2, 1]);
    assert_eq!(u.vco, 0x0001);
    run(&mut u, VSUBC, 2, 1, 0, 0);
    assert_eq!(u.registers[2][..3], [0xfffe, 0, 0xffff]);
    // Element 1 is equal; elements 2 to 7 borrow.
    assert_eq!(u.vco, 0xfdfc);
}

#[test]
fn absolute_value_of_the_most_negative_number() {
    let mut u = unit(
        [0x8000, 0x8000, 5, 5, 5, 0, 0, 0],
        [0xffff, 1, 0xffff, 0, 1, 0, 0, 0],
    );
    run(&mut u, VABS, 2, 1, 0, 0);
    assert_eq!(u.registers[2][..5], [0x7fff, 0x8000, 0xfffb, 0, 5]);
    assert_eq!(u.accumulator.low[..5], [0x8000, 0x8000, 0xfffb, 0, 5]);
}

#[test]
fn compares_order_32_bit_values() {
    // VSUBC on the low halves, then VLT or VGE on the high halves.
    let pairs: [(u32, u32); 8] = [
        (0, 0),
        (1, 2),
        (2, 1),
        (0x0001_0000, 0xffff),
        (0xffff_ffff, 0),
        (0x8000_0000, 0x7fff_ffff),
        (0x1234_5678, 0x1234_5678),
        (0x1234_5677, 0x1234_5678),
    ];
    for (op, less) in [(VLT, true), (VGE, false)] {
        let mut u = VectorUnit::default();
        for (i, (a, b)) in pairs.iter().enumerate() {
            u.registers[1][i] = (a >> 16) as u16;
            u.registers[0][i] = (b >> 16) as u16;
            u.registers[4][i] = *a as u16;
            u.registers[3][i] = *b as u16;
        }
        run(&mut u, VSUBC, 5, 4, 3, 0);
        run(&mut u, op, 2, 1, 0, 0);
        for (i, (a, b)) in pairs.iter().enumerate() {
            let expected = ((*a as i32) < (*b as i32)) == less;
            assert_eq!(u.vcc & (1 << i) != 0, expected, "{a:x} {b:x}");
        }
        assert_eq!((u.vco, u.vcc >> 8), (0, 0));
        // The merge then picks the matching low halves.
        let vcc = u.vcc;
        u.vco = 0xffff;
        run(&mut u, VMRG, 2, 4, 3, 0);
        for (i, (a, b)) in pairs.iter().enumerate() {
            let picked = if vcc & (1 << i) != 0 { a } else { b };
            assert_eq!(u.registers[2][i], *picked as u16);
        }
        assert_eq!((u.vco, u.vcc), (0, vcc));
    }
}

/// Values around the edges of both halves.
const EDGES: [u32; 14] = [
    0,
    1,
    2,
    0x7fff,
    0x8000,
    0xffff,
    0x0001_0000,
    0x0001_0001,
    0x0001_ffff,
    0x0002_0000,
    0x1234_5678,
    0x7ffe_ffff,
    0x7fff_0000,
    0x7fff_ffff,
];

#[test]
fn high_and_low_clip_limit_32_bit_values() {
    for bound in EDGES {
        for magnitude in EDGES {
            for value in [magnitude as i32, -(magnitude as i32)] {
                let mut u = VectorUnit::default();
                u.registers[0] = [(bound >> 16) as u16; 8];
                u.registers[1] = [((value as u32) >> 16) as u16; 8];
                u.registers[3] = [bound as u16; 8];
                u.registers[4] = [value as u16; 8];
                run(&mut u, VCH, 5, 1, 0, 0);
                run(&mut u, VCL, 2, 4, 3, 0);
                let limit = bound as i32;
                let expected = value.clamp(-limit, limit) as u16;
                assert_eq!(u.registers[2], [expected; 8], "{value:x} to {bound:x}");
                assert_eq!((u.vco, u.vce), (0, 0));
            }
        }
    }
}

#[test]
fn high_clip_flags() {
    // Elements: below, one above the lower bound missed by one, at the lower
    // bound, inside, at the upper bound, above, negative bound (two).
    let mut u = unit(
        [4, 4, 4, 4, 4, 4, 0xfffc, 0xfffc],
        [0xfffa, 0xfffb, 0xfffc, 0xfffe, 4, 5, 0xfffb, 1],
    );
    run(&mut u, VCH, 2, 1, 0, 0);
    assert_eq!(
        u.registers[2],
        [0xfffc, 0xfffc, 0xfffc, 0xfffe, 4, 4, 0xfffb, 4]
    );
    assert_eq!(u.vco & 0xff, 0b1000_1111, "carry: signs differ");
    assert_eq!(u.vco >> 8, 0b1110_1001, "not equal");
    assert_eq!(u.vce, 0b0000_0010);
    assert_eq!(u.vcc & 0xff, 0b1100_0111, "at or below the lower bound");
    assert_eq!(u.vcc >> 8, 0b1011_0000, "at or above the upper bound");
}

#[test]
fn single_clip_uses_the_ones_complement() {
    let mut u = unit([4; 8], [0xfffa, 0xfffb, 0xfffc, 0, 4, 5, 3, 0x8000]);
    (u.vco, u.vce) = (0xffff, 0xff);
    run(&mut u, VCR, 2, 1, 0, 0);
    assert_eq!(u.registers[2], [0xfffb, 0xfffb, 0xfffc, 0, 4, 4, 3, 0xfffb]);
    assert_eq!((u.vco, u.vce, u.vcc), (0, 0, 0x3083));
}

#[test]
fn accumulator_read_and_reserved_opcodes() {
    let mut u = unit([1; 8], [0xffff; 8]);
    u.accumulator.high = [1; 8];
    u.accumulator.middle = [2; 8];
    u.accumulator.low = [3; 8];
    for (selector, expected) in [(8, 1), (9, 2), (10, 3), (0, 0), (7, 0), (11, 0), (15, 0)] {
        run(&mut u, VSAR, 2, 1, 0, selector);
        assert_eq!(u.registers[2], [expected; 8]);
    }
    let before = u;
    for op in [55, 63] {
        run(&mut u, op, 2, 1, 0, 0);
        assert_eq!(u, before);
    }
    (u.vco, u.vcc, u.vce) = (0x1234, 0x5678, 0x9a);
    for op in [
        18, 22, 23, 24, 25, 26, 27, 28, 30, 31, 46, 47, 56, 57, 58, 59, 60, 61, 62,
    ] {
        u.registers[2] = [9; 8];
        u.accumulator.low = [9; 8];
        run(&mut u, op, 2, 1, 0, 0);
        assert_eq!((u.registers[2], u.accumulator.low), (ZERO, ZERO), "{op}");
        assert_eq!(u.accumulator.middle, [2; 8]);
        assert_eq!((u.vco, u.vcc, u.vce), (0x1234, 0x5678, 0x9a));
    }
}

#[test]
fn divide_group_moves_one_element() {
    // op_vmov_vrcp.rs, "read high" and "sets input" tests: 0xE834.
    let mut u = VectorUnit::default();
    u.registers[0] = [0xe834; 8];
    for (full, low, high_result, low_result, joined) in [
        (VRCP, VRCPL, 0xfffa, 0x9e1b, 0xfffa),
        (VRSQ, VRSQL, 0xfe5b, 0xc2ff, 0x5bc2),
    ] {
        run(&mut u, full, 1, 3, 0, 0);
        assert_eq!(u.registers[1][3], low_result);
        for high in [VRCPH, VRCPH, VRSQH] {
            run(&mut u, high, 2, 0, 0, 0);
            assert_eq!(u.registers[2][0], high_result);
        }
        // The latched half is used once.
        run(&mut u, low, 2, 0, 0, 0);
        assert_eq!(u.registers[2][0], joined);
        run(&mut u, low, 2, 0, 0, 0);
        assert_eq!(u.registers[2][0], low_result);
        // The 16-bit form ignores and empties the latch.
        run(&mut u, VRCPH, 2, 0, 0, 0);
        run(&mut u, full, 2, 0, 0, 0);
        assert_eq!(u.registers[2][0], low_result);
        run(&mut u, low, 2, 0, 0, 0);
        assert_eq!(u.registers[2][0], low_result);
    }
}

#[test]
fn move_picks_the_destination_element() {
    let mut u = unit([10, 11, 12, 13, 14, 15, 16, 17], ZERO);
    run(&mut u, VMOV, 2, 21, 0, 3);
    assert_eq!(u.registers[2], [0, 0, 0, 0, 0, 15, 0, 0]);
    assert_eq!(u.accumulator.low, [11, 11, 13, 13, 15, 15, 17, 17]);
    // The divide input is element `e & 7` of the unselected register.
    u.registers[0] = [1, 2, 0, 0, 0, 0, 0, 0];
    run(&mut u, VRCP, 2, 0, 0, 1);
    assert_eq!(u.registers[2][0], divide(Function::Reciprocal, 2) as u16);
}

#[test]
fn divide_results() {
    let cases: [(u32, u32, u32); 6] = [
        (0, 0x7fff_ffff, 0x7fff_ffff),
        (0xffff_8000, 0xffff_0000, 0xffff_0000),
        (1, 0x7fff_c000, 0x7fff_c000),
        (0xffff_ffff, 0x8000_3fff, 0x8000_3fff),
        (0xffff_e834, 0xfffa_9e1b, 0xfe5b_c2ff),
        (0xe834_e834, 0xffff_fffa, 0xfffe_5bc2),
    ];
    for (input, reciprocal, root) in cases {
        assert_eq!(divide(Function::Reciprocal, input), reciprocal, "{input:x}");
        assert_eq!(divide(Function::InverseRoot, input), root, "{input:x}");
    }
}

#[test]
fn control_registers() {
    // op_cfc2_ctc2.rs
    let mut u = VectorUnit::default();
    u.write_control(0, 0x1_8678);
    u.write_control(1, 0x8321);
    u.write_control(3, 0x184);
    for index in 0..32 {
        let expected = match index & 3 {
            0 => 0xffff_8678,
            1 => 0xffff_8321,
            _ => 0x84,
        };
        assert_eq!(u.read_control(index), expected);
    }
}
