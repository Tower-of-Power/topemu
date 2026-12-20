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
    Bbr0,
    Bbr1,
    Bbr2,
    Bbr3,
    Bbr4,
    Bbr5,
    Bbr6,
    Bbr7,
    Bbs0,
    Bbs1,
    Bbs2,
    Bbs3,
    Bbs4,
    Bbs5,
    Bbs6,
    Bbs7,
    Bcc,
    Bcs,
    Beq,
    Bit,
    BitImm,
    Bmi,
    Bne,
    Bpl,
    Bra,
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
    Nop1,
    Nop5c,
    Ora,
    Pha,
    Php,
    Phx,
    Phy,
    Pla,
    Plp,
    Plx,
    Ply,
    Rla,
    Rmb0,
    Rmb1,
    Rmb2,
    Rmb3,
    Rmb4,
    Rmb5,
    Rmb6,
    Rmb7,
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
    Smb0,
    Smb1,
    Smb2,
    Smb3,
    Smb4,
    Smb5,
    Smb6,
    Smb7,
    Sre,
    Sta,
    Stx,
    Sty,
    Stz,
    Tas,
    Tax,
    Tay,
    Trb,
    Tsb,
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
    ZeroIndirect,
    IndirectAbsoluteX,
    ZeroRelative,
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
            Sta | Stx | Sty | Stz | Sax | Sha | Shx | Shy | Tas => Tail::Store,
            Asl | Lsr | Rol | Ror | Inc | Dec | Slo | Sre | Rla | Rra | Dcp | Isc | Tsb | Trb
            | Rmb0 | Rmb1 | Rmb2 | Rmb3 | Rmb4 | Rmb5 | Rmb6 | Rmb7 | Smb0 | Smb1 | Smb2 | Smb3
            | Smb4 | Smb5 | Smb6 | Smb7 => Tail::Modify,
            _ => Tail::Read,
        }
    }

    pub(crate) const fn unstable_store(self) -> bool {
        matches!(self, Self::Sha | Self::Shx | Self::Shy | Self::Tas)
    }

    pub(crate) const fn bit_mask(self) -> Option<u8> {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        match self {
            Rmb0 | Smb0 | Bbr0 | Bbs0 => Some(1 << 0),
            Rmb1 | Smb1 | Bbr1 | Bbs1 => Some(1 << 1),
            Rmb2 | Smb2 | Bbr2 | Bbs2 => Some(1 << 2),
            Rmb3 | Smb3 | Bbr3 | Bbs3 => Some(1 << 3),
            Rmb4 | Smb4 | Bbr4 | Bbs4 => Some(1 << 4),
            Rmb5 | Smb5 | Bbr5 | Bbs5 => Some(1 << 5),
            Rmb6 | Smb6 | Bbr6 | Bbs6 => Some(1 << 6),
            Rmb7 | Smb7 | Bbr7 | Bbs7 => Some(1 << 7),
            _ => None,
        }
    }

    pub(crate) const fn is_rmb(self) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        matches!(self, Rmb0 | Rmb1 | Rmb2 | Rmb3 | Rmb4 | Rmb5 | Rmb6 | Rmb7)
    }

    pub(crate) const fn is_smb(self) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        matches!(self, Smb0 | Smb1 | Smb2 | Smb3 | Smb4 | Smb5 | Smb6 | Smb7)
    }

    pub(crate) const fn is_bit_branch_set(self) -> bool {
        #[allow(clippy::enum_glob_use)]
        use Op::*;
        matches!(self, Bbs0 | Bbs1 | Bbs2 | Bbs3 | Bbs4 | Bbs5 | Bbs6 | Bbs7)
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

#[rustfmt::skip]
pub(crate) const CMOS_65SC02: [(Op, Mode); 256] = {
    #[allow(clippy::enum_glob_use)]
    use Mode::*;
    #[allow(clippy::enum_glob_use)]
    use Op::*;
    [
        // high nibble 0
        (Brk, Implied),          (Ora, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Tsb, Zero),             (Ora, Zero),             (Asl, Zero),             (Nop1, Implied),
        (Php, Implied),          (Ora, Immediate),        (Asl, Accumulator),      (Nop1, Implied),
        (Tsb, Absolute),         (Ora, Absolute),         (Asl, Absolute),         (Nop1, Implied),
        // high nibble 1
        (Bpl, Relative),         (Ora, IndirectY),        (Ora, ZeroIndirect),     (Nop1, Implied),
        (Trb, Zero),             (Ora, ZeroX),            (Asl, ZeroX),            (Nop1, Implied),
        (Clc, Implied),          (Ora, AbsoluteY),        (Inc, Accumulator),      (Nop1, Implied),
        (Trb, Absolute),         (Ora, AbsoluteX),        (Asl, AbsoluteX),        (Nop1, Implied),
        // high nibble 2
        (Jsr, Absolute),         (And, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Bit, Zero),             (And, Zero),             (Rol, Zero),             (Nop1, Implied),
        (Plp, Implied),          (And, Immediate),        (Rol, Accumulator),      (Nop1, Implied),
        (Bit, Absolute),         (And, Absolute),         (Rol, Absolute),         (Nop1, Implied),
        // high nibble 3
        (Bmi, Relative),         (And, IndirectY),        (And, ZeroIndirect),     (Nop1, Implied),
        (Bit, ZeroX),            (And, ZeroX),            (Rol, ZeroX),            (Nop1, Implied),
        (Sec, Implied),          (And, AbsoluteY),        (Dec, Accumulator),      (Nop1, Implied),
        (Bit, AbsoluteX),        (And, AbsoluteX),        (Rol, AbsoluteX),        (Nop1, Implied),
        // high nibble 4
        (Rti, Implied),          (Eor, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Nop, Zero),             (Eor, Zero),             (Lsr, Zero),             (Nop1, Implied),
        (Pha, Implied),          (Eor, Immediate),        (Lsr, Accumulator),      (Nop1, Implied),
        (Jmp, Absolute),         (Eor, Absolute),         (Lsr, Absolute),         (Nop1, Implied),
        // high nibble 5
        (Bvc, Relative),         (Eor, IndirectY),        (Eor, ZeroIndirect),     (Nop1, Implied),
        (Nop, ZeroX),            (Eor, ZeroX),            (Lsr, ZeroX),            (Nop1, Implied),
        (Cli, Implied),          (Eor, AbsoluteY),        (Phy, Implied),          (Nop1, Implied),
        (Nop5c, Absolute),       (Eor, AbsoluteX),        (Lsr, AbsoluteX),        (Nop1, Implied),
        // high nibble 6
        (Rts, Implied),          (Adc, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Stz, Zero),             (Adc, Zero),             (Ror, Zero),             (Nop1, Implied),
        (Pla, Implied),          (Adc, Immediate),        (Ror, Accumulator),      (Nop1, Implied),
        (Jmp, Indirect),         (Adc, Absolute),         (Ror, Absolute),         (Nop1, Implied),
        // high nibble 7
        (Bvs, Relative),         (Adc, IndirectY),        (Adc, ZeroIndirect),     (Nop1, Implied),
        (Stz, ZeroX),            (Adc, ZeroX),            (Ror, ZeroX),            (Nop1, Implied),
        (Sei, Implied),          (Adc, AbsoluteY),        (Ply, Implied),          (Nop1, Implied),
        (Jmp, IndirectAbsoluteX),(Adc, AbsoluteX),        (Ror, AbsoluteX),        (Nop1, Implied),
        // high nibble 8
        (Bra, Relative),         (Sta, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Sty, Zero),             (Sta, Zero),             (Stx, Zero),             (Nop1, Implied),
        (Dey, Implied),          (BitImm, Immediate),     (Txa, Implied),          (Nop1, Implied),
        (Sty, Absolute),         (Sta, Absolute),         (Stx, Absolute),         (Nop1, Implied),
        // high nibble 9
        (Bcc, Relative),         (Sta, IndirectY),        (Sta, ZeroIndirect),     (Nop1, Implied),
        (Sty, ZeroX),            (Sta, ZeroX),            (Stx, ZeroY),            (Nop1, Implied),
        (Tya, Implied),          (Sta, AbsoluteY),        (Txs, Implied),          (Nop1, Implied),
        (Stz, Absolute),         (Sta, AbsoluteX),        (Stz, AbsoluteX),        (Nop1, Implied),
        // high nibble A
        (Ldy, Immediate),        (Lda, IndirectX),        (Ldx, Immediate),        (Nop1, Implied),
        (Ldy, Zero),             (Lda, Zero),             (Ldx, Zero),             (Nop1, Implied),
        (Tay, Implied),          (Lda, Immediate),        (Tax, Implied),          (Nop1, Implied),
        (Ldy, Absolute),         (Lda, Absolute),         (Ldx, Absolute),         (Nop1, Implied),
        // high nibble B
        (Bcs, Relative),         (Lda, IndirectY),        (Lda, ZeroIndirect),     (Nop1, Implied),
        (Ldy, ZeroX),            (Lda, ZeroX),            (Ldx, ZeroY),            (Nop1, Implied),
        (Clv, Implied),          (Lda, AbsoluteY),        (Tsx, Implied),          (Nop1, Implied),
        (Ldy, AbsoluteX),        (Lda, AbsoluteX),        (Ldx, AbsoluteY),        (Nop1, Implied),
        // high nibble C
        (Cpy, Immediate),        (Cmp, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Cpy, Zero),             (Cmp, Zero),             (Dec, Zero),             (Nop1, Implied),
        (Iny, Implied),          (Cmp, Immediate),        (Dex, Implied),          (Nop1, Implied),
        (Cpy, Absolute),         (Cmp, Absolute),         (Dec, Absolute),         (Nop1, Implied),
        // high nibble D
        (Bne, Relative),         (Cmp, IndirectY),        (Cmp, ZeroIndirect),     (Nop1, Implied),
        (Nop, ZeroX),            (Cmp, ZeroX),            (Dec, ZeroX),            (Nop1, Implied),
        (Cld, Implied),          (Cmp, AbsoluteY),        (Phx, Implied),          (Nop1, Implied),
        (Nop, Absolute),         (Cmp, AbsoluteX),        (Dec, AbsoluteX),        (Nop1, Implied),
        // high nibble E
        (Cpx, Immediate),        (Sbc, IndirectX),        (Nop, Immediate),        (Nop1, Implied),
        (Cpx, Zero),             (Sbc, Zero),             (Inc, Zero),             (Nop1, Implied),
        (Inx, Implied),          (Sbc, Immediate),        (Nop, Implied),          (Nop1, Implied),
        (Cpx, Absolute),         (Sbc, Absolute),         (Inc, Absolute),         (Nop1, Implied),
        // high nibble F
        (Beq, Relative),         (Sbc, IndirectY),        (Sbc, ZeroIndirect),     (Nop1, Implied),
        (Nop, ZeroX),            (Sbc, ZeroX),            (Inc, ZeroX),            (Nop1, Implied),
        (Sed, Implied),          (Sbc, AbsoluteY),        (Plx, Implied),          (Nop1, Implied),
        (Nop, Absolute),         (Sbc, AbsoluteX),        (Inc, AbsoluteX),        (Nop1, Implied),
    ]
};

const fn with_rockwell_bit_ops(mut table: [(Op, Mode); 256]) -> [(Op, Mode); 256] {
    #[allow(clippy::enum_glob_use)]
    use Op::*;
    const RMB: [Op; 8] = [Rmb0, Rmb1, Rmb2, Rmb3, Rmb4, Rmb5, Rmb6, Rmb7];
    const SMB: [Op; 8] = [Smb0, Smb1, Smb2, Smb3, Smb4, Smb5, Smb6, Smb7];
    const BBR: [Op; 8] = [Bbr0, Bbr1, Bbr2, Bbr3, Bbr4, Bbr5, Bbr6, Bbr7];
    const BBS: [Op; 8] = [Bbs0, Bbs1, Bbs2, Bbs3, Bbs4, Bbs5, Bbs6, Bbs7];
    let mut bit = 0;
    while bit < 8 {
        table[(bit << 4) | 0x07] = (RMB[bit], Mode::Zero);
        table[((bit + 8) << 4) | 0x07] = (SMB[bit], Mode::Zero);
        table[(bit << 4) | 0x0f] = (BBR[bit], Mode::ZeroRelative);
        table[((bit + 8) << 4) | 0x0f] = (BBS[bit], Mode::ZeroRelative);
        bit += 1;
    }
    table
}

pub(crate) const CMOS_65SC02_BITOPS: [(Op, Mode); 256] = with_rockwell_bit_ops(CMOS_65SC02);
