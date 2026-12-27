// SPDX-License-Identifier: MPL-2.0
use crate::decode::{Decoded, Op, quick, signed};

const Z: u8 = 1;
const C: u8 = 2;
const N: u8 = 4;
pub(crate) const ZN: u8 = Z | N;

#[derive(Clone, Copy)]
pub(crate) struct Alu {
    pub value: u32,
    pub mask: u8,
    pub flags: u8,
    pub write: bool,
}

pub(crate) fn zn(value: u32) -> u8 {
    u8::from(value == 0) | (u8::from(value >> 31 != 0) * N)
}

fn result(value: u32, mask: u8, carry: bool, write: bool) -> Alu {
    Alu {
        value,
        mask,
        flags: (zn(value) | (u8::from(carry) * C)) & mask,
        write,
    }
}

fn add(d: u32, s: u32, carry: bool, keep: u32, flags: bool) -> Alu {
    let (partial, c1) = d.overflowing_add(s);
    let (sum, c2) = partial.overflowing_add(u32::from(carry));
    result(
        (sum & !keep) | (d & keep),
        if flags { ZN | C } else { 0 },
        c1 || c2,
        true,
    )
}

fn sub(d: u32, s: u32, carry: bool, keep: u32, mask: u8, write: bool) -> Alu {
    let (partial, c1) = d.overflowing_sub(s);
    let (diff, c2) = partial.overflowing_sub(u32::from(carry));
    result((diff & !keep) | (d & keep), mask, c1 || c2, write)
}

#[expect(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "reinterpret the signed shift operand and its result"
)]
fn shift(d: u32, count: i32, arithmetic: bool) -> Alu {
    let (value, carry) = if count < 0 {
        (
            d.checked_shl(count.unsigned_abs()).unwrap_or(0),
            d >> 31 != 0,
        )
    } else if arithmetic {
        (
            ((d as i32) >> count.unsigned_abs().min(31)) as u32,
            d & 1 != 0,
        )
    } else {
        (d.checked_shr(count.unsigned_abs()).unwrap_or(0), d & 1 != 0)
    };
    result(value, ZN | C, carry, true)
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "multiply the signed low halfwords"
)]
pub(crate) fn product(s: u32, d: u32) -> i32 {
    i32::from(s as i16) * i32::from(d as i16)
}

pub(crate) fn condition(cc: u8, flags: u32) -> bool {
    let zero = flags & u32::from(Z) != 0;
    let other = flags & u32::from(if cc & 16 == 0 { C } else { N }) != 0;
    cc & (if zero { 1 } else { 2 } | if other { 4 } else { 8 }) == 0
}

pub(crate) fn execute(
    inst: Decoded,
    s: u32,
    d: u32,
    flags: u32,
    modulo: u32,
    acc: i64,
) -> Option<Alu> {
    execute_op(inst.op, inst.a, s, d, flags, modulo, acc)
}

#[expect(
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "the ISA reinterprets words as signed operands and results"
)]
pub(crate) fn execute_op(
    op: Op,
    a: u8,
    s: u32,
    d: u32,
    flags: u32,
    modulo: u32,
    acc: i64,
) -> Option<Alu> {
    let carried = flags & u32::from(C) != 0;
    let q = quick(a);
    let value = match op {
        Op::Add => return Some(add(d, s, false, 0, true)),
        Op::Addc => return Some(add(d, s, carried, 0, true)),
        Op::Addq => return Some(add(d, q, false, 0, true)),
        Op::Addqt => return Some(add(d, q, false, 0, false)),
        Op::Addqmod => return Some(add(d, q, false, modulo, true)),
        Op::Sub => return Some(sub(d, s, false, 0, ZN | C, true)),
        Op::Subc => return Some(sub(d, s, carried, 0, ZN | C, true)),
        Op::Subq => return Some(sub(d, q, false, 0, ZN | C, true)),
        Op::Subqt => return Some(sub(d, q, false, 0, 0, true)),
        Op::Subqmod => return Some(sub(d, q, false, modulo, ZN | C, true)),
        Op::Neg => return Some(sub(0, d, false, 0, ZN | C, true)),
        Op::Cmp => return Some(sub(d, s, false, 0, ZN | C, false)),
        Op::Cmpq => return Some(sub(d, signed(a) as u32, false, 0, ZN | C, false)),
        Op::And => d & s,
        Op::Or => d | s,
        Op::Xor => d ^ s,
        Op::Not => !d,
        Op::Btst => return Some(result(d & (1 << a), Z, false, false)),
        Op::Bset => d | (1 << a),
        Op::Bclr => d & !(1 << a),
        Op::Mult => (s & 0xffff) * (d & 0xffff),
        Op::Imult => product(s, d) as u32,
        Op::Imultn => return Some(result(product(s, d) as u32, ZN, false, false)),
        Op::Abs => {
            return Some(result(
                (d as i32).unsigned_abs(),
                ZN | C,
                d >> 31 != 0,
                true,
            ));
        }
        Op::Sh | Op::Sha => return Some(shift(d, s as i32, op == Op::Sha)),
        Op::Shlq => return Some(shift(d, i32::from(a) - 32, false)),
        Op::Shrq | Op::Sharq => return Some(shift(d, q as i32, op == Op::Sharq)),
        Op::Ror | Op::Rorq => {
            let count = if op == Op::Ror { s } else { q };
            return Some(result(d.rotate_right(count), ZN | C, d >> 31 != 0, true));
        }
        Op::Sat8 => (d as i32).clamp(0, 0xff) as u32,
        Op::Sat16 => (d as i32).clamp(0, 0xffff) as u32,
        Op::Sat24 => (d as i32).clamp(0, 0xff_ffff) as u32,
        Op::Sat16s => (d as i32).clamp(-0x8000, 0x7fff) as u32,
        Op::Sat32s => match acc >> 32 {
            ..=-2 => 0x8000_0000,
            1.. => 0x7fff_ffff,
            _ => d,
        },
        Op::Mirror => d.reverse_bits(),
        Op::Mtoi => (s & 0x007f_ffff) | (((s as i32 >> 31) as u32) & 0xff80_0000),
        Op::Normi => {
            if s == 0 {
                (-32_i32) as u32
            } else {
                8_u32.wrapping_sub(s.leading_zeros())
            }
        }
        Op::Pack => {
            let value = if a == 0 {
                ((d >> 10) & 0xf000) | ((d >> 5) & 0xf00) | (d & 0xff)
            } else {
                ((d & 0xf000) << 10) | ((d & 0xf00) << 5) | (d & 0xff)
            };
            return Some(result(value, 0, false, true));
        }
        Op::Resmac
        | Op::Imacn
        | Op::Div
        | Op::Move
        | Op::Moveq
        | Op::Moveta
        | Op::Movefa
        | Op::Movei
        | Op::Loadb
        | Op::Loadw
        | Op::Load
        | Op::Loadp
        | Op::Load14q
        | Op::Load15q
        | Op::Storeb
        | Op::Storew
        | Op::Store
        | Op::Storep
        | Op::Store14q
        | Op::Store15q
        | Op::Movepc
        | Op::Jump
        | Op::Jr
        | Op::Mmult
        | Op::Nop
        | Op::Load14
        | Op::Load15
        | Op::Store14
        | Op::Store15
        | Op::Reserved => return None,
    };
    Some(result(value, ZN, false, true))
}
