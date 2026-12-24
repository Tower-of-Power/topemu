// SPDX-License-Identifier: MPL-2.0
//! Checks the decode table against a second transcription of the encodings.
//!
//! The table below is written the way instruction set references print it:
//! one 16-character string per form, `0` and `1` for fixed bits and letters
//! for operand fields. It comes from a public SH instruction reference
//! (shared-ptr.com, "Renesas SH Instruction Set Summary"), rows marked SH4,
//! and not from `decode.rs`. That reference lists FSCA and FSRRA for the
//! SH-4A only; they are checked apart (U-5203).
use top_sh7750::decode::{self, Op, flag};
use top_sh7750::disasm::{Disassembly, FpuMode, target};

#[rustfmt::skip]
const FORMS: &[(&str, &str, Op)] = &[
    ("0110nnnnmmmm0011", "MOV RM,RN", Op::Mov),
    ("1110nnnniiiiiiii", "MOV #IMM,RN", Op::MovImm),
    ("11000111dddddddd", "MOVA @(DISP,PC),R0", Op::Mova),
    ("1001nnnndddddddd", "MOV.W @(DISP,PC),RN", Op::MovPcW),
    ("1101nnnndddddddd", "MOV.L @(DISP,PC),RN", Op::MovPcL),
    ("0110nnnnmmmm0000", "MOV.B @RM,RN", Op::LoadB),
    ("0110nnnnmmmm0001", "MOV.W @RM,RN", Op::LoadW),
    ("0110nnnnmmmm0010", "MOV.L @RM,RN", Op::LoadL),
    ("0010nnnnmmmm0000", "MOV.B RM,@RN", Op::StoreB),
    ("0010nnnnmmmm0001", "MOV.W RM,@RN", Op::StoreW),
    ("0010nnnnmmmm0010", "MOV.L RM,@RN", Op::StoreL),
    ("0110nnnnmmmm0100", "MOV.B @RM+,RN", Op::PopB),
    ("0110nnnnmmmm0101", "MOV.W @RM+,RN", Op::PopW),
    ("0110nnnnmmmm0110", "MOV.L @RM+,RN", Op::PopL),
    ("0010nnnnmmmm0100", "MOV.B RM,@-RN", Op::PushB),
    ("0010nnnnmmmm0101", "MOV.W RM,@-RN", Op::PushW),
    ("0010nnnnmmmm0110", "MOV.L RM,@-RN", Op::PushL),
    ("10000100mmmmdddd", "MOV.B @(DISP,RM),R0", Op::LoadDispB),
    ("10000101mmmmdddd", "MOV.W @(DISP,RM),R0", Op::LoadDispW),
    ("0101nnnnmmmmdddd", "MOV.L @(DISP,RM),RN", Op::LoadDispL),
    ("10000000nnnndddd", "MOV.B R0,@(DISP,RN)", Op::StoreDispB),
    ("10000001nnnndddd", "MOV.W R0,@(DISP,RN)", Op::StoreDispW),
    ("0001nnnnmmmmdddd", "MOV.L RM,@(DISP,RN)", Op::StoreDispL),
    ("0000nnnnmmmm1100", "MOV.B @(R0,RM),RN", Op::LoadIndexB),
    ("0000nnnnmmmm1101", "MOV.W @(R0,RM),RN", Op::LoadIndexW),
    ("0000nnnnmmmm1110", "MOV.L @(R0,RM),RN", Op::LoadIndexL),
    ("0000nnnnmmmm0100", "MOV.B RM,@(R0,RN)", Op::StoreIndexB),
    ("0000nnnnmmmm0101", "MOV.W RM,@(R0,RN)", Op::StoreIndexW),
    ("0000nnnnmmmm0110", "MOV.L RM,@(R0,RN)", Op::StoreIndexL),
    ("11000100dddddddd", "MOV.B @(DISP,GBR),R0", Op::LoadGbrB),
    ("11000101dddddddd", "MOV.W @(DISP,GBR),R0", Op::LoadGbrW),
    ("11000110dddddddd", "MOV.L @(DISP,GBR),R0", Op::LoadGbrL),
    ("11000000dddddddd", "MOV.B R0,@(DISP,GBR)", Op::StoreGbrB),
    ("11000001dddddddd", "MOV.W R0,@(DISP,GBR)", Op::StoreGbrW),
    ("11000010dddddddd", "MOV.L R0,@(DISP,GBR)", Op::StoreGbrL),
    ("0000nnnn00101001", "MOVT RN", Op::Movt),
    ("0110nnnnmmmm1000", "SWAP.B RM,RN", Op::SwapB),
    ("0110nnnnmmmm1001", "SWAP.W RM,RN", Op::SwapW),
    ("0010nnnnmmmm1101", "XTRCT RM,RN", Op::Xtrct),
    ("0011nnnnmmmm1100", "ADD RM,RN", Op::Add),
    ("0111nnnniiiiiiii", "ADD #IMM,RN", Op::AddImm),
    ("0011nnnnmmmm1110", "ADDC RM,RN", Op::Addc),
    ("0011nnnnmmmm1111", "ADDV RM,RN", Op::Addv),
    ("10001000iiiiiiii", "CMP/EQ #IMM,R0", Op::CmpEqImm),
    ("0011nnnnmmmm0000", "CMP/EQ RM,RN", Op::CmpEq),
    ("0011nnnnmmmm0010", "CMP/HS RM,RN", Op::CmpHs),
    ("0011nnnnmmmm0011", "CMP/GE RM,RN", Op::CmpGe),
    ("0011nnnnmmmm0110", "CMP/HI RM,RN", Op::CmpHi),
    ("0011nnnnmmmm0111", "CMP/GT RM,RN", Op::CmpGt),
    ("0100nnnn00010101", "CMP/PL RN", Op::CmpPl),
    ("0100nnnn00010001", "CMP/PZ RN", Op::CmpPz),
    ("0010nnnnmmmm1100", "CMP/STR RM,RN", Op::CmpStr),
    ("0010nnnnmmmm0111", "DIV0S RM,RN", Op::Div0s),
    ("0000000000011001", "DIV0U", Op::Div0u),
    ("0011nnnnmmmm0100", "DIV1 RM,RN", Op::Div1),
    ("0011nnnnmmmm1101", "DMULS.L RM,RN", Op::DmulsL),
    ("0011nnnnmmmm0101", "DMULU.L RM,RN", Op::DmuluL),
    ("0100nnnn00010000", "DT RN", Op::Dt),
    ("0110nnnnmmmm1110", "EXTS.B RM,RN", Op::ExtsB),
    ("0110nnnnmmmm1111", "EXTS.W RM,RN", Op::ExtsW),
    ("0110nnnnmmmm1100", "EXTU.B RM,RN", Op::ExtuB),
    ("0110nnnnmmmm1101", "EXTU.W RM,RN", Op::ExtuW),
    ("0000nnnnmmmm1111", "MAC.L @RM+,@RN+", Op::MacL),
    ("0100nnnnmmmm1111", "MAC.W @RM+,@RN+", Op::MacW),
    ("0000nnnnmmmm0111", "MUL.L RM,RN", Op::MulL),
    ("0010nnnnmmmm1111", "MULS.W RM,RN", Op::MulsW),
    ("0010nnnnmmmm1110", "MULU.W RM,RN", Op::MuluW),
    ("0110nnnnmmmm1011", "NEG RM,RN", Op::Neg),
    ("0110nnnnmmmm1010", "NEGC RM,RN", Op::Negc),
    ("0011nnnnmmmm1000", "SUB RM,RN", Op::Sub),
    ("0011nnnnmmmm1010", "SUBC RM,RN", Op::Subc),
    ("0011nnnnmmmm1011", "SUBV RM,RN", Op::Subv),
    ("0010nnnnmmmm1001", "AND RM,RN", Op::And),
    ("11001001iiiiiiii", "AND #IMM,R0", Op::AndImm),
    ("11001101iiiiiiii", "AND.B #IMM,@(R0,GBR)", Op::AndByte),
    ("0110nnnnmmmm0111", "NOT RM,RN", Op::Not),
    ("0010nnnnmmmm1011", "OR RM,RN", Op::Or),
    ("11001011iiiiiiii", "OR #IMM,R0", Op::OrImm),
    ("11001111iiiiiiii", "OR.B #IMM,@(R0,GBR)", Op::OrByte),
    ("0100nnnn00011011", "TAS.B @RN", Op::TasB),
    ("0010nnnnmmmm1000", "TST RM,RN", Op::Tst),
    ("11001000iiiiiiii", "TST #IMM,R0", Op::TstImm),
    ("11001100iiiiiiii", "TST.B #IMM,@(R0,GBR)", Op::TstByte),
    ("0010nnnnmmmm1010", "XOR RM,RN", Op::Xor),
    ("11001010iiiiiiii", "XOR #IMM,R0", Op::XorImm),
    ("11001110iiiiiiii", "XOR.B #IMM,@(R0,GBR)", Op::XorByte),
    ("0100nnnn00100100", "ROTCL RN", Op::Rotcl),
    ("0100nnnn00100101", "ROTCR RN", Op::Rotcr),
    ("0100nnnn00000100", "ROTL RN", Op::Rotl),
    ("0100nnnn00000101", "ROTR RN", Op::Rotr),
    ("0100nnnnmmmm1100", "SHAD RM,RN", Op::Shad),
    ("0100nnnn00100000", "SHAL RN", Op::Shal),
    ("0100nnnn00100001", "SHAR RN", Op::Shar),
    ("0100nnnnmmmm1101", "SHLD RM,RN", Op::Shld),
    ("0100nnnn00000000", "SHLL RN", Op::Shll),
    ("0100nnnn00001000", "SHLL2 RN", Op::Shll2),
    ("0100nnnn00011000", "SHLL8 RN", Op::Shll8),
    ("0100nnnn00101000", "SHLL16 RN", Op::Shll16),
    ("0100nnnn00000001", "SHLR RN", Op::Shlr),
    ("0100nnnn00001001", "SHLR2 RN", Op::Shlr2),
    ("0100nnnn00011001", "SHLR8 RN", Op::Shlr8),
    ("0100nnnn00101001", "SHLR16 RN", Op::Shlr16),
    ("10001011dddddddd", "BF LABEL", Op::Bf),
    ("10001111dddddddd", "BF/S LABEL", Op::Bfs),
    ("10001001dddddddd", "BT LABEL", Op::Bt),
    ("10001101dddddddd", "BT/S LABEL", Op::Bts),
    ("1010dddddddddddd", "BRA LABEL", Op::Bra),
    ("0000mmmm00100011", "BRAF RM", Op::Braf),
    ("1011dddddddddddd", "BSR LABEL", Op::Bsr),
    ("0000mmmm00000011", "BSRF RM", Op::Bsrf),
    ("0100mmmm00101011", "JMP @RM", Op::Jmp),
    ("0100mmmm00001011", "JSR @RM", Op::Jsr),
    ("0000000000001011", "RTS", Op::Rts),
    ("0000000000101000", "CLRMAC", Op::Clrmac),
    ("0000000001001000", "CLRS", Op::Clrs),
    ("0000000000001000", "CLRT", Op::Clrt),
    ("0100mmmm00001110", "LDC RM,SR", Op::LdcSr),
    ("0100mmmm00000111", "LDC.L @RM+,SR", Op::LdcLSr),
    ("0100mmmm00011110", "LDC RM,GBR", Op::LdcGbr),
    ("0100mmmm00010111", "LDC.L @RM+,GBR", Op::LdcLGbr),
    ("0100mmmm00101110", "LDC RM,VBR", Op::LdcVbr),
    ("0100mmmm00100111", "LDC.L @RM+,VBR", Op::LdcLVbr),
    ("0100mmmm00111110", "LDC RM,SSR", Op::LdcSsr),
    ("0100mmmm00110111", "LDC.L @RM+,SSR", Op::LdcLSsr),
    ("0100mmmm01001110", "LDC RM,SPC", Op::LdcSpc),
    ("0100mmmm01000111", "LDC.L @RM+,SPC", Op::LdcLSpc),
    ("0100mmmm11111010", "LDC RM,DBR", Op::LdcDbr),
    ("0100mmmm11110110", "LDC.L @RM+,DBR", Op::LdcLDbr),
    ("0100mmmm1nnn1110", "LDC RM,RN_BANK", Op::LdcBank),
    ("0100mmmm1nnn0111", "LDC.L @RM+,RN_BANK", Op::LdcLBank),
    ("0100mmmm00001010", "LDS RM,MACH", Op::LdsMach),
    ("0100mmmm00000110", "LDS.L @RM+,MACH", Op::LdsLMach),
    ("0100mmmm00011010", "LDS RM,MACL", Op::LdsMacl),
    ("0100mmmm00010110", "LDS.L @RM+,MACL", Op::LdsLMacl),
    ("0100mmmm00101010", "LDS RM,PR", Op::LdsPr),
    ("0100mmmm00100110", "LDS.L @RM+,PR", Op::LdsLPr),
    ("0000000000111000", "LDTLB", Op::Ldtlb),
    ("0000nnnn11000011", "MOVCA.L R0,@RN", Op::MovcaL),
    ("0000000000001001", "NOP", Op::Nop),
    ("0000nnnn10010011", "OCBI @RN", Op::Ocbi),
    ("0000nnnn10100011", "OCBP @RN", Op::Ocbp),
    ("0000nnnn10110011", "OCBWB @RN", Op::Ocbwb),
    ("0000nnnn10000011", "PREF @RN", Op::Pref),
    ("0000000000101011", "RTE", Op::Rte),
    ("0000000001011000", "SETS", Op::Sets),
    ("0000000000011000", "SETT", Op::Sett),
    ("0000000000011011", "SLEEP", Op::Sleep),
    ("0000nnnn00000010", "STC SR,RN", Op::StcSr),
    ("0100nnnn00000011", "STC.L SR,@-RN", Op::StcLSr),
    ("0000nnnn00010010", "STC GBR,RN", Op::StcGbr),
    ("0100nnnn00010011", "STC.L GBR,@-RN", Op::StcLGbr),
    ("0000nnnn00100010", "STC VBR,RN", Op::StcVbr),
    ("0100nnnn00100011", "STC.L VBR,@-RN", Op::StcLVbr),
    ("0000nnnn00111010", "STC SGR,RN", Op::StcSgr),
    ("0100nnnn00110010", "STC.L SGR,@-RN", Op::StcLSgr),
    ("0000nnnn00110010", "STC SSR,RN", Op::StcSsr),
    ("0100nnnn00110011", "STC.L SSR,@-RN", Op::StcLSsr),
    ("0000nnnn01000010", "STC SPC,RN", Op::StcSpc),
    ("0100nnnn01000011", "STC.L SPC,@-RN", Op::StcLSpc),
    ("0000nnnn11111010", "STC DBR,RN", Op::StcDbr),
    ("0100nnnn11110010", "STC.L DBR,@-RN", Op::StcLDbr),
    ("0000nnnn1mmm0010", "STC RM_BANK,RN", Op::StcBank),
    ("0100nnnn1mmm0011", "STC.L RM_BANK,@-RN", Op::StcLBank),
    ("0000nnnn00001010", "STS MACH,RN", Op::StsMach),
    ("0100nnnn00000010", "STS.L MACH,@-RN", Op::StsLMach),
    ("0000nnnn00011010", "STS MACL,RN", Op::StsMacl),
    ("0100nnnn00010010", "STS.L MACL,@-RN", Op::StsLMacl),
    ("0000nnnn00101010", "STS PR,RN", Op::StsPr),
    ("0100nnnn00100010", "STS.L PR,@-RN", Op::StsLPr),
    ("11000011iiiiiiii", "TRAPA #IMM", Op::Trapa),
    ("1111nnnnmmmm1100", "FMOV FRM,FRN", Op::Fmov),
    ("1111nnnnmmmm1000", "FMOV.S @RM,FRN", Op::FmovLoad),
    ("1111nnnnmmmm1010", "FMOV.S FRM,@RN", Op::FmovStore),
    ("1111nnnnmmmm1001", "FMOV.S @RM+,FRN", Op::FmovPop),
    ("1111nnnnmmmm1011", "FMOV.S FRM,@-RN", Op::FmovPush),
    ("1111nnnnmmmm0110", "FMOV.S @(R0,RM),FRN", Op::FmovLoadIndex),
    ("1111nnnnmmmm0111", "FMOV.S FRM,@(R0,RN)", Op::FmovStoreIndex),
    ("1111nnn0mmm01100", "FMOV DRM,DRN", Op::Fmov),
    ("1111nnn1mmm01100", "FMOV DRM,XDN", Op::Fmov),
    ("1111nnn0mmm11100", "FMOV XDM,DRN", Op::Fmov),
    ("1111nnn1mmm11100", "FMOV XDM,XDN", Op::Fmov),
    ("1111nnn0mmmm1000", "FMOV.D @RM,DRN", Op::FmovLoad),
    ("1111nnn1mmmm1000", "FMOV.D @RM,XDN", Op::FmovLoad),
    ("1111nnnnmmm01010", "FMOV.D DRM,@RN", Op::FmovStore),
    ("1111nnnnmmm11010", "FMOV.D XDM,@RN", Op::FmovStore),
    ("1111nnn0mmmm1001", "FMOV.D @RM+,DRN", Op::FmovPop),
    ("1111nnn1mmmm1001", "FMOV.D @RM+,XDN", Op::FmovPop),
    ("1111nnnnmmm01011", "FMOV.D DRM,@-RN", Op::FmovPush),
    ("1111nnnnmmm11011", "FMOV.D XDM,@-RN", Op::FmovPush),
    ("1111nnn0mmmm0110", "FMOV.D @(R0,RM),DRN", Op::FmovLoadIndex),
    ("1111nnn1mmmm0110", "FMOV.D @(R0,RM),XDN", Op::FmovLoadIndex),
    ("1111nnnnmmm00111", "FMOV.D DRM,@(R0,RN)", Op::FmovStoreIndex),
    ("1111nnnnmmm10111", "FMOV.D XDM,@(R0,RN)", Op::FmovStoreIndex),
    ("1111nnnn10001101", "FLDI0 FRN", Op::Fldi0),
    ("1111nnnn10011101", "FLDI1 FRN", Op::Fldi1),
    ("1111mmmm00011101", "FLDS FRM,FPUL", Op::Flds),
    ("1111nnnn00001101", "FSTS FPUL,FRN", Op::Fsts),
    ("1111nnnn01011101", "FABS FRN", Op::Fabs),
    ("1111nnnn01001101", "FNEG FRN", Op::Fneg),
    ("1111nnnnmmmm0000", "FADD FRM,FRN", Op::Fadd),
    ("1111nnnnmmmm0001", "FSUB FRM,FRN", Op::Fsub),
    ("1111nnnnmmmm0010", "FMUL FRM,FRN", Op::Fmul),
    ("1111nnnnmmmm1110", "FMAC FR0,FRM,FRN", Op::Fmac),
    ("1111nnnnmmmm0011", "FDIV FRM,FRN", Op::Fdiv),
    ("1111nnnn01101101", "FSQRT FRN", Op::Fsqrt),
    ("1111nnnnmmmm0100", "FCMP/EQ FRM,FRN", Op::FcmpEq),
    ("1111nnnnmmmm0101", "FCMP/GT FRM,FRN", Op::FcmpGt),
    ("1111nnnn00101101", "FLOAT FPUL,FRN", Op::Float),
    ("1111mmmm00111101", "FTRC FRM,FPUL", Op::Ftrc),
    ("1111nnmm11101101", "FIPR FVM,FVN", Op::Fipr),
    ("1111nn0111111101", "FTRV XMTRX,FVN", Op::Ftrv),
    ("1111nnn001011101", "FABS DRN", Op::Fabs),
    ("1111nnn001001101", "FNEG DRN", Op::Fneg),
    ("1111nnn0mmm00000", "FADD DRM,DRN", Op::Fadd),
    ("1111nnn0mmm00001", "FSUB DRM,DRN", Op::Fsub),
    ("1111nnn0mmm00010", "FMUL DRM,DRN", Op::Fmul),
    ("1111nnn0mmm00011", "FDIV DRM,DRN", Op::Fdiv),
    ("1111nnn001101101", "FSQRT DRN", Op::Fsqrt),
    ("1111nnn0mmm00100", "FCMP/EQ DRM,DRN", Op::FcmpEq),
    ("1111nnn0mmm00101", "FCMP/GT DRM,DRN", Op::FcmpGt),
    ("1111nnn000101101", "FLOAT FPUL,DRN", Op::Float),
    ("1111mmm000111101", "FTRC DRM,FPUL", Op::Ftrc),
    ("1111mmm010111101", "FCNVDS DRM,FPUL", Op::Fcnvds),
    ("1111nnn010101101", "FCNVSD FPUL,DRN", Op::Fcnvsd),
    ("0100mmmm01101010", "LDS RM,FPSCR", Op::LdsFpscr),
    ("0000nnnn01101010", "STS FPSCR,RN", Op::StsFpscr),
    ("0100mmmm01100110", "LDS.L @RM+,FPSCR", Op::LdsLFpscr),
    ("0100nnnn01100010", "STS.L FPSCR,@-RN", Op::StsLFpscr),
    ("0100mmmm01011010", "LDS RM,FPUL", Op::LdsFpul),
    ("0000nnnn01011010", "STS FPUL,RN", Op::StsFpul),
    ("0100mmmm01010110", "LDS.L @RM+,FPUL", Op::LdsLFpul),
    ("0100nnnn01010010", "STS.L FPUL,@-RN", Op::StsLFpul),
    ("1111101111111101", "FRCHG", Op::Frchg),
    ("1111001111111101", "FSCHG", Op::Fschg),
];

