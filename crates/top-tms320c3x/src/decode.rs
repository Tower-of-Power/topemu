// SPDX-License-Identifier: MPL-2.0
//! Decode matrix from SPRU031F Appendix A, refined by §13.6.
//! 000 uses the general table, 001 the three-input-field table, 010 a
//! conditional load, 011 control, 1000 multiply plus ALU, 11 a memory
//! pair. Other prefixes and malformed fields have no architectural trap.
use self::Op::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    Absf,
    Absi,
    Addc,
    Addf,
    Addi,
    And,
    Andn,
    Ash,
    Cmpf,
    Cmpi,
    Fix,
    Float,
    Idle,
    Lde,
    Ldf,
    Ldfi,
    Ldi,
    Ldii,
    Ldm,
    Lsh,
    Mpyf,
    Mpyi,
    Negb,
    Negf,
    Negi,
    Nop,
    Norm,
    Not,
    Pop,
    Popf,
    Push,
    Pushf,
    Or,
    Speed,
    Rnd,
    Rol,
    Rolc,
    Ror,
    Rorc,
    Rpts,
    Stf,
    Stfi,
    Sti,
    Stii,
    Sigi,
    Subb,
    Subc,
    Subf,
    Subi,
    Subrb,
    Subrf,
    Subri,
    Tstb,
    Xor,
    Iack,
    Br,
    Brd,
    Call,
    Rptb,
    Swi,
    Branch,
    Decrement,
    CallCond,
    Trap,
    Reti,
    Rets,
}

