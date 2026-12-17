// SPDX-License-Identifier: MPL-2.0
//! Opcode index from the crate specification, §3.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Adc,
    Alr,
    Anc,
    And,
    Ane,
    Arr,
    Asl,
    Axs,
    Bcc,
    Bcs,
    Beq,
    Bit,
    Bmi,
    Bne,
    Bpl,
    Brk,
    Bvc,
    Bvs,
    Clc,
    Cld,
    Cli,
    Clv,
    Cmp,
    Cpx,
    Cpy,
    Dcp,
    Dec,
    Dex,
    Dey,
    Eor,
    Inc,
    Inx,
    Iny,
    Isc,
    Jam,
    Jmp,
    Jsr,
    Las,
    Lax,
    Lda,
    Ldx,
    Ldy,
    Lsr,
    Lxa,
    Nop,
    Ora,
    Pha,
    Php,
    Pla,
    Plp,
    Rla,
    Rol,
    Ror,
    Rra,
    Rti,
    Rts,
    Sax,
    Sbc,
    Sec,
    Sed,
    Sei,
    Sha,
    Shx,
    Shy,
    Slo,
    Sre,
    Sta,
    Stx,
    Sty,
    Tas,
    Tax,
    Tay,
    Tsx,
    Txa,
    Txs,
    Tya,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Implied,
    Accumulator,
    Immediate,
    Relative,
    Zero,
    ZeroX,
    ZeroY,
    Absolute,
    AbsoluteX,
    AbsoluteY,
    IndirectX,
    IndirectY,
    Indirect,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tail {
    Read,
    Store,
    Modify,
}

impl Op {
    pub(crate) const fn tail(self) -> Tail {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        match self {
            Sta | Stx | Sty | Sax | Sha | Shx | Shy | Tas => Tail::Store,
            Asl | Lsr | Rol | Ror | Inc | Dec | Slo | Sre | Rla | Rra | Dcp | Isc => Tail::Modify,
            _ => Tail::Read,
        }
    }

    pub(crate) const fn unstable_store(self) -> bool {
        matches!(self, Self::Sha | Self::Shx | Self::Shy | Self::Tas)
    }
}