/// Fixed bits and mask of one encoding string.
fn pattern(encoding: &str) -> (u16, u16) {
    assert_eq!(encoding.len(), 16, "{encoding}");
    encoding.chars().fold((0, 0), |(bits, mask), symbol| {
        let fixed = u16::from(matches!(symbol, '0' | '1'));
        ((bits << 1) | u16::from(symbol == '1'), (mask << 1) | fixed)
    })
}

#[test]
fn every_word_matches_the_reference() {
    let mut expected = vec![Op::Illegal; 0x1_0000];
    for &(encoding, name, op) in FORMS {
        let (bits, mask) = pattern(encoding);
        for word in 0..=u16::MAX {
            if word & mask == bits {
                let slot = &mut expected[usize::from(word)];
                assert!(*slot == Op::Illegal || *slot == op, "{word:04X} {name}");
                *slot = op;
            }
        }
    }
    for word in 0..=u16::MAX {
        let op = decode::decode(word);
        if matches!(op, Op::Fsca | Op::Fsrra) {
            assert_eq!(expected[usize::from(word)], Op::Illegal, "{word:04X}");
        } else {
            assert_eq!(op, expected[usize::from(word)], "{word:04X}");
        }
    }
}

#[test]
fn fsca_and_fsrra_words() {
    for word in 0..=u16::MAX {
        let expected = if word & 0xF1FF == 0xF0FD {
            Some(Op::Fsca)
        } else if word & 0xF0FF == 0xF07D {
            Some(Op::Fsrra)
        } else {
            None
        };
        let op = decode::decode(word);
        assert_eq!(
            expected,
            matches!(op, Op::Fsca | Op::Fsrra).then_some(op),
            "{word:04X}"
        );
    }
}

