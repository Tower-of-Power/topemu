// SPDX-License-Identifier: MPL-2.0

use super::super::bench::{Bench, DATA as DS, START};
use super::*;
use crate::execute::Step;
use crate::regs::Seg;

const WIDTHS: [Width; 3] = [Width::Byte, Width::Word, Width::Dword];
const UPPER: u32 = 0xa5a5_0000;
const OTHER: u32 = 0x5a5a_ba00;
const FLAGS: u32 = 2 | ARITHMETIC;
const ARITHMETIC: u32 = OF | SF | ZF | AF | PF | CF;

fn with_width(width: Width, code: &[u8]) -> Bench {
    if width == Width::Dword {
        let mut bytes = [0; 15];
        bytes[0] = 0x66;
        bytes[1..=code.len()].copy_from_slice(code);
        Bench::new(&bytes[..=code.len()])
    } else {
        Bench::new(code)
    }
}

fn implicit(width: Width, field: u8, pair: u64, operand: u32, memory: bool) -> Bench {
    let opcode = if width == Width::Byte { 0xf6 } else { 0xf7 };
    let mut bench = if memory {
        with_width(width, &[opcode, field << 3 | 6, 0x00, 0x03])
    } else {
        with_width(width, &[opcode, 0xc1 | field << 3])
    };
    if memory {
        bench.poke(DS, 0x300, operand, width);
    } else {
        bench.r.gpr[gpr::ECX] = operand | !width.mask();
    }
    bench.r.gpr[gpr::EAX] = if width == Width::Byte {
        UPPER | u32::from(pair as u16)
    } else {
        (UPPER & !width.mask()) | (pair as u32 & width.mask())
    };
    bench.r.gpr[gpr::EDX] = if width == Width::Byte {
        OTHER
    } else {
        (OTHER & !width.mask()) | ((pair >> width.bits()) as u32 & width.mask())
    };
    bench.r.eflags = FLAGS;
    bench
}

fn assert_pair(bench: &Bench, width: Width, expected: u64) {
    let (acc, data) = if width == Width::Byte {
        (UPPER | u32::from(expected as u16), OTHER)
    } else {
        (
            (UPPER & !width.mask()) | (expected as u32 & width.mask()),
            (OTHER & !width.mask()) | ((expected >> width.bits()) as u32 & width.mask()),
        )
    };
    assert_eq!((bench.r.gpr[gpr::EAX], bench.r.gpr[gpr::EDX]), (acc, data));
}

/// Run a division that must fault. Only the flags can change.
fn divide_error(bench: &mut Bench) {
    let mut before = bench.r;
    let fault = Fault::new(Exception::Divide);
    assert_eq!(bench.step(), Step::Fault(fault));
    assert_eq!(bench.r.eflags & !ARITHMETIC, before.eflags & !ARITHMETIC);
    before.eflags = bench.r.eflags;
    assert_eq!(bench.r, before);
}

/// The steps of rule 6, one at a time.
fn stepped_product_flags(left: i64, right: i64, width: Width) -> u32 {
    let (negative, size) = (right < 0, right.unsigned_abs());
    let (mut upper, mut lowest) = (0_i64, None);
    let mut step = 0;
    loop {
        let set = size >> step & 1 != 0;
        if set && lowest.is_none() {
            lowest = Some(step);
        }
        let operation = if negative { sub } else { add };
        let [a, b] = [upper, left].map(|value| value as u32 & width.mask());
        let flags = operation(0, a, b, false, width).flags;
        if set {
            upper += if negative { -left } else { left };
        }
        upper >>= 1;
        step += 1;
        let least = match (negative, lowest) {
            (false, _) => 3,
            (true, Some(lowest)) => lowest + 4,
            (true, None) => u32::MAX,
        };
        if step == width.bits() || size >> step == 0 && step >= least {
            return flags & PRODUCT;
        }
    }
}

