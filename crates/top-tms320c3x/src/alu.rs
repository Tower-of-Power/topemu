// SPDX-License-Identifier: MPL-2.0
//! Arithmetic and flag writeback. Operands are in hardware field order:
//! a is the old destination (or source one), b the other input.
use crate::decode::Op::{self, *};
use crate::float::{Float as Extended, Result40};
use crate::regs::{C, LUF, LV, N, OVM, Registers, ST, UF, V, Z};

struct Output {
    data: u64,
    flags: u32,
    affected: u32,
}

impl Output {
    fn plain(data: u64) -> Self {
        Self {
            data,
            flags: 0,
            affected: 0,
        }
    }
    fn floating(r: Result40) -> Self {
        Self {
            data: r.value.bits(),
            flags: r.flags,
            affected: V | UF | N | Z,
        }
    }
    fn integer(n: u32) -> Self {
        Self {
            data: u64::from(n),
            flags: if n == 0 {
                Z
            } else if n >> 31 != 0 {
                N
            } else {
                0
            },
            affected: V | UF | N | Z,
        }
    }
    fn carry(mut self, carry: bool) -> Self {
        self.flags |= u32::from(carry);
        self.affected |= C;
        self
    }
    fn signed(n: i64, saturate: bool) -> Self {
        let clipped = n.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
        let mut r = Self::integer(if saturate { clipped as u32 } else { n as u32 });
        if n != clipped {
            r.flags = V | if n < 0 { N } else { 0 };
        }
        r
    }
}

fn shift(a: u32, b: u32, arithmetic: bool) -> Output {
    let count = ((b << 25) as i32) >> 25;
    let n = count.unsigned_abs().min(32);
    if count > 0 {
        let full = i64::from(a as i32) << n;
        let mut r = Output::integer(full as u32).carry(a >> (32 - n) & 1 != 0);
        if arithmetic && i32::try_from(full).is_err() {
            r.flags |= V;
        }
        r
    } else {
        let shifted = if arithmetic {
            i64::from(a as i32) >> n
        } else {
            i64::from(a) >> n
        };
        Output::integer(shifted as u32).carry(n != 0 && a >> (n - 1) & 1 != 0)
    }
}

fn integer(op: Op, a: u32, b: u32, st: u32) -> Output {
    let c = st & C;
    let saturate = st & OVM != 0;
    let signed = |x: u32| i64::from(x as i32);
    let low24 = |x: u32| i64::from(((x << 8) as i32) >> 8);
    match op {
        Addc | Addi => {
            let extra = if op == Addc { i64::from(c) } else { 0 };
            Output::signed(signed(a) + signed(b) + extra, saturate)
                .carry(i64::from(a) + i64::from(b) + extra > i64::from(u32::MAX))
        }
        Subb | Subi | Subrb | Subri | Cmpi | Negb | Negi => {
            let (left, right) = match op {
                Subrb | Subri => (b, a),
                Negb | Negi => (0, b),
                _ => (a, b),
            };
            let borrow = if matches!(op, Subb | Subrb | Negb) {
                i64::from(c)
            } else {
                0
            };
            Output::signed(
                signed(left) - signed(right) - borrow,
                saturate && op != Cmpi,
            )
            .carry(i64::from(left) < i64::from(right) + borrow)
        }
        Subc => Output::plain(u64::from(if a >= b { ((a - b) << 1) | 1 } else { a << 1 })),
        Absi => Output::signed(signed(b).abs(), saturate),
        Mpyi => Output::signed(low24(a) * low24(b), saturate),
        And | Tstb => Output::integer(a & b),
        Andn => Output::integer(a & !b),
        Or => Output::integer(a | b),
        Not => Output::integer(!b),
        Xor => Output::integer(a ^ b),
        Ldi | Ldii | Pop => Output::integer(b),
        Ash | Lsh => shift(a, b, op == Ash),
        Rol | Rolc => {
            Output::integer((a << 1) | if op == Rol { a >> 31 } else { c }).carry(a >> 31 != 0)
        }
        Ror | Rorc => {
            Output::integer((a >> 1) | (if op == Ror { a } else { c } << 31)).carry(a & 1 != 0)
        }
        _ => unreachable!("non-integer operation"),
    }
}

fn compute(op: Op, lhs: u64, rhs: u64, st: u32) -> Output {
    let left = Extended::raw(lhs);
    let right = Extended::raw(rhs);
    let result = match op {
        Addf => left.addf(right),
        Subf | Cmpf => left.subf(right),
        Subrf => right.subf(left),
        Mpyf => left.mpyf(right),
        Negf => right.negf(),
        Absf => right.absf(),
        Norm => right.norm(),
        Rnd => right.rnd(),
        Float => Extended::from_i32(rhs as i32).result(),
        Lde => {
            return Output::plain(if right.is_zero() {
                Extended::ZERO.bits()
            } else {
                (rhs & 0x00ff_0000_0000) | u64::from(lhs as u32)
            });
        }
        Ldm => return Output::plain((lhs & 0x00ff_0000_0000) | u64::from(rhs as u32)),
        Ldf | Ldfi | Popf => right.result(),
        Fix => {
            let (fixed, flags) = right.fix();
            let mut out = Output::integer(fixed as u32);
            out.flags |= flags;
            return out;
        }
        _ => return integer(op, lhs as u32, rhs as u32, st),
    };
    let mut out = Output::floating(result);
    if op == Rnd {
        out.affected &= !Z;
    }
    out
}

impl Registers {
    pub(crate) fn operand(&self, n: usize, float: bool) -> u64 {
        if float {
            self.float(n).bits()
        } else {
            u64::from(self.low[n])
        }
    }
    pub(crate) fn alu(&mut self, op: Op, dst: usize, a: u64, b: u64, flags: bool) -> u32 {
        let r = compute(op, a, b, self.low[ST]);
        if !op.test() {
            if op.float_output() {
                self.set_float(dst, Extended::raw(r.data));
            } else {
                self.write(dst, r.data as u32);
            }
        }
        if flags && (dst < 8 || op.test()) {
            let sticky =
                if r.flags & V != 0 { LV } else { 0 } | if r.flags & UF != 0 { LUF } else { 0 };
            self.low[ST] = (self.low[ST] & !r.affected) | (r.flags & r.affected) | sticky;
        }
        r.flags
    }
}