/// Flags of a word that is known to be defined.
fn flags(word: u16) -> u8 {
    decode::lookup(word).expect("defined word").flags
}

#[test]
fn flags_of_representative_forms() {
    // RTE: privileged, delayed, illegal in a slot.
    assert_eq!(
        flags(0x002B),
        flag::PRIVILEGED | flag::DELAYED | flag::SLOT_ILLEGAL
    );
    // LDTLB and SLEEP are privileged; NOP has no property.
    assert_eq!(flags(0x0038), flag::PRIVILEGED);
    assert_eq!(flags(0x001B), flag::PRIVILEGED);
    assert_eq!(flags(0x0009), 0);
    // BT has no delay slot, BT/S has one.
    assert_eq!(flags(0x8900), flag::CONDITIONAL | flag::SLOT_ILLEGAL);
    assert_eq!(
        flags(0x8D00),
        flag::CONDITIONAL | flag::SLOT_ILLEGAL | flag::DELAYED
    );
    // The cache block forms use a data address.
    for word in [0x0093, 0x00A3, 0x00B3, 0x0083, 0x00C3] {
        assert_eq!(flags(word), flag::MEMORY, "{word:04X}");
    }
    // Every word of the FPU page and the FPUL/FPSCR transfers use the FPU.
    for word in (0xF000..=0xFFFF).chain([0x405A, 0x406A, 0x005A, 0x006A]) {
        if let Some(entry) = decode::lookup(word) {
            assert_ne!(entry.flags & flag::FPU, 0, "{word:04X}");
        }
    }
}

