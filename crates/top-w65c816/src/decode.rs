// SPDX-License-Identifier: MPL-2.0

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Mode {
    Imp,
    Acc,
    Imm,
    Dir,
    DirX,
    DirY,
    Ind,
    IndX,
    IndY,
    LongInd,
    LongIndY,
    Abs,
    AbsX,
    AbsY,
    Long,
    LongX,
    Stack,
    StackY,
    Rel,
    RelLong,
    AbsInd,
    AbsIndLong,
    AbsIndX,
    Move,
    Byte,
    Word,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Op {
    Adc,
    And,
    Asl,
    Bcc,
    Bcs,
    Beq,
    Bit,
    Bmi,
    Bne,
    Bpl,
    Bra,
    Brk,
    Brl,
    Bvc,
    Bvs,
    Clc,
    Cld,
    Cli,
    Clv,
    Cmp,
    Cop,
    Cpx,
    Cpy,
    Dec,
    Dex,
    Dey,
    Eor,
    Inc,
    Inx,
    Iny,
    Jml,
    Jmp,
    Jsl,
    Jsr,
    Lda,
    Ldx,
    Ldy,
    Lsr,
    Mvn,
    Mvp,
    Nop,
    Ora,
    Pea,
    Pei,
    Per,
    Pha,
    Phb,
    Phd,
    Phk,
    Php,
    Phx,
    Phy,
    Pla,
    Plb,
    Pld,
    Plp,
    Plx,
    Ply,
    Rep,
    Rol,
    Ror,
    Rti,
    Rtl,
    Rts,
    Sbc,
    Sec,
    Sed,
    Sei,
    Sep,
    Sta,
    Stp,
    Stx,
    Sty,
    Stz,
    Tax,
    Tay,
    Tcd,
    Tcs,
    Tdc,
    Trb,
    Tsb,
    Tsc,
    Tsx,
    Txa,
    Txs,
    Txy,
    Tya,
    Tyx,
    Wai,
    Wdm,
    Xba,
    Xce,
}

impl Op {
    pub(crate) const fn index_width(self) -> bool {
        matches!(
            self,
            Self::Ldx | Self::Ldy | Self::Stx | Self::Sty | Self::Cpx | Self::Cpy
        )
    }

    pub(crate) const fn store(self) -> bool {
        matches!(self, Self::Sta | Self::Stx | Self::Sty | Self::Stz)
    }

    pub(crate) const fn modify(self) -> bool {
        matches!(
            self,
            Self::Asl
                | Self::Lsr
                | Self::Rol
                | Self::Ror
                | Self::Inc
                | Self::Dec
                | Self::Tsb
                | Self::Trb
        )
    }
}

macro_rules! opcodes {
    ($($op:ident / $mode:ident),* $(,)?) => {
        [$( (Op::$op, Mode::$mode) ),*]
    };
}

// Opcode order follows §2.1, with one row per high nibble.
#[rustfmt::skip]
pub(crate) const OPCODES: [(Op, Mode); 256] = opcodes![
    Brk/Byte, Ora/IndX, Cop/Byte, Ora/Stack, Tsb/Dir, Ora/Dir, Asl/Dir, Ora/LongInd, Php/Imp, Ora/Imm, Asl/Acc, Phd/Imp, Tsb/Abs, Ora/Abs, Asl/Abs, Ora/Long,
    Bpl/Rel, Ora/IndY, Ora/Ind, Ora/StackY, Trb/Dir, Ora/DirX, Asl/DirX, Ora/LongIndY, Clc/Imp, Ora/AbsY, Inc/Acc, Tcs/Imp, Trb/Abs, Ora/AbsX, Asl/AbsX, Ora/LongX,
    Jsr/Abs, And/IndX, Jsl/Long, And/Stack, Bit/Dir, And/Dir, Rol/Dir, And/LongInd, Plp/Imp, And/Imm, Rol/Acc, Pld/Imp, Bit/Abs, And/Abs, Rol/Abs, And/Long,
    Bmi/Rel, And/IndY, And/Ind, And/StackY, Bit/DirX, And/DirX, Rol/DirX, And/LongIndY, Sec/Imp, And/AbsY, Dec/Acc, Tsc/Imp, Bit/AbsX, And/AbsX, Rol/AbsX, And/LongX,
    Rti/Imp, Eor/IndX, Wdm/Byte, Eor/Stack, Mvp/Move, Eor/Dir, Lsr/Dir, Eor/LongInd, Pha/Imp, Eor/Imm, Lsr/Acc, Phk/Imp, Jmp/Abs, Eor/Abs, Lsr/Abs, Eor/Long,
    Bvc/Rel, Eor/IndY, Eor/Ind, Eor/StackY, Mvn/Move, Eor/DirX, Lsr/DirX, Eor/LongIndY, Cli/Imp, Eor/AbsY, Phy/Imp, Tcd/Imp, Jml/Long, Eor/AbsX, Lsr/AbsX, Eor/LongX,
    Rts/Imp, Adc/IndX, Per/RelLong, Adc/Stack, Stz/Dir, Adc/Dir, Ror/Dir, Adc/LongInd, Pla/Imp, Adc/Imm, Ror/Acc, Rtl/Imp, Jmp/AbsInd, Adc/Abs, Ror/Abs, Adc/Long,
    Bvs/Rel, Adc/IndY, Adc/Ind, Adc/StackY, Stz/DirX, Adc/DirX, Ror/DirX, Adc/LongIndY, Sei/Imp, Adc/AbsY, Ply/Imp, Tdc/Imp, Jmp/AbsIndX, Adc/AbsX, Ror/AbsX, Adc/LongX,
    Bra/Rel, Sta/IndX, Brl/RelLong, Sta/Stack, Sty/Dir, Sta/Dir, Stx/Dir, Sta/LongInd, Dey/Imp, Bit/Imm, Txa/Imp, Phb/Imp, Sty/Abs, Sta/Abs, Stx/Abs, Sta/Long,
    Bcc/Rel, Sta/IndY, Sta/Ind, Sta/StackY, Sty/DirX, Sta/DirX, Stx/DirY, Sta/LongIndY, Tya/Imp, Sta/AbsY, Txs/Imp, Txy/Imp, Stz/Abs, Sta/AbsX, Stz/AbsX, Sta/LongX,
    Ldy/Imm, Lda/IndX, Ldx/Imm, Lda/Stack, Ldy/Dir, Lda/Dir, Ldx/Dir, Lda/LongInd, Tay/Imp, Lda/Imm, Tax/Imp, Plb/Imp, Ldy/Abs, Lda/Abs, Ldx/Abs, Lda/Long,
    Bcs/Rel, Lda/IndY, Lda/Ind, Lda/StackY, Ldy/DirX, Lda/DirX, Ldx/DirY, Lda/LongIndY, Clv/Imp, Lda/AbsY, Tsx/Imp, Tyx/Imp, Ldy/AbsX, Lda/AbsX, Ldx/AbsY, Lda/LongX,
    Cpy/Imm, Cmp/IndX, Rep/Byte, Cmp/Stack, Cpy/Dir, Cmp/Dir, Dec/Dir, Cmp/LongInd, Iny/Imp, Cmp/Imm, Dex/Imp, Wai/Imp, Cpy/Abs, Cmp/Abs, Dec/Abs, Cmp/Long,
    Bne/Rel, Cmp/IndY, Cmp/Ind, Cmp/StackY, Pei/Dir, Cmp/DirX, Dec/DirX, Cmp/LongIndY, Cld/Imp, Cmp/AbsY, Phx/Imp, Stp/Imp, Jml/AbsIndLong, Cmp/AbsX, Dec/AbsX, Cmp/LongX,
    Cpx/Imm, Sbc/IndX, Sep/Byte, Sbc/Stack, Cpx/Dir, Sbc/Dir, Inc/Dir, Sbc/LongInd, Inx/Imp, Sbc/Imm, Nop/Imp, Xba/Imp, Cpx/Abs, Sbc/Abs, Inc/Abs, Sbc/Long,
    Beq/Rel, Sbc/IndY, Sbc/Ind, Sbc/StackY, Pea/Word, Sbc/DirX, Inc/DirX, Sbc/LongIndY, Sed/Imp, Sbc/AbsY, Plx/Imp, Xce/Imp, Jsr/AbsIndX, Sbc/AbsX, Inc/AbsX, Sbc/LongX,
];