#[test]
fn product_flags_are_those_of_the_last_step() {
    for left in 0..=0xff {
        for right in 0..=0xff {
            let width = Width::Byte;
            for (left, right) in [
                (i64::from(left), i64::from(right)),
                (signed(width, left), signed(width, right)),
            ] {
                assert_eq!(
                    product_flags(2, left, right, width),
                    2 | stepped_product_flags(left, right, width),
                    "{left} * {right}"
                );
            }
        }
    }
    let edges = [
        0,
        1,
        0x10,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_fff0,
        0xffff_ffff,
    ];
    for left in edges {
        for right in edges {
            let width = Width::Dword;
            for (left, right) in [
                (i64::from(left), i64::from(right)),
                (signed(width, left), signed(width, right)),
            ] {
                assert_eq!(
                    product_flags(2, left, right, width),
                    2 | stepped_product_flags(left, right, width),
                    "{left} * {right}"
                );
            }
        }
    }
}

#[test]
fn the_multiplier_of_each_form() {
    // 40h * 1 ends in 10h + 40h, 1 * 40h in 0 + 1.
    let (small, large) = (0, PF);
    for (field, left, right, flags) in [(4, 0x40, 1, large), (4, 1, 0x40, small)] {
        let mut bench = implicit(Width::Byte, field, left, right, false);
        bench.done();
        assert_eq!(bench.r.eflags & PRODUCT, flags);
    }
    // IMUL AX,CX and IMUL AX,CX,1
    for (code, ax, cx, flags) in [
        (&[0x0f, 0xaf, 0xc1][..], 0x40, 1, large),
        (&[0x0f, 0xaf, 0xc1], 1, 0x40, small),
        (&[0x6b, 0xc1, 0x01], 0, 0x40, large),
        (&[0x69, 0xc1, 0x40, 0x00], 0, 1, small),
    ] {
        let mut bench = Bench::new(code);
        bench.r.gpr[gpr::EAX] = ax;
        bench.r.gpr[gpr::ECX] = cx;
        bench.r.eflags = FLAGS;
        bench.done();
        assert_eq!(bench.r.eflags & PRODUCT, flags);
    }
}

#[test]
fn division_flags_are_those_of_a_subtraction() {
    for (field, dividend, divisor, faults, flags) in [
        // DIV: 1 - 2, and 3 - 2 for an odd quotient.
        (6, 5, 2, false, SF | AF | PF | CF),
        (6, 7, 2, false, 0),
        // Overflow: 1 - 1 = 0 is left of the upper half, then 0 - 1.
        (6, 0x0100, 1, true, SF | AF | PF | CF),
        // Zero: the dividend without its last bit.
        (6, 0x0001, 0, true, ZF | PF),
        // IDIV: 1 - 2, 1 + -2, -1 + 2, -1 - -2.
        (7, 5, 2, false, SF | AF | PF | CF),
        (7, 5, 0xfe, false, SF | PF),
        (7, 0xfffb, 2, false, AF | CF),
        (7, 0xfffb, 0xfe, false, 0),
        // No remainder: -2 + 2 and -2 - -2.
        (7, 0xfffc, 2, false, ZF | AF | PF | CF),
        (7, 0xfffc, 0xfe, false, ZF | PF),
        (7, 0x0100, 2, true, SF | AF | CF),
        (7, 0x0001, 0, true, 0),
        // 2 - 1: the division in eight bits ends in 2, not in 0.
        (7, 0x0101, 1, true, 0),
    ] {
        let mut bench = implicit(Width::Byte, field, dividend, divisor, false);
        if faults {
            divide_error(&mut bench);
        } else {
            bench.done();
        }
        let actual = bench.r.eflags & ARITHMETIC;
        assert_eq!(
            actual, flags,
            "/{field} {dividend:x} {divisor:x}: {actual:x}"
        );
    }
    // The last partial remainder of the DIV is 1_0000_0000h: 0 - FFFFFFFFh. The
    // IDIV ends in -1 - -1.
    for (field, dividend, divisor, faults, flags) in [
        (6, 0x2_ffff_fffe, u32::MAX, false, AF | CF),
        (7, 1 << 63, u32::MAX, true, ZF | PF),
    ] {
        let mut bench = implicit(Width::Dword, field, dividend, divisor, false);
        if faults {
            divide_error(&mut bench);
        } else {
            bench.done();
        }
        assert_eq!(bench.r.eflags & ARITHMETIC, flags, "/{field}");
    }
    // AAM by zero
    let mut bench = Bench::new(&[0xd4, 0]);
    bench.r.gpr[gpr::EAX] = 0xff07;
    divide_error(&mut bench);
    assert_eq!(bench.r.eflags & ARITHMETIC, PF);
}

