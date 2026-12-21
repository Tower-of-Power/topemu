// SPDX-License-Identifier: MPL-2.0
use crate::Variant;

pub(crate) const A: u8 = 1;
pub(crate) const B: u8 = 2;
pub(crate) const R14: u8 = 4;
pub(crate) const R15: u8 = 8;
pub(crate) const ALT_A: u8 = 16;
pub(crate) const MATRIX: u8 = 32;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Op {
    Add,
    Addc,
    Addq,
    Addqt,
    Sub,
    Subc,
    Subq,
    Subqt,
    Neg,
    And,
    Or,
    Xor,
    Not,
    Btst,
    Bset,
    Bclr,
    Mult,
    Imult,
    Imultn,
    Resmac,
    Imacn,
    Div,
    Abs,
    Sh,
    Shlq,
    Shrq,
    Sha,
    Sharq,
    Ror,
    Rorq,
    Cmp,
    Cmpq,
    Sat8,
    Sat16,
    Sat16s,
    Subqmod,
    Move,
    Moveq,
    Moveta,
    Movefa,
    Movei,
    Loadb,
    Loadw,
    Load,
    Loadp,
    Sat32s,
    Load14q,
    Load15q,
    Storeb,
    Storew,
    Store,
    Storep,
    Mirror,
    Store14q,
    Store15q,
    Movepc,
    Jump,
    Jr,
    Mmult,
    Mtoi,
    Normi,
    Nop,
    Load14,
    Load15,
    Store14,
    Store15,
    Sat24,
    Reserved,
    Pack,
    Addqmod,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Decoded {
    pub op: Op,
    pub a: u8,
    pub b: u8,
    pub words: u8,
    pub(crate) form: Form,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Form {
    pub op: Op,
    pub reads: u8,
    pub cycle: u8,
    pub reads_flags: bool,
}

// Table input. Cycle zero means that the continuation supplies the time
// (memory, literal assembly, branch refill, matrix), or has no result.
macro_rules! form {
    ($op:ident, $reads:expr, $cycle:literal) => {
        form!($op, $reads, $cycle, false)
    };
    ($op:ident, $reads:expr, $cycle:literal, $flags:literal) => {
        Form {
            op: Op::$op,
            reads: $reads,
            cycle: $cycle,
            reads_flags: $flags,
        }
    };
}

const GPU: [Form; 64] = [
    form!(Add, A | B, 3),
    form!(Addc, A | B, 3, true),
    form!(Addq, B, 3),
    form!(Addqt, B, 3),
    form!(Sub, A | B, 3),
    form!(Subc, A | B, 3, true),
    form!(Subq, B, 3),
    form!(Subqt, B, 3),
    form!(Neg, B, 3),
    form!(And, A | B, 3),
    form!(Or, A | B, 3),
    form!(Xor, A | B, 3),
    form!(Not, B, 3),
    form!(Btst, B, 3),
    form!(Bset, B, 3),
    form!(Bclr, B, 3),
    form!(Mult, A | B, 3),
    form!(Imult, A | B, 3),
    form!(Imultn, A | B, 3),
    form!(Resmac, 0, 3),
    form!(Imacn, A | B, 0),
    form!(Div, A | B, 18),
    form!(Abs, B, 2),
    form!(Sh, A | B, 3),
    form!(Shlq, B, 3),
    form!(Shrq, B, 3),
    form!(Sha, A | B, 3),
    form!(Sharq, B, 3),
    form!(Ror, A | B, 3),
    form!(Rorq, B, 3),
    form!(Cmp, A | B, 3),
    form!(Cmpq, B, 3),
    form!(Sat8, B, 3),
    form!(Sat16, B, 3),
    form!(Move, A, 2),
    form!(Moveq, 0, 2),
    form!(Moveta, A, 2),
    form!(Movefa, ALT_A, 2),
    form!(Movei, 0, 0),
    form!(Loadb, A, 0),
    form!(Loadw, A, 0),
    form!(Load, A, 0),
    form!(Loadp, A, 0),
    form!(Load14q, R14 | A, 0),
    form!(Load15q, R15 | A, 0),
    form!(Storeb, A | B, 0),
    form!(Storew, A | B, 0),
    form!(Store, A | B, 0),
    form!(Storep, A | B, 0),
    form!(Store14q, R14 | A, 0),
    form!(Store15q, R15 | A, 0),
    form!(Movepc, 0, 2),
    form!(Jump, A, 0, true),
    form!(Jr, 0, 0, true),
    form!(Mmult, MATRIX, 0),
    form!(Mtoi, A, 3),
    form!(Normi, A, 3),
    form!(Nop, 0, 0),
    form!(Load14, R14 | A, 0),
    form!(Load15, R15 | A, 0),
    form!(Store14, R14 | A, 0),
    form!(Store15, R15 | A, 0),
    form!(Sat24, B, 3),
    form!(Pack, B, 3),
];

const DSP: [Form; 64] = {
    let mut forms = GPU;
    forms[32] = form!(Subqmod, B, 3);
    forms[33] = form!(Sat16s, B, 3);
    forms[42] = form!(Sat32s, B, 3);
    forms[48] = form!(Mirror, B, 3);
    forms[62] = form!(Reserved, 0, 0);
    forms[63] = form!(Addqmod, B, 3);
    forms
};

#[must_use]
pub const fn decode(variant: Variant, word: u16) -> Decoded {
    let forms = match variant {
        Variant::Gpu => &GPU,
        Variant::Dsp => &DSP,
    };
    let form = forms[(word >> 10) as usize];
    Decoded {
        op: form.op,
        a: ((word >> 5) & 31) as u8,
        b: (word & 31) as u8,
        words: if matches!(form.op, Op::Movei) { 3 } else { 1 },
        form,
    }
}

pub(crate) const fn quick(a: u8) -> u32 {
    if a == 0 { 32 } else { a as u32 }
}

pub(crate) const fn signed(a: u8) -> i32 {
    (a as i32 ^ 16) - 16
}