#[test]
fn operand_fields() {
    assert_eq!((decode::n(0x3A5C), decode::m(0x3A5C)), (10, 5));
    // LDC Rm,R3_BANK: 0100mmmm1nnn1110.
    assert_eq!(decode::bank(0x42BE), 3);
    assert_eq!((decode::imm8(0xE0FF), decode::simm8(0xE0FF)), (255, -1));
    assert_eq!(
        (decode::simm12(0xA7FF), decode::simm12(0xA800)),
        (2047, -2048)
    );
    assert_eq!(decode::disp4(0x534F), 15);
    // FIPR FV4,FV8 is 1111 10 01 11101101.
    assert_eq!((decode::fv_n(0xF9ED), decode::fv_m(0xF9ED)), (2, 1));
    // FADD DR6,DR10 is 1111 101 0 011 0 0000.
    assert_eq!((decode::dr_n(0xFA60), decode::dr_m(0xFA60)), (5, 3));
}

#[test]
fn pc_relative_addresses() {
    // `BRA` to itself is AFFE.
    assert_eq!(decode::branch12_target(0x8C01_0000, 0xAFFE), 0x8C01_0000);
    assert_eq!(decode::branch8_target(0x8C01_0000, 0x8BFE), 0x8C01_0000);
    assert_eq!(decode::branch8_target(0x8C01_0000, 0x897F), 0x8C01_0102);
    // The long form drops the low two bits of the address, the word form
    // does not.
    assert_eq!(decode::pc_relative_long(0x8C01_0002, 0xD001), 0x8C01_0008);
    assert_eq!(decode::pc_relative_word(0x8C01_0002, 0x9001), 0x8C01_0008);
}