#[test]
fn mul_and_implicit_imul_at_carry_boundaries() {
    for width in WIDTHS {
        let max = u64::from(width.mask());
        let sign = u64::from(width.sign());
        for memory in [false, true] {
            for (field, left, right, expected, overflow) in [
                (4, max, 1, max, false),
                (4, sign, 2, 2 * sign, true),
                (5, sign - 1, 1, sign - 1, false),
                (5, sign / 2, 2, sign, true),
                (5, sign, 1, 0u64.wrapping_sub(sign), false),
                (5, 1, width.mask(), u64::MAX, false),
                (5, sign, width.mask(), sign, true),
                (5, sign + 1, 2, 2u64.wrapping_sub(2 * sign), true),
            ] {
                let mut bench = implicit(width, field, left, right, memory);
                if overflow {
                    bench.r.eflags &= !(CF | OF);
                }
                bench.done();
                assert_pair(&bench, width, expected);
                assert_eq!(
                    bench.r.eflags & !PRODUCT,
                    2 | if overflow { CF | OF } else { 0 }
                );
                let length = if memory { 4 } else { 2 } + u32::from(width == Width::Dword);
                assert_eq!(bench.r.eip, START + length);
            }
        }
    }
}

fn explicit_code(
    width: Width,
    opcode: u8,
    memory: bool,
    right: u32,
    offset: u32,
) -> ([u8; 12], usize) {
    let mut code = [0; 12];
    let mut len = 0;
    for (include, byte) in [
        (memory, 0x67),
        (width == Width::Dword, 0x66),
        (opcode == 0xaf, 0x0f),
        (true, opcode),
        (true, if memory { 0x05 } else { 0xc1 }),
    ] {
        if include {
            code[len] = byte;
            len += 1;
        }
    }
    if memory {
        code[len..len + 4].copy_from_slice(&offset.to_le_bytes());
        len += 4;
    }
    let bytes = match opcode {
        0x69 => width.bytes() as usize,
        0x6b => 1,
        _ => 0,
    };
    code[len..len + bytes].copy_from_slice(&right.to_le_bytes()[..bytes]);
    (code, len + bytes)
}

#[test]
fn explicit_imul_at_signed_boundaries() {
    for width in [Width::Word, Width::Dword] {
        let sign = width.sign();
        for opcode in [0xaf, 0x69, 0x6b] {
            for memory in [false, true] {
                for (left, right, expected, overflow) in [
                    (sign - 1, 1, sign - 1, false),
                    (sign / 2, 2, sign, true),
                    (sign, 1, sign, false),
                    (sign, u32::MAX, sign, true),
                    (sign + sign / 2 - 1, 2, sign - 2, true),
                    (1, u32::MAX, width.mask(), false),
                ] {
                    let (code, len) = explicit_code(width, opcode, memory, right, 0x300);
                    let mut bench = Bench::new(&code[..len]);
                    let upper = UPPER & !width.mask();
                    bench.r.gpr[gpr::EAX] = upper
                        | if opcode == 0xaf {
                            right & width.mask()
                        } else {
                            0x1234
                        };
                    bench.r.gpr[gpr::ECX] = left | !width.mask();
                    bench.r.gpr[gpr::EDX] = OTHER;
                    bench.r.eflags = if overflow { FLAGS & !(CF | OF) } else { FLAGS };
                    bench.poke(DS, 0x300, left, width);
                    bench.done();
                    assert_eq!(bench.r.gpr[gpr::EAX], upper | expected);
                    assert_eq!(bench.r.gpr[gpr::ECX], left | !width.mask());
                    assert_eq!(bench.r.gpr[gpr::EDX], OTHER);
                    assert_eq!(
                        bench.r.eflags & (CF | OF),
                        if overflow { CF | OF } else { 0 }
                    );
                    assert_eq!(bench.r.eip, START + len as u32);
                }
            }
        }
    }
}