#[rustfmt::skip]
pub(crate) const NMOS: [(Op, Mode); 256] = {
    #[allow(clippy::enum_glob_use)]
    use Mode::*;
    #[allow(clippy::enum_glob_use)]
    use Op::*;
    [
        // high nibble 0
        (Brk, Implied),          (Ora, IndirectX),        (Jam, Implied),          (Slo, IndirectX),
        (Nop, Zero),             (Ora, Zero),             (Asl, Zero),             (Slo, Zero),
        (Php, Implied),          (Ora, Immediate),        (Asl, Accumulator),      (Anc, Immediate),
        (Nop, Absolute),         (Ora, Absolute),         (Asl, Absolute),         (Slo, Absolute),
        // high nibble 1
        (Bpl, Relative),         (Ora, IndirectY),        (Jam, Implied),          (Slo, IndirectY),
        (Nop, ZeroX),            (Ora, ZeroX),            (Asl, ZeroX),            (Slo, ZeroX),
        (Clc, Implied),          (Ora, AbsoluteY),        (Nop, Implied),          (Slo, AbsoluteY),
        (Nop, AbsoluteX),        (Ora, AbsoluteX),        (Asl, AbsoluteX),        (Slo, AbsoluteX),
        // high nibble 2
        (Jsr, Absolute),         (And, IndirectX),        (Jam, Implied),          (Rla, IndirectX),
        (Bit, Zero),             (And, Zero),             (Rol, Zero),             (Rla, Zero),
        (Plp, Implied),          (And, Immediate),        (Rol, Accumulator),      (Anc, Immediate),
        (Bit, Absolute),         (And, Absolute),         (Rol, Absolute),         (Rla, Absolute),
        // high nibble 3
        (Bmi, Relative),         (And, IndirectY),        (Jam, Implied),          (Rla, IndirectY),
        (Nop, ZeroX),            (And, ZeroX),            (Rol, ZeroX),            (Rla, ZeroX),
        (Sec, Implied),          (And, AbsoluteY),        (Nop, Implied),          (Rla, AbsoluteY),
        (Nop, AbsoluteX),        (And, AbsoluteX),        (Rol, AbsoluteX),        (Rla, AbsoluteX),
        // high nibble 4
        (Rti, Implied),          (Eor, IndirectX),        (Jam, Implied),          (Sre, IndirectX),
        (Nop, Zero),             (Eor, Zero),             (Lsr, Zero),             (Sre, Zero),
        (Pha, Implied),          (Eor, Immediate),        (Lsr, Accumulator),      (Alr, Immediate),
        (Jmp, Absolute),         (Eor, Absolute),         (Lsr, Absolute),         (Sre, Absolute),
        // high nibble 5
        (Bvc, Relative),         (Eor, IndirectY),        (Jam, Implied),          (Sre, IndirectY),
        (Nop, ZeroX),            (Eor, ZeroX),            (Lsr, ZeroX),            (Sre, ZeroX),
        (Cli, Implied),          (Eor, AbsoluteY),        (Nop, Implied),          (Sre, AbsoluteY),
        (Nop, AbsoluteX),        (Eor, AbsoluteX),        (Lsr, AbsoluteX),        (Sre, AbsoluteX),
        // high nibble 6
        (Rts, Implied),          (Adc, IndirectX),        (Jam, Implied),          (Rra, IndirectX),
        (Nop, Zero),             (Adc, Zero),             (Ror, Zero),             (Rra, Zero),
        (Pla, Implied),          (Adc, Immediate),        (Ror, Accumulator),      (Arr, Immediate),
        (Jmp, Indirect),         (Adc, Absolute),         (Ror, Absolute),         (Rra, Absolute),
        // high nibble 7
        (Bvs, Relative),         (Adc, IndirectY),        (Jam, Implied),          (Rra, IndirectY),
        (Nop, ZeroX),            (Adc, ZeroX),            (Ror, ZeroX),            (Rra, ZeroX),
        (Sei, Implied),          (Adc, AbsoluteY),        (Nop, Implied),          (Rra, AbsoluteY),
        (Nop, AbsoluteX),        (Adc, AbsoluteX),        (Ror, AbsoluteX),        (Rra, AbsoluteX),
        // high nibble 8
        (Nop, Immediate),        (Sta, IndirectX),        (Nop, Immediate),        (Sax, IndirectX),
        (Sty, Zero),             (Sta, Zero),             (Stx, Zero),             (Sax, Zero),
        (Dey, Implied),          (Nop, Immediate),        (Txa, Implied),          (Ane, Immediate),
        (Sty, Absolute),         (Sta, Absolute),         (Stx, Absolute),         (Sax, Absolute),
        // high nibble 9
        (Bcc, Relative),         (Sta, IndirectY),        (Jam, Implied),          (Sha, IndirectY),
        (Sty, ZeroX),            (Sta, ZeroX),            (Stx, ZeroY),            (Sax, ZeroY),
        (Tya, Implied),          (Sta, AbsoluteY),        (Txs, Implied),          (Tas, AbsoluteY),
        (Shy, AbsoluteX),        (Sta, AbsoluteX),        (Shx, AbsoluteY),        (Sha, AbsoluteY),
        // high nibble A
        (Ldy, Immediate),        (Lda, IndirectX),        (Ldx, Immediate),        (Lax, IndirectX),
        (Ldy, Zero),             (Lda, Zero),             (Ldx, Zero),             (Lax, Zero),
        (Tay, Implied),          (Lda, Immediate),        (Tax, Implied),          (Lxa, Immediate),
        (Ldy, Absolute),         (Lda, Absolute),         (Ldx, Absolute),         (Lax, Absolute),
        // high nibble B
        (Bcs, Relative),         (Lda, IndirectY),        (Jam, Implied),          (Lax, IndirectY),
        (Ldy, ZeroX),            (Lda, ZeroX),            (Ldx, ZeroY),            (Lax, ZeroY),
        (Clv, Implied),          (Lda, AbsoluteY),        (Tsx, Implied),          (Las, AbsoluteY),
        (Ldy, AbsoluteX),        (Lda, AbsoluteX),        (Ldx, AbsoluteY),        (Lax, AbsoluteY),
        // high nibble C
        (Cpy, Immediate),        (Cmp, IndirectX),        (Nop, Immediate),        (Dcp, IndirectX),
        (Cpy, Zero),             (Cmp, Zero),             (Dec, Zero),             (Dcp, Zero),
        (Iny, Implied),          (Cmp, Immediate),        (Dex, Implied),          (Axs, Immediate),
        (Cpy, Absolute),         (Cmp, Absolute),         (Dec, Absolute),         (Dcp, Absolute),
        // high nibble D
        (Bne, Relative),         (Cmp, IndirectY),        (Jam, Implied),          (Dcp, IndirectY),
        (Nop, ZeroX),            (Cmp, ZeroX),            (Dec, ZeroX),            (Dcp, ZeroX),
        (Cld, Implied),          (Cmp, AbsoluteY),        (Nop, Implied),          (Dcp, AbsoluteY),
        (Nop, AbsoluteX),        (Cmp, AbsoluteX),        (Dec, AbsoluteX),        (Dcp, AbsoluteX),
        // high nibble E
        (Cpx, Immediate),        (Sbc, IndirectX),        (Nop, Immediate),        (Isc, IndirectX),
        (Cpx, Zero),             (Sbc, Zero),             (Inc, Zero),             (Isc, Zero),
        (Inx, Implied),          (Sbc, Immediate),        (Nop, Implied),          (Sbc, Immediate),
        (Cpx, Absolute),         (Sbc, Absolute),         (Inc, Absolute),         (Isc, Absolute),
        // high nibble F
        (Beq, Relative),         (Sbc, IndirectY),        (Jam, Implied),          (Isc, IndirectY),
        (Nop, ZeroX),            (Sbc, ZeroX),            (Inc, ZeroX),            (Isc, ZeroX),
        (Sed, Implied),          (Sbc, AbsoluteY),        (Nop, Implied),          (Isc, AbsoluteY),
        (Nop, AbsoluteX),        (Sbc, AbsoluteX),        (Inc, AbsoluteX),        (Isc, AbsoluteX),
    ]
};

// Ricoh keeps the NMOS decode. The profile suppresses decimal correction.
pub(crate) const RICOH: [(Op, Mode); 256] = NMOS;
