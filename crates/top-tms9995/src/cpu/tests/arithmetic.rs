// SPDX-License-Identifier: MPL-2.0
//! TI table 7 and §§4.5.1–4.5.5, 4.5.9–4.5.10.

use super::{CODE, Rig, WORK};
use crate::{AGT, CARRY, EQ, LGT, OV, Op, PARITY, Width, X, alu};

#[test]
fn every_byte_add_and_subtract_has_independent_unsigned_and_signed_flags() {
    for op in [Op::Ab, Op::Sb] {
        for left in 0..=u8::MAX {
            for right in 0..=u8::MAX {
                let mut st = 0xffff;
                let result =
                    alu::binary(&mut st, op, Width::Byte, u16::from(right), u16::from(left));
                let a = i8::from_ne_bytes([left]);
                let b = i8::from_ne_bytes([right]);
                let (byte, carry, overflow) = if op == Op::Ab {
                    let (byte, carry) = left.overflowing_add(right);
                    (byte, carry, a.checked_add(b).is_none())
                } else {
                    (
                        left.wrapping_sub(right),
                        left >= right,
                        a.checked_sub(b).is_none(),
                    )
                };
                assert_eq!(result, Some(u16::from(byte)));
                assert_eq!(st & CARRY != 0, carry);
                assert_eq!(st & OV != 0, overflow);
                assert_eq!(st & LGT != 0, byte != 0);
                assert_eq!(st & AGT != 0, (1..=127).contains(&byte));
                assert_eq!(st & EQ != 0, byte == 0);
                assert_eq!(st & PARITY != 0, byte.count_ones() % 2 == 1);
                assert_eq!(st & 0x03ff, 0x03ff);
            }
        }
    }
}

#[test]
fn word_add_subtract_and_immediates_preserve_unaffected_bits() {
    let mut r = Rig::at(
        WORK,
        CODE,
        PARITY | X,
        &[
            0x0202, 0x7fff, 0x0222, 1, 0x0242, 0x00ff, 0x0262, 0x0001, 0x0282, 0xffff, 0x6081,
            0xa081,
        ],
    );
    r.set(1, 2);
    r.instruction(0x0202);
    assert_eq!(r.reg(2), 0x7fff);
    assert_eq!(r.cpu.registers().st, LGT | AGT | PARITY | X);
    r.instruction(0x0222);
    assert_eq!(r.reg(2), 0x8000);
    assert_eq!(r.cpu.registers().st, LGT | OV | PARITY | X);
    r.instruction(0x0242);
    assert_eq!(r.cpu.registers().st, EQ | OV | PARITY | X);
    r.instruction(0x0262);
    assert_eq!(r.reg(2), 1);
    r.instruction(0x0282);
    assert_eq!(r.cpu.registers().st, AGT | OV | PARITY | X);
    r.instruction(0x6081);
    assert_eq!(r.reg(2), 0xffff);
    assert_eq!(r.cpu.registers().st, LGT | PARITY | X);
    r.instruction(0xa081);
    assert_eq!(r.reg(2), 1);
    assert_eq!(r.cpu.registers().st, LGT | AGT | CARRY | PARITY | X);
}

#[test]
fn word_and_byte_logic_and_compare_are_directional() {
    for (opcode, result, flags) in [
        (0x4081, 0x0102, LGT | AGT),
        (0x5081, 0x0103, LGT | AGT | PARITY),
        (0x6081, 0x0102, LGT | AGT | CARRY),
        (0x7081, 0x0103, LGT | AGT | CARRY | PARITY),
        (0x8081, 0x8103, 0),
        (0x9081, 0x8103, PARITY),
        (0xa081, 0x0104, LGT | AGT | CARRY | OV),
        (0xb081, 0x0103, LGT | AGT | CARRY | OV | PARITY),
        (0xc081, 0x8001, LGT),
        (0xd081, 0x8003, LGT | PARITY),
        (0xe081, 0x8103, LGT),
        (0xf081, 0x8103, LGT),
        (0x2881, 0x0102, LGT | AGT),
    ] {
        let mut r = Rig::new(&[opcode]);
        r.set(1, 0x8001);
        r.set(2, 0x8103);
        r.instruction(opcode);
        assert_eq!(r.reg(2), result, "{opcode:04x}");
        assert_eq!(r.cpu.registers().st, flags, "{opcode:04x}");
    }
}

#[test]
fn compare_signed_unsigned_and_source_parity_without_writeback() {
    let mut r = Rig::new(&[0x8081, 0x9081, 0x2081, 0x2481]);
    r.set(1, 0x8000);
    r.set(2, 0x0301);
    r.instruction(0x8081);
    assert_eq!(r.cpu.registers().st, LGT);
    r.instruction(0x9081);
    assert_eq!(r.cpu.registers().st, LGT | PARITY);
    r.instruction(0x2081);
    assert_eq!(r.cpu.registers().st, LGT | PARITY);
    r.instruction(0x2481);
    assert_eq!(r.cpu.registers().st, LGT | EQ | PARITY);
    assert_eq!(r.reg(2), 0x0301);
    for (opcode, equal) in [(0x2081, true), (0x2481, false)] {
        let mut r = Rig::new(&[opcode]);
        r.set(1, 0x0300);
        r.set(2, 0x0301);
        r.instruction(opcode);
        assert_eq!(r.cpu.registers().st & EQ != 0, equal);
    }
}