#[test]
fn div_at_unsigned_boundaries() {
    for width in WIDTHS {
        let max = u64::from(width.mask());
        let sign = u64::from(width.sign());
        for memory in [false, true] {
            for (dividend, divisor, expected) in [
                (0, 3, Some(0)),
                (3 * max + 2, 3, Some(max | (2 << width.bits()))),
                (sign * 2, width.sign(), Some(2)),
                (
                    sign * max + sign - 1,
                    width.sign(),
                    Some(max | ((sign - 1) << width.bits())),
                ),
                (3 * (max + 1), 3, None),
                (1, 0, None),
            ] {
                let mut bench = implicit(width, 6, dividend, divisor, memory);
                if let Some(pair) = expected {
                    bench.done();
                    assert_pair(&bench, width, pair);
                } else {
                    divide_error(&mut bench);
                }
            }
        }
    }
}

#[test]
fn idiv_at_signed_boundaries_and_with_signed_remainders() {
    for width in WIDTHS {
        let sign = i64::from(width.sign());
        let mask = u64::from(width.mask());
        for memory in [false, true] {
            for (dividend, divisor, expected) in [
                (2 * sign - 1, 2, Some((sign - 1, 1))),
                (2 * sign, 2, None),
                (-2 * sign - 1, 2, Some((-sign, -1))),
                (-2 * sign - 2, 2, None),
                (-7, -3, Some((2, -1))),
                (7, -3, Some((-2, 1))),
                (i64::MIN >> (64 - 2 * width.bits()), -1, None),
                (1, 0, None),
            ] {
                let operand = divisor as u32 & width.mask();
                let mut bench = implicit(width, 7, dividend as u64, operand, memory);
                if let Some((quotient, remainder)) = expected {
                    bench.done();
                    assert_pair(
                        &bench,
                        width,
                        ((remainder as u64 & mask) << width.bits()) | (quotient as u64 & mask),
                    );
                } else {
                    divide_error(&mut bench);
                }
            }
        }
    }
}

#[test]
fn multiply_and_divide_segment_faults_precede_writeback() {
    for width in WIDTHS {
        for field in 4..=7 {
            let code = if width == Width::Byte {
                [0x67, 0xf6, field << 3 | 5, 0, 0, 1, 0]
            } else {
                [0x36, 0xf7, field << 3 | 6, 0xff, 0xff, 0, 0]
            };
            let mut bench = with_width(width, &code);
            bench.r.gpr[gpr::EAX] = UPPER | 0x1234;
            bench.r.gpr[gpr::EDX] = OTHER;
            bench.r.eflags = FLAGS;
            let exception = if width == Width::Byte {
                Exception::GeneralProtection
            } else {
                Exception::Stack
            };
            bench.faults(exception);
            assert_eq!(bench.ram.accesses, 0);
        }
    }
    for width in [Width::Word, Width::Dword] {
        for opcode in [0xaf, 0x69, 0x6b] {
            let (code, len) = explicit_code(width, opcode, true, 0, 0xffff);
            let mut bench = Bench::new(&code[..len]);
            bench.r.gpr[gpr::EAX] = UPPER | 0x1234;
            bench.r.eflags = FLAGS;
            bench.faults(Exception::GeneralProtection);
            assert_eq!(bench.ram.accesses, 0);
        }
    }
}

#[test]
fn memory_operands_need_no_writable_segment() {
    for width in WIDTHS {
        for field in 4..=7 {
            let mut bench = implicit(width, field, 6, 3, true);
            bench.r.seg[Seg::Ds as usize].access &= !2;
            bench.done();
            assert_pair(&bench, width, if field < 6 { 18 } else { 2 });
        }
    }
    for width in [Width::Word, Width::Dword] {
        for opcode in [0xaf, 0x69, 0x6b] {
            let (code, len) = explicit_code(width, opcode, true, 3, 0x300);
            let mut bench = Bench::new(&code[..len]);
            bench.r.seg[Seg::Ds as usize].access &= !2;
            bench.r.gpr[gpr::EAX] = 3;
            bench.poke(DS, 0x300, 6, width);
            bench.done();
            assert_eq!(bench.r.gpr[gpr::EAX], 18);
        }
    }
}