impl Op {
    pub(crate) fn float_input(self) -> bool {
        matches!(
            self,
            Absf | Addf
                | Cmpf
                | Fix
                | Lde
                | Ldf
                | Ldfi
                | Mpyf
                | Negf
                | Norm
                | Rnd
                | Subf
                | Subrf
                | Stf
                | Stfi
                | Pushf
                | Popf
        )
    }
    pub(crate) fn float_output(self) -> bool {
        self == Float || self == Ldm || (self.float_input() && self != Fix)
    }
    pub(crate) fn test(self) -> bool {
        matches!(self, Cmpf | Cmpi | Tstb)
    }
    pub(crate) fn control(self) -> bool {
        matches!(
            self,
            Br | Brd
                | Call
                | Rptb
                | Rpts
                | Swi
                | Branch
                | Decrement
                | CallCond
                | Trap
                | Reti
                | Rets
                | Idle
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Form {
    General,
    Triple,
    Conditional,
    Flow,
    Multiply(Op),
    Pair(Op),
}

const GENERAL: [Op; 55] = [
    Absf, Absi, Addc, Addf, Addi, And, Andn, Ash, Cmpf, Cmpi, Fix, Float, Idle, Lde, Ldf, Ldfi,
    Ldi, Ldii, Ldm, Lsh, Mpyf, Mpyi, Negb, Negf, Negi, Nop, Norm, Not, Pop, Popf, Push, Pushf, Or,
    Speed, Rnd, Rol, Rolc, Ror, Rorc, Rpts, Stf, Stfi, Sti, Stii, Sigi, Subb, Subc, Subf, Subi,
    Subrb, Subrf, Subri, Tstb, Xor, Iack,
];
const TRIPLE: [Op; 17] = [
    Addc, Addf, Addi, And, Andn, Ash, Cmpf, Cmpi, Lsh, Mpyf, Mpyi, Or, Subb, Subf, Subi, Tstb, Xor,
];
const PAIR: [Op; 24] = [
    Stf, Sti, Ldf, Ldi, Absf, Absi, Addf, Addi, And, Ash, Fix, Float, Ldf, Ldi, Lsh, Mpyf, Mpyi,
    Negf, Negi, Not, Or, Subf, Subi, Xor,
];

fn condition(c: u32) -> bool {
    c <= 20 && c != 11
}
fn register(n: u32, float: bool) -> bool {
    n < if float { 8 } else { 28 }
}
fn operand(field: u32, extended: bool, float: bool) -> bool {
    field < 0xd0 || (extended && field >= 0xe0 && register(field & 31, float))
}
fn general(word: u32, op: Op) -> bool {
    let dst = (word >> 16) & 31;
    let mode = (word >> 21) & 3;
    let src = word & 0xffff;
    if !register(dst, op.float_output()) {
        return false;
    }
    let memory = mode == 1 || (mode == 2 && src < 0xd000);
    match op {
        Idle | Speed => word & 0x007f_ffff <= 1,
        Sigi => word == 0x1600_0000,
        Push | Pushf | Pop | Popf => mode == 1 && src == 0,
        Rol | Rolc => mode == 3 && src == 1,
        Ror | Rorc => mode == 3 && src == 0xffff,
        Iack => dst == 0 && memory,
        Stf | Stfi | Sti | Stii | Ldii | Ldfi => memory,
        Nop => dst == 0 && ((mode == 0 && src < 28) || (mode == 2 && memory)),
        Rpts if dst != 27 => false,
        _ => memory || mode == 3 || (mode == 0 && register(src, op.float_input())),
    }
}

/// Decode with the optional C32 revision 2 parallel register extension.
#[must_use]
pub fn decode(word: u32, extended: bool) -> Option<(Op, Form)> {
    let index = ((word >> 23) & 63) as usize;
    let dst = (word >> 16) & 31;
    let a = (word >> 8) & 255;
    let b = word & 255;
    match word >> 28 {
        0 | 1 => {
            let op = *GENERAL.get(index)?;
            general(word, op).then_some((op, Form::General))
        }
        2 | 3 => {
            let op = *TRIPLE.get(index)?;
            let valid = |field, bit: u32| {
                if word & bit == 0 {
                    register(field, op.float_input())
                } else {
                    field < 0xd0
                }
            };
            (register(dst, op.float_output())
                && (!op.test() || dst == 0)
                && valid(a, 1 << 21)
                && valid(b, 1 << 22))
            .then_some((op, Form::Triple))
        }
        4 | 5 => {
            let op = if word >> 28 == 4 { Ldf } else { Ldi };
            (condition((word >> 23) & 31) && general(word, op)).then_some((op, Form::Conditional))
        }
        6 | 7 => flow(word, dst).map(|op| (op, Form::Flow)),
        8 => {
            let (op, second) = match (word >> 26) & 3 {
                0 => (Mpyf, Addf),
                1 => (Mpyf, Subf),
                2 => (Mpyi, Addi),
                _ => (Mpyi, Subi),
            };
            (operand(a, extended, op.float_input()) && operand(b, extended, op.float_input()))
                .then_some((op, Form::Multiply(second)))
        }
        12..=14 => {
            let pair = ((word >> 25) & 31) as usize;
            let op = PAIR[pair];
            let second = match pair {
                2 | 3 => op,
                0 | 4 | 6 | 11 | 12 | 15 | 17 | 21 => Stf,
                _ => Sti,
            };
            let unused = matches!(
                op,
                Stf | Sti | Absf | Absi | Fix | Float | Ldf | Ldi | Negf | Negi | Not
            );
            let reserved = if pair == 2 || pair == 3 {
                word & 0x0007_0000
            } else {
                word & 0x0038_0000
            };
            let first_register = matches!(op, Ldf | Ldi | Stf | Sti) && pair < 4;
            ((!unused || reserved == 0)
                && operand(a, extended && first_register, op.float_input())
                && operand(b, extended, op.float_input()))
            .then_some((op, Form::Pair(second)))
        }
        _ => None,
    }
}

fn flow(word: u32, cond: u32) -> Option<Op> {
    let low = word & 0xffff;
    let target = word & (1 << 25) != 0 || low < 28;
    match word >> 24 {
        0x60 => Some(Br),
        0x61 => Some(Brd),
        0x62 => Some(Call),
        0x64 => Some(Rptb),
        0x66 if word == 0x6600_0000 => Some(Swi),
        _ if !condition(cond) => None,
        0x68 | 0x6a if target && word & 0x01c0_0000 == 0 => Some(Branch),
        0x6c..=0x6f if target => Some(Decrement),
        0x70 | 0x72 if target && word & 0x01e0_0000 == 0 => Some(CallCond),
        0x74 if word & 0x00e0_0000 == 0 && (32..60).contains(&low) => Some(Trap),
        0x78 if low == 0 && word & 0x0060_0000 == 0 => {
            Some(if word & 0x0080_0000 == 0 { Reti } else { Rets })
        }
        _ => None,
    }
}