#[test]
fn single_operand_edges_include_absolute_input_flags_and_negate_zero() {
    for (opcode, input, result, flags) in [
        (0x04c1, 0x1234, 0, 0),
        (0x0701, 0x1234, 0xffff, 0),
        (0x0501, 0, 0, EQ | CARRY),
        (0x0501, 0x8000, 0x8000, LGT | OV),
        (0x0541, 0xffff, 0, EQ),
        (0x0581, 0x7fff, 0x8000, LGT | OV),
        (0x05c1, 0xfffe, 0, EQ | CARRY),
        (0x0601, 0x8000, 0x7fff, LGT | AGT | CARRY | OV),
        (0x0641, 1, 0xffff, LGT),
        (0x06c1, 0xfa01, 0x01fa, 0),
        (0x0741, 0xfffd, 3, LGT),
        (0x0741, 0x8000, 0x8000, LGT | OV),
        (0x0741, 0, 0, EQ),
    ] {
        let mut r = Rig::at(WORK, WORK + 0x40, X | PARITY, &[opcode]);
        r.set(1, input);
        assert_eq!(r.instruction(opcode), if opcode == 0x06c1 { 13 } else { 3 });
        assert_eq!(r.reg(1), result, "{opcode:04x}");
        assert_eq!(r.cpu.registers().st, flags | X | PARITY, "{opcode:04x}");
    }
}

#[test]
fn shifts_keep_last_carry_and_any_left_sign_change() {
    for (opcode, count, input, result, flags, clocks) in [
        (0x0811, 0, 0x8001, 0xc000, LGT | CARRY, 6),
        (0x0911, 0, 0x8001, 0x4000, LGT | AGT | CARRY, 6),
        (0x0a21, 0, 0x4000, 0, EQ | OV | CARRY, 7),
        (0x0b11, 0, 1, 0x8000, LGT | CARRY, 6),
        (0x0b01, 0x10, 0x8001, 0x8001, LGT | CARRY, 23),
        (0x0901, 0x13, 0x000c, 1, LGT | AGT | CARRY, 10),
    ] {
        let mut r = Rig::at(WORK, WORK + 0x40, 0, &[opcode]);
        r.set(0, count);
        r.set(1, input);
        assert_eq!(r.instruction(opcode), clocks);
        assert_eq!(r.reg(1), result);
        assert_eq!(r.cpu.registers().st, flags);
    }
}

#[test]
fn multiply_pair_after_r15_and_signed_full_width_flags() {
    let mut r = Rig::at(WORK, CODE, EQ, &[0x3bc2]);
    r.set(0, 0xcafe);
    r.set(2, 0xffff);
    r.set(15, 0xffff);
    r.instruction(0x3bc2);
    assert_eq!((r.reg(15), r.word(WORK + 32)), (0xfffe, 1));
    assert_eq!(r.reg(0), 0xcafe);
    assert_eq!(r.cpu.registers().st, EQ);

    for (a, b, result, flags) in [
        (0xfffe, 3, (0xffff, 0xfffa), LGT),
        (0x0100, 0x0100, (1, 0), LGT | AGT),
        (0x8000, 0x8000, (0x4000, 0), LGT | AGT),
        (0, 0x8000, (0, 0), EQ),
    ] {
        let mut r = Rig::at(WORK, WORK + 0x40, OV, &[0x01c2]);
        r.set(0, a);
        r.set(2, b);
        assert_eq!(r.instruction(0x01c2), 25);
        assert_eq!((r.reg(0), r.reg(1)), result);
        assert_eq!(r.cpu.registers().st, flags | OV);
    }
}

#[test]
fn unsigned_divide_overflow_keeps_both_words() {
    for (divisor, result, flags, clocks) in [
        (2, (0x8001, 1), 0, 28),
        (1, (1, 3), OV, 6),
        (0, (1, 3), OV, 6),
    ] {
        let mut r = Rig::at(WORK, WORK + 0x40, OV | EQ, &[0x3cc2]);
        r.set(2, divisor);
        r.set(3, 1);
        r.set(4, 3);
        assert_eq!(r.instruction(0x3cc2), clocks);
        assert_eq!((r.reg(3), r.reg(4)), result);
        assert_eq!(r.cpu.registers().st, flags | EQ);
    }
}

#[test]
fn signed_divide_remainder_sign_minimum_quotient_and_host_overflow() {
    for (high, low, divisor, result, flags) in [
        (0xffff, 0xfff9, 3, (0xfffe, 0xffff), LGT),
        (0, 7, 0xfffd, (0xfffe, 1), LGT),
        (0xffff, 0x8000, 1, (0x8000, 0), LGT),
        (0, 2, 3, (0, 2), EQ),
        (0, 0x8000, 1, (0, 0x8000), OV),
        (0x8000, 0, 0xffff, (0x8000, 0), OV),
        (0, 123, 0, (0, 123), OV),
    ] {
        let mut r = Rig::at(WORK, WORK + 0x40, CARRY, &[0x0182]);
        r.set(0, high);
        r.set(1, low);
        r.set(2, divisor);
        assert_eq!(r.instruction(0x0182), if flags == OV { 10 } else { 33 });
        assert_eq!((r.reg(0), r.reg(1)), result);
        assert_eq!(r.cpu.registers().st, flags | CARRY);
    }
}