/// The value of one operand letter of an encoding string.
fn field(encoding: &str, letter: char, word: u16) -> u16 {
    encoding
        .chars()
        .zip((0..16).rev())
        .filter(|&(symbol, _)| symbol == letter)
        .fold(0, |value, (_, bit)| (value << 1) | ((word >> bit) & 1))
}

/// Writes the operands of `word` into the syntax the reference prints.
fn expected_text(encoding: &str, syntax: &str, address: u32, word: u16) -> String {
    let (n, m) = (field(encoding, 'n', word), field(encoding, 'm', word));
    let disp = u32::from(field(encoding, 'd', word));
    let imm = field(encoding, 'i', word);
    let width = encoding.matches('d').count();
    let (mnemonic, operands) = syntax.split_once(' ').unwrap_or((syntax, ""));
    // The instructions that extend the sign of their immediate.
    let imm = match mnemonic {
        "MOV" | "ADD" | "CMP/EQ" => i8::from_le_bytes([imm.to_le_bytes()[0]]).to_string(),
        _ => format!("{imm:#x}"),
    };
    // MOVA has no size suffix and works on longwords.
    let scale = match mnemonic.rsplit_once('.') {
        Some((_, "B")) => 1,
        Some((_, "W")) => 2,
        _ => 4,
    };
    let sign = if width > 0 && disp >> (width - 1) == 1 {
        1 << width
    } else {
        0
    };
    let label = address.wrapping_add(4 + 2 * disp).wrapping_sub(2 * sign);
    let mut text = operands.to_string();
    for (name, value) in [
        ("LABEL", format!("{label:#010x}")),
        ("DISP", format!("{:#x}", disp * scale)),
        ("#IMM", format!("#{imm}")),
        ("XMTRX", "xmtrx".into()),
        ("FVN", format!("fv{}", 4 * n)),
        ("FVM", format!("fv{}", 4 * m)),
        ("DRN", format!("dr{}", 2 * n)),
        ("DRM", format!("dr{}", 2 * m)),
        ("XDN", format!("xd{}", 2 * n)),
        ("XDM", format!("xd{}", 2 * m)),
        ("RN", format!("r{n}")),
        ("RM", format!("r{m}")),
    ] {
        text = text.replace(name, &value);
    }
    let gap = if text.is_empty() { "" } else { " " };
    format!("{mnemonic}{gap}{text}").to_lowercase()
}