fn packed(decimal: i16) -> i16 {
    (decimal / 10) * 16 + decimal % 10
}

fn result_flags(al: u8) -> u32 {
    (if al == 0 { ZF } else { 0 })
        | (if al >= 0x80 { SF } else { 0 })
        | (if al.count_ones() % 2 == 0 { PF } else { 0 })
}

// Index the valid flag inputs by their binary AL, CF and AF, then derive
// the expected digits and carries using the original decimal operands.
fn decimal_cases(subtract: bool, ascii: bool) -> [Option<(u8, bool, bool)>; 1024] {
    let mut cases = [None; 1024];
    let modulus = if ascii { 10 } else { 100 };
    for left in 0..modulus {
        for right in 0..modulus {
            let digit = if subtract {
                left % 10 - right % 10
            } else {
                left % 10 + right % 10
            };
            let decimal = if subtract { left - right } else { left + right };
            let raw = if subtract {
                packed(left) - packed(right)
            } else {
                packed(left) + packed(right)
            };
            let cf = !(0..256).contains(&raw);
            let af = !(0..16).contains(&digit);
            let index = usize::from(raw as u8) * 4 + usize::from(cf) * 2 + usize::from(af);
            let expected = (
                packed(decimal.rem_euclid(modulus)) as u8,
                !(0..modulus).contains(&decimal),
                !(0..10).contains(&digit),
            );
            if let Some(previous) = cases[index] {
                assert_eq!(previous, expected);
            }
            cases[index] = Some(expected);
        }
    }
    cases
}

fn listing(
    al: u8,
    incoming: (bool, bool),
    subtract: bool,
    ascii: bool,
    later: bool,
) -> (u8, bool, bool) {
    let (cf, af) = incoming;
    let mut value = i16::from(al);
    let adjustment = if subtract { -6 } else { 6 };
    let adjust = value % 16 >= 10 || af;
    if adjust {
        value = (value + adjustment).rem_euclid(256);
    }
    if ascii {
        return ((value % 16) as u8, adjust, adjust);
    }
    let (compare, threshold) = if later {
        (i16::from(al), 0x99)
    } else {
        (value, 0x9f)
    };
    if compare > threshold || cf {
        return ((value + 16 * adjustment) as u8, true, adjust);
    }
    (value as u8, later && subtract && adjust && al < 6, adjust)
}

fn check_adjust(opcode: u8, subtract: bool, ascii: bool) {
    let cases = decimal_cases(subtract, ascii);
    let mut bench = Bench::new(&[opcode]);
    for al in 0..=u8::MAX {
        for cf in [false, true] {
            for af in [false, true] {
                let index = usize::from(al) * 4 + usize::from(cf) * 2 + usize::from(af);
                let (low, carry, auxiliary) =
                    cases[index].unwrap_or_else(|| listing(al, (cf, af), subtract, ascii, true));
                let base_flags = FLAGS & !(CF | AF);
                let high: u8 = if al & 1 == 0 { 0xff } else { 0 };
                bench.r.eip = START;
                bench.r.gpr[gpr::EAX] = UPPER | (u32::from(high) << 8) | u32::from(al);
                bench.r.eflags = base_flags | (u32::from(cf) * CF) | (u32::from(af) * AF);
                bench.done();
                // The correction of AL, before AAA and AAS clear its high nibble.
                let change = match (ascii, subtract) {
                    (true, _) => 6 * u8::from(carry),
                    (false, true) => al.wrapping_sub(low),
                    (false, false) => low.wrapping_sub(al),
                };
                let sign = if subtract { -1 } else { 1 };
                let whole = i16::from(al) + sign * i16::from(change);
                let signed = i16::from(al.cast_signed()) + sign * i16::from(change.cast_signed());
                // What leaves AL reaches AH too.
                let high = if ascii && carry {
                    let units = sign + whole.div_euclid(256);
                    high.wrapping_add(units as u8)
                } else {
                    high
                };
                assert_eq!(
                    bench.r.gpr[gpr::EAX],
                    UPPER | (u32::from(high) << 8) | u32::from(low)
                );
                let overflow = i8::try_from(signed).is_err();
                let flags = (base_flags & !(OF | SF | ZF | PF))
                    | (u32::from(overflow) * OF)
                    | result_flags(whole as u8);
                assert_eq!(
                    bench.r.eflags,
                    flags | (u32::from(carry) * CF) | (u32::from(auxiliary) * AF)
                );
                assert_eq!(bench.r.eip, START + 1);
            }
        }
    }
}