#[test]
fn disassembly_matches_the_reference_syntax() {
    let address = 0x8C01_0002;
    for &(encoding, syntax, _) in FORMS {
        let wide = ["DRN", "DRM", "XDN", "XDM"]
            .iter()
            .any(|r| syntax.contains(r));
        let transfer = syntax.starts_with("FMOV");
        let mode = FpuMode {
            double: wide && !transfer,
            pair: wide && transfer,
        };
        let (bits, mask) = pattern(encoding);
        for word in (0..=u16::MAX).filter(|word| word & mask == bits) {
            let shown = Disassembly {
                address,
                word,
                mode,
            }
            .to_string();
            assert_eq!(
                shown,
                expected_text(encoding, syntax, address, word),
                "{word:04X}"
            );
        }
    }
}

#[test]
fn disassembly_outside_the_reference() {
    let show = |word, double, pair| {
        let mode = FpuMode { double, pair };
        Disassembly {
            address: 0,
            word,
            mode,
        }
        .to_string()
    };
    assert_eq!(show(0xF4FD, false, false), "fsca fpul,dr4");
    assert_eq!(show(0xF37D, false, false), "fsrra fr3");
    assert_eq!(show(0x0000, false, false), ".word 0x0000");
    // FADD FR1,FR2 has no double precision meaning.
    assert_eq!(show(0xF210, false, true), "fadd fr1,fr2");
    assert_eq!(show(0xF210, true, false), ".word 0xf210");
}

#[test]
fn addresses_named_by_an_instruction() {
    // Long operands start from the longword that holds the instruction.
    assert_eq!(target(0x8C01_0002, 0xD102), Some(0x8C01_000C));
    assert_eq!(target(0x8C01_0002, 0xC702), Some(0x8C01_000C));
    assert_eq!(target(0x8C01_0002, 0x9102), Some(0x8C01_000A));
    assert_eq!(target(0x8C01_0002, 0xAFFE), Some(0x8C01_0002));
    assert_eq!(target(0x8C01_0002, 0x000B), None);
}