#[test]
fn packed_decimal_adjust_exhaustive() {
    check_adjust(0x27, false, false);
    check_adjust(0x2f, true, false);
}

#[test]
fn ascii_digit_adjust_exhaustive() {
    check_adjust(0x37, false, true);
    check_adjust(0x3f, true, true);
}

#[test]
fn packed_decimal_manual_differences_exhaustive() {
    for subtract in [false, true] {
        for al in 0..=u8::MAX {
            for cf in [false, true] {
                for af in [false, true] {
                    let old = listing(al, (cf, af), subtract, false, false);
                    let later = listing(al, (cf, af), subtract, false, true);
                    let differs = !cf
                        && if subtract {
                            (0x9a..=0x9f).contains(&al)
                                || af && (al <= 5 || (0xa0..=0xa5).contains(&al))
                        } else {
                            al >= 0xfa
                        };
                    assert_eq!(old != later, differs, "AL={al:02x} CF={cf} AF={af}");
                }
            }
        }
    }
}

#[test]
fn signed_divide_misses_an_overflow_that_ends_in_the_signed_minimum() {
    // 741Eh / -68h is -11Eh.
    let mut b = Bench::new(&[0xf6, 0xf9]); // IDIV CL
    b.r.gpr[gpr::EAX] = UPPER | 0x741e;
    b.r.gpr[gpr::ECX] = 0x98;
    b.done();
    assert_eq!(b.r.gpr[gpr::EAX], UPPER | 0x1e80);

    let mut b = Bench::new(&[0xf6, 0xf9]);
    b.r.gpr[gpr::EAX] = UPPER | 0x8000;
    b.r.gpr[gpr::ECX] = 1;
    divide_error(&mut b);
}

#[test]
fn aam_and_aad_across_radices() {
    for base in [0, 10, 16] {
        let mut aam = Bench::new(&[0xd4, base]);
        let mut aad = Bench::new(&[0xd5, base]);
        for al in 0..=u8::MAX {
            aam.r.eip = START;
            aam.r.gpr[gpr::EAX] = UPPER | 0x9900 | u32::from(al);
            aam.r.eflags = FLAGS;
            if let Some(high) = al.checked_div(base) {
                let low = al - high * base;
                aam.done();
                assert_eq!(
                    aam.r.gpr[gpr::EAX],
                    UPPER | (u32::from(high) << 8) | u32::from(low)
                );
                assert_eq!(aam.r.eflags, (FLAGS & !ARITHMETIC) | result_flags(low));
                assert_eq!(aam.r.eip, START + 2);
            } else {
                divide_error(&mut aam);
            }
            for ah in [0u8, 1, 9, 15, 127, 255] {
                aad.r.eip = START;
                aad.r.gpr[gpr::EAX] = UPPER | (u32::from(ah) << 8) | u32::from(al);
                aad.r.eflags = FLAGS;
                let product = ah.wrapping_mul(base);
                let (result, carry) = al.overflowing_add(product);
                let (_, overflow) = al.cast_signed().overflowing_add(product.cast_signed());
                let auxiliary = al % 16 + product % 16 > 15;
                aad.done();
                assert_eq!(aad.r.gpr[gpr::EAX], UPPER | u32::from(result));
                assert_eq!(
                    aad.r.eflags,
                    (FLAGS & !ARITHMETIC)
                        | result_flags(result)
                        | (u32::from(carry) * CF)
                        | (u32::from(overflow) * OF)
                        | (u32::from(auxiliary) * AF)
                );
                assert_eq!(aad.r.eip, START + 2);
            }
        }
    }
}
