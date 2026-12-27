// SPDX-License-Identifier: MPL-2.0
//! The timing table against tables 8.1 to 8.3 of the hardware manual and
//! `docs/research/dc/sh4-timing.tsv`.

use std::collections::{BTreeMap, BTreeSet};

use top_sh7750::Confidence;
use top_sh7750::decode::{ENTRIES, Op};
use top_sh7750::timing::{self, Group, PAIRING_MATRIX, TIMING_TABLE, TimingEntry};

use Group::{Br, Co, Ex, Fe, Ls, Mt};

/// Table 8.3 in its order: instruction, group, issue rate and latency as
/// printed. The notes below it explain the forms of the latency.
#[rustfmt::skip]
const TABLE: &[(&str, Op, Group, u8, &str)] = &[
    ("EXTS.B RM,RN", Op::ExtsB, Ex, 1, "1"),
    ("EXTS.W RM,RN", Op::ExtsW, Ex, 1, "1"),
    ("EXTU.B RM,RN", Op::ExtuB, Ex, 1, "1"),
    ("EXTU.W RM,RN", Op::ExtuW, Ex, 1, "1"),
    ("MOV RM,RN", Op::Mov, Mt, 1, "0"),
    ("MOV #IMM,RN", Op::MovImm, Ex, 1, "1"),
    ("MOVA @(DISP,PC),R0", Op::Mova, Ex, 1, "1"),
    ("MOV.W @(DISP,PC),RN", Op::MovPcW, Ls, 1, "2"),
    ("MOV.L @(DISP,PC),RN", Op::MovPcL, Ls, 1, "2"),
    ("MOV.B @RM,RN", Op::LoadB, Ls, 1, "2"),
    ("MOV.W @RM,RN", Op::LoadW, Ls, 1, "2"),
    ("MOV.L @RM,RN", Op::LoadL, Ls, 1, "2"),
    ("MOV.B @RM+,RN", Op::PopB, Ls, 1, "1/2"),
    ("MOV.W @RM+,RN", Op::PopW, Ls, 1, "1/2"),
    ("MOV.L @RM+,RN", Op::PopL, Ls, 1, "1/2"),
    ("MOV.B @(DISP,RM),R0", Op::LoadDispB, Ls, 1, "2"),
    ("MOV.W @(DISP,RM),R0", Op::LoadDispW, Ls, 1, "2"),
    ("MOV.L @(DISP,RM),RN", Op::LoadDispL, Ls, 1, "2"),
    ("MOV.B @(R0,RM),RN", Op::LoadIndexB, Ls, 1, "2"),
    ("MOV.W @(R0,RM),RN", Op::LoadIndexW, Ls, 1, "2"),
    ("MOV.L @(R0,RM),RN", Op::LoadIndexL, Ls, 1, "2"),
    ("MOV.B @(DISP,GBR),R0", Op::LoadGbrB, Ls, 1, "2"),
    ("MOV.W @(DISP,GBR),R0", Op::LoadGbrW, Ls, 1, "2"),
    ("MOV.L @(DISP,GBR),R0", Op::LoadGbrL, Ls, 1, "2"),
    ("MOV.B RM,@RN", Op::StoreB, Ls, 1, "1"),
    ("MOV.W RM,@RN", Op::StoreW, Ls, 1, "1"),
    ("MOV.L RM,@RN", Op::StoreL, Ls, 1, "1"),
    ("MOV.B RM,@-RN", Op::PushB, Ls, 1, "1/1"),
    ("MOV.W RM,@-RN", Op::PushW, Ls, 1, "1/1"),
    ("MOV.L RM,@-RN", Op::PushL, Ls, 1, "1/1"),
    ("MOV.B R0,@(DISP,RN)", Op::StoreDispB, Ls, 1, "1"),
    ("MOV.W R0,@(DISP,RN)", Op::StoreDispW, Ls, 1, "1"),
    ("MOV.L RM,@(DISP,RN)", Op::StoreDispL, Ls, 1, "1"),
    ("MOV.B RM,@(R0,RN)", Op::StoreIndexB, Ls, 1, "1"),
    ("MOV.W RM,@(R0,RN)", Op::StoreIndexW, Ls, 1, "1"),
    ("MOV.L RM,@(R0,RN)", Op::StoreIndexL, Ls, 1, "1"),
    ("MOV.B R0,@(DISP,GBR)", Op::StoreGbrB, Ls, 1, "1"),
    ("MOV.W R0,@(DISP,GBR)", Op::StoreGbrW, Ls, 1, "1"),
    ("MOV.L R0,@(DISP,GBR)", Op::StoreGbrL, Ls, 1, "1"),
    ("MOVCA.L R0,@RN", Op::MovcaL, Ls, 1, "3-7"),
    ("MOVT RN", Op::Movt, Ex, 1, "1"),
    ("OCBI @RN", Op::Ocbi, Ls, 1, "1-2"),
    ("OCBP @RN", Op::Ocbp, Ls, 1, "1-5"),
    ("OCBWB @RN", Op::Ocbwb, Ls, 1, "1-5"),
    ("PREF @RN", Op::Pref, Ls, 1, "1"),
    ("SWAP.B RM,RN", Op::SwapB, Ex, 1, "1"),
    ("SWAP.W RM,RN", Op::SwapW, Ex, 1, "1"),
    ("XTRCT RM,RN", Op::Xtrct, Ex, 1, "1"),
    ("ADD RM,RN", Op::Add, Ex, 1, "1"),
    ("ADD #IMM,RN", Op::AddImm, Ex, 1, "1"),
    ("ADDC RM,RN", Op::Addc, Ex, 1, "1"),
    ("ADDV RM,RN", Op::Addv, Ex, 1, "1"),
    ("CMP/EQ #IMM,R0", Op::CmpEqImm, Mt, 1, "1"),
    ("CMP/EQ RM,RN", Op::CmpEq, Mt, 1, "1"),
    ("CMP/GE RM,RN", Op::CmpGe, Mt, 1, "1"),
    ("CMP/GT RM,RN", Op::CmpGt, Mt, 1, "1"),
    ("CMP/HI RM,RN", Op::CmpHi, Mt, 1, "1"),
    ("CMP/HS RM,RN", Op::CmpHs, Mt, 1, "1"),
    ("CMP/PL RN", Op::CmpPl, Mt, 1, "1"),
    ("CMP/PZ RN", Op::CmpPz, Mt, 1, "1"),
    ("CMP/STR RM,RN", Op::CmpStr, Mt, 1, "1"),
    ("DIV0S RM,RN", Op::Div0s, Ex, 1, "1"),
    ("DIV0U", Op::Div0u, Ex, 1, "1"),
    ("DIV1 RM,RN", Op::Div1, Ex, 1, "1"),
    ("DMULS.L RM,RN", Op::DmulsL, Co, 2, "4/4"),
    ("DMULU.L RM,RN", Op::DmuluL, Co, 2, "4/4"),
    ("DT RN", Op::Dt, Ex, 1, "1"),
    ("MAC.L @RM+,@RN+", Op::MacL, Co, 2, "2/2/4/4"),
    ("MAC.W @RM+,@RN+", Op::MacW, Co, 2, "2/2/4/4"),
    ("MUL.L RM,RN", Op::MulL, Co, 2, "4/4"),
    ("MULS.W RM,RN", Op::MulsW, Co, 2, "4/4"),
    ("MULU.W RM,RN", Op::MuluW, Co, 2, "4/4"),
    ("NEG RM,RN", Op::Neg, Ex, 1, "1"),
    ("NEGC RM,RN", Op::Negc, Ex, 1, "1"),
    ("SUB RM,RN", Op::Sub, Ex, 1, "1"),
    ("SUBC RM,RN", Op::Subc, Ex, 1, "1"),
    ("SUBV RM,RN", Op::Subv, Ex, 1, "1"),
    ("AND RM,RN", Op::And, Ex, 1, "1"),
    ("AND #IMM,R0", Op::AndImm, Ex, 1, "1"),
    ("AND.B #IMM,@(R0,GBR)", Op::AndByte, Co, 4, "4"),
    ("NOT RM,RN", Op::Not, Ex, 1, "1"),
    ("OR RM,RN", Op::Or, Ex, 1, "1"),
    ("OR #IMM,R0", Op::OrImm, Ex, 1, "1"),
    ("OR.B #IMM,@(R0,GBR)", Op::OrByte, Co, 4, "4"),
    ("TAS.B @RN", Op::TasB, Co, 5, "5"),
    ("TST RM,RN", Op::Tst, Mt, 1, "1"),
    ("TST #IMM,R0", Op::TstImm, Mt, 1, "1"),
    ("TST.B #IMM,@(R0,GBR)", Op::TstByte, Co, 3, "3"),
    ("XOR RM,RN", Op::Xor, Ex, 1, "1"),
    ("XOR #IMM,R0", Op::XorImm, Ex, 1, "1"),
    ("XOR.B #IMM,@(R0,GBR)", Op::XorByte, Co, 4, "4"),
    ("ROTL RN", Op::Rotl, Ex, 1, "1"),
    ("ROTR RN", Op::Rotr, Ex, 1, "1"),
    ("ROTCL RN", Op::Rotcl, Ex, 1, "1"),
    ("ROTCR RN", Op::Rotcr, Ex, 1, "1"),
    ("SHAD RM,RN", Op::Shad, Ex, 1, "1"),
    ("SHAL RN", Op::Shal, Ex, 1, "1"),
    ("SHAR RN", Op::Shar, Ex, 1, "1"),
    ("SHLD RM,RN", Op::Shld, Ex, 1, "1"),
    ("SHLL RN", Op::Shll, Ex, 1, "1"),
    ("SHLL2 RN", Op::Shll2, Ex, 1, "1"),
    ("SHLL8 RN", Op::Shll8, Ex, 1, "1"),
    ("SHLL16 RN", Op::Shll16, Ex, 1, "1"),
    ("SHLR RN", Op::Shlr, Ex, 1, "1"),
    ("SHLR2 RN", Op::Shlr2, Ex, 1, "1"),
    ("SHLR8 RN", Op::Shlr8, Ex, 1, "1"),
    ("SHLR16 RN", Op::Shlr16, Ex, 1, "1"),
    ("BF DISP", Op::Bf, Br, 1, "2 (or 1)"),
    ("BF/S DISP", Op::Bfs, Br, 1, "2 (or 1)"),
    ("BT DISP", Op::Bt, Br, 1, "2 (or 1)"),
    ("BT/S DISP", Op::Bts, Br, 1, "2 (or 1)"),
    ("BRA DISP", Op::Bra, Br, 1, "2"),
    ("BRAF RN", Op::Braf, Co, 2, "3"),
    ("BSR DISP", Op::Bsr, Br, 1, "2"),
    ("BSRF RN", Op::Bsrf, Co, 2, "3"),
    ("JMP @RN", Op::Jmp, Co, 2, "3"),
    ("JSR @RN", Op::Jsr, Co, 2, "3"),
    ("RTS", Op::Rts, Co, 2, "3"),
    ("NOP", Op::Nop, Mt, 1, "0"),
    ("CLRMAC", Op::Clrmac, Co, 1, "3"),
    ("CLRS", Op::Clrs, Co, 1, "1"),
    ("CLRT", Op::Clrt, Mt, 1, "1"),
    ("SETS", Op::Sets, Co, 1, "1"),
    ("SETT", Op::Sett, Mt, 1, "1"),
    ("TRAPA #IMM", Op::Trapa, Co, 7, "7"),
    ("RTE", Op::Rte, Co, 5, "5"),
    ("SLEEP", Op::Sleep, Co, 4, "4"),
    ("LDTLB", Op::Ldtlb, Co, 1, "1"),
    ("LDC RM,DBR", Op::LdcDbr, Co, 1, "3"),
    ("LDC RM,GBR", Op::LdcGbr, Co, 3, "3"),
    ("LDC RM,RN_BANK", Op::LdcBank, Co, 1, "3"),
    ("LDC RM,SR", Op::LdcSr, Co, 4, "4"),
    ("LDC RM,SSR", Op::LdcSsr, Co, 1, "3"),
    ("LDC RM,SPC", Op::LdcSpc, Co, 1, "3"),
    ("LDC RM,VBR", Op::LdcVbr, Co, 1, "3"),
    ("LDC.L @RM+,DBR", Op::LdcLDbr, Co, 1, "1/3"),
    ("LDC.L @RM+,GBR", Op::LdcLGbr, Co, 3, "3/3"),
    ("LDC.L @RM+,RN_BANK", Op::LdcLBank, Co, 1, "1/3"),
    ("LDC.L @RM+,SR", Op::LdcLSr, Co, 4, "4/4"),
    ("LDC.L @RM+,SSR", Op::LdcLSsr, Co, 1, "1/3"),
    ("LDC.L @RM+,SPC", Op::LdcLSpc, Co, 1, "1/3"),
    ("LDC.L @RM+,VBR", Op::LdcLVbr, Co, 1, "1/3"),
    ("LDS RM,MACH", Op::LdsMach, Co, 1, "3"),
    ("LDS RM,MACL", Op::LdsMacl, Co, 1, "3"),
    ("LDS RM,PR", Op::LdsPr, Co, 2, "3"),
    ("LDS.L @RM+,MACH", Op::LdsLMach, Co, 1, "1/3"),
    ("LDS.L @RM+,MACL", Op::LdsLMacl, Co, 1, "1/3"),
    ("LDS.L @RM+,PR", Op::LdsLPr, Co, 2, "2/3"),
    ("STC DBR,RN", Op::StcDbr, Co, 2, "2"),
    ("STC SGR,RN", Op::StcSgr, Co, 3, "3"),
    ("STC GBR,RN", Op::StcGbr, Co, 2, "2"),
    ("STC RN_BANK,RN", Op::StcBank, Co, 2, "2"),
    ("STC SR,RN", Op::StcSr, Co, 2, "2"),
    ("STC SSR,RN", Op::StcSsr, Co, 2, "2"),
    ("STC SPC,RN", Op::StcSpc, Co, 2, "2"),
    ("STC VBR,RN", Op::StcVbr, Co, 2, "2"),
    ("STC.L DBR,@-RN", Op::StcLDbr, Co, 2, "2/2"),
    ("STC.L SGR,@-RN", Op::StcLSgr, Co, 3, "3/3"),
    ("STC.L GBR,@-RN", Op::StcLGbr, Co, 2, "2/2"),
    ("STC.L RN_BANK,@-RN", Op::StcLBank, Co, 2, "2/2"),
    ("STC.L SR,@-RN", Op::StcLSr, Co, 2, "2/2"),
    ("STC.L SSR,@-RN", Op::StcLSsr, Co, 2, "2/2"),
    ("STC.L SPC,@-RN", Op::StcLSpc, Co, 2, "2/2"),
    ("STC.L VBR,@-RN", Op::StcLVbr, Co, 2, "2/2"),
    ("STS MACH,RN", Op::StsMach, Co, 1, "3"),
    ("STS MACL,RN", Op::StsMacl, Co, 1, "3"),
    ("STS PR,RN", Op::StsPr, Co, 2, "2"),
    ("STS.L MACH,@-RN", Op::StsLMach, Co, 1, "1/1"),
    ("STS.L MACL,@-RN", Op::StsLMacl, Co, 1, "1/1"),
    ("STS.L PR,@-RN", Op::StsLPr, Co, 2, "2/2"),
    ("FLDI0 FRN", Op::Fldi0, Ls, 1, "0"),
    ("FLDI1 FRN", Op::Fldi1, Ls, 1, "0"),
    ("FMOV FRM,FRN", Op::Fmov, Ls, 1, "0"),
    ("FMOV.S @RM,FRN", Op::FmovLoad, Ls, 1, "2"),
    ("FMOV.S @RM+,FRN", Op::FmovPop, Ls, 1, "1/2"),
    ("FMOV.S @(R0,RM),FRN", Op::FmovLoadIndex, Ls, 1, "2"),
    ("FMOV.S FRM,@RN", Op::FmovStore, Ls, 1, "1"),
    ("FMOV.S FRM,@-RN", Op::FmovPush, Ls, 1, "1/1"),
    ("FMOV.S FRM,@(R0,RN)", Op::FmovStoreIndex, Ls, 1, "1"),
    ("FLDS FRM,FPUL", Op::Flds, Ls, 1, "0"),
    ("FSTS FPUL,FRN", Op::Fsts, Ls, 1, "0"),
    ("FABS FRN", Op::Fabs, Ls, 1, "0"),
    ("FADD FRM,FRN", Op::Fadd, Fe, 1, "3/4"),
    ("FCMP/EQ FRM,FRN", Op::FcmpEq, Fe, 1, "2/4"),
    ("FCMP/GT FRM,FRN", Op::FcmpGt, Fe, 1, "2/4"),
    ("FDIV FRM,FRN", Op::Fdiv, Fe, 1, "12/13"),
    ("FLOAT FPUL,FRN", Op::Float, Fe, 1, "3/4"),
    ("FMAC FR0,FRM,FRN", Op::Fmac, Fe, 1, "3/4"),
    ("FMUL FRM,FRN", Op::Fmul, Fe, 1, "3/4"),
    ("FNEG FRN", Op::Fneg, Ls, 1, "0"),
    ("FSQRT FRN", Op::Fsqrt, Fe, 1, "11/12"),
    ("FSUB FRM,FRN", Op::Fsub, Fe, 1, "3/4"),
    ("FTRC FRM,FPUL", Op::Ftrc, Fe, 1, "3/4"),
    ("FMOV DRM,DRN", Op::Fmov, Ls, 1, "0"),
    ("FMOV @RM,DRN", Op::FmovLoad, Ls, 1, "2"),
    ("FMOV @RM+,DRN", Op::FmovPop, Ls, 1, "1/2"),
    ("FMOV @(R0,RM),DRN", Op::FmovLoadIndex, Ls, 1, "2"),
    ("FMOV DRM,@RN", Op::FmovStore, Ls, 1, "1"),
    ("FMOV DRM,@-RN", Op::FmovPush, Ls, 1, "1/1"),
    ("FMOV DRM,@(R0,RN)", Op::FmovStoreIndex, Ls, 1, "1"),
    ("FABS DRN", Op::Fabs, Ls, 1, "0"),
    ("FADD DRM,DRN", Op::Fadd, Fe, 1, "(7, 8)/9"),
    ("FCMP/EQ DRM,DRN", Op::FcmpEq, Co, 2, "3/5"),
    ("FCMP/GT DRM,DRN", Op::FcmpGt, Co, 2, "3/5"),
    ("FCNVDS DRM,FPUL", Op::Fcnvds, Fe, 1, "4/5"),
    ("FCNVSD FPUL,DRN", Op::Fcnvsd, Fe, 1, "(3, 4)/5"),
    ("FDIV DRM,DRN", Op::Fdiv, Fe, 1, "(24, 25)/26"),
    ("FLOAT FPUL,DRN", Op::Float, Fe, 1, "(3, 4)/5"),
    ("FMUL DRM,DRN", Op::Fmul, Fe, 1, "(7, 8)/9"),
    ("FNEG DRN", Op::Fneg, Ls, 1, "0"),
    ("FSQRT DRN", Op::Fsqrt, Fe, 1, "(23, 24)/25"),
    ("FSUB DRM,DRN", Op::Fsub, Fe, 1, "(7, 8)/9"),
    ("FTRC DRM,FPUL", Op::Ftrc, Fe, 1, "4/5"),
    ("LDS RM,FPUL", Op::LdsFpul, Ls, 1, "1"),
    ("LDS RM,FPSCR", Op::LdsFpscr, Co, 1, "4"),
    ("LDS.L @RM+,FPUL", Op::LdsLFpul, Co, 1, "1/2"),
    ("LDS.L @RM+,FPSCR", Op::LdsLFpscr, Co, 1, "1/4"),
    ("STS FPUL,RN", Op::StsFpul, Ls, 1, "3"),
    ("STS FPSCR,RN", Op::StsFpscr, Co, 1, "3"),
    ("STS.L FPUL,@-RN", Op::StsLFpul, Co, 1, "1/1"),
    ("STS.L FPSCR,@-RN", Op::StsLFpscr, Co, 1, "1/1"),
    ("FMOV DRM,XDN", Op::Fmov, Ls, 1, "0"),
    ("FMOV XDM,DRN", Op::Fmov, Ls, 1, "0"),
    ("FMOV XDM,XDN", Op::Fmov, Ls, 1, "0"),
    ("FMOV @RM,XDN", Op::FmovLoad, Ls, 1, "2"),
    ("FMOV @RM+,XDN", Op::FmovPop, Ls, 1, "1/2"),
    ("FMOV @(R0,RM),XDN", Op::FmovLoadIndex, Ls, 1, "2"),
    ("FMOV XDM,@RN", Op::FmovStore, Ls, 1, "1"),
    ("FMOV XDM,@-RM", Op::FmovPush, Ls, 1, "1/1"),
    ("FMOV XDM,@(R0,RN)", Op::FmovStoreIndex, Ls, 1, "1"),
    ("FIPR FVM,FVN", Op::Fipr, Fe, 1, "4/5"),
    ("FRCHG", Op::Frchg, Fe, 1, "1/4"),
    ("FSCHG", Op::Fschg, Fe, 1, "1/4"),
    ("FTRV XMTRX,FVN", Op::Ftrv, Fe, 1, "(5, 5, 6, 7)/8"),
];

/// The latency of the slowest register without FPSCR, and the shortest one of
/// a range.
fn latency(op: Op, group: Group, printed: &str) -> u8 {
    let compare = matches!(op, Op::FcmpEq | Op::FcmpGt);
    // Floating-point arithmetic has FPSCR as its last figure.
    let registers = match printed.rsplit_once('/') {
        Some((registers, _)) if group == Fe || compare => registers,
        _ => printed,
    };
    registers
        .split(['/', ','])
        .map(|part| {
            let digits: String = part
                .chars()
                .skip_while(|symbol| !symbol.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().unwrap_or(0)
        })
        .max()
        .unwrap_or(0)
}

#[test]
fn table_of_the_manual() {
    assert_eq!(TABLE.len(), 234);
    for &(name, op, group, issue, printed) in TABLE {
        let double = name.contains("DR");
        let timing = timing::of(op, double).expect(name);
        assert_eq!(
            (timing.group, timing.issue, timing.latency),
            (group, issue, latency(op, group, printed)),
            "{name}"
        );
    }
}

#[test]
fn every_operation_is_in_the_table() {
    for entry in ENTRIES {
        let listed = TABLE.iter().any(|row| row.1 == entry.op);
        let unlisted = matches!(entry.op, Op::Fsca | Op::Fsrra);
        assert_eq!(listed, !unlisted, "{:?}", entry.op);
        assert_eq!(timing::of(entry.op, false).is_some(), listed);
        assert_eq!(timing::of(entry.op, true).is_some(), listed);
    }
    assert_eq!(timing::of(Op::Illegal, false), None);
}

#[test]
fn pairs_of_the_manual() {
    let rows = ["OOOOOX", "OXOOOX", "OOXOOX", "OOOXOX", "OOOOXX", "XXXXXX"];
    for (first, row) in Group::ALL.into_iter().zip(rows) {
        for (second, cell) in Group::ALL.into_iter().zip(row.chars()) {
            assert_eq!(
                first.pairs_with(second),
                cell == 'O',
                "{first:?} {second:?}"
            );
            assert_eq!(
                PAIRING_MATRIX[first.index()][second.index()],
                cell == 'O',
                "{first:?} {second:?}"
            );
        }
    }
}

#[test]
fn pairing_matrix_symmetry_and_group_rules() {
    for (expected_index, group) in Group::ALL.into_iter().enumerate() {
        assert_eq!(group.index(), expected_index);
    }
    for first in Group::ALL {
        for second in Group::ALL {
            assert_eq!(
                PAIRING_MATRIX[first.index()][second.index()],
                PAIRING_MATRIX[second.index()][first.index()],
                "pairing matrix must be symmetric for {first:?} and {second:?}"
            );
            assert_eq!(
                first.pairs_with(second),
                second.pairs_with(first),
                "pairs_with must be symmetric for {first:?} and {second:?}"
            );
        }
    }
    // MT pairs with every group except CO (including itself); CO pairs with none.
    for other in Group::ALL {
        assert_eq!(Mt.pairs_with(other), other != Co, "MT with {other:?}");
        assert!(!Co.pairs_with(other), "CO with {other:?}");
    }
    // EX, BR, LS and FE cannot self-pair, and pair with any distinct group among them.
    let single_unit = [Ex, Br, Ls, Fe];
    for first in single_unit {
        assert!(!first.pairs_with(first), "{first:?} must not self-pair");
        for second in single_unit {
            if first != second {
                assert!(
                    first.pairs_with(second),
                    "{first:?} should pair with {second:?}"
                );
            }
        }
    }
}

#[test]
fn timing_table_completeness_and_invariants() {
    assert_eq!(TIMING_TABLE.len(), ENTRIES.len());
    let mut seen_ops = BTreeSet::new();
    let mut unknown_ops = Vec::new();
    for row in TIMING_TABLE {
        assert_ne!(row.op, Op::Illegal);
        assert!(
            seen_ops.insert(row.op as u8),
            "duplicate Op {:?} in TIMING_TABLE",
            row.op
        );
        assert_eq!(timing::entry(row.op), Some(row));
        assert_eq!(timing::of(row.op, false), row.single);
        assert_eq!(timing::of(row.op, true), row.double.or(row.single));
        assert!(!row.source.is_empty(), "missing citation for {:?}", row.op);

        if let Some(single) = row.single {
            assert_eq!(row.confidence, Confidence::Official, "{:?}", row.op);
            assert!(single.issue >= 1, "{:?}", row.op);
            let min = row.latency_min.expect("latency_min");
            let max = row.latency_max.expect("latency_max");
            assert!(
                min <= single.latency && single.latency <= max,
                "{:?}",
                row.op
            );
            let pattern = row.pattern_single.expect("pattern_single");
            assert!((1..=43).contains(&pattern), "{:?}", row.op);
            if let Some(double) = row.double {
                assert!(double.issue >= 1, "{:?} double", row.op);
                let dpat = row.pattern_double.expect("pattern_double");
                assert!((1..=43).contains(&dpat), "{:?} double", row.op);
                assert!(row.fpscr_latency_double.is_some(), "{:?} double", row.op);
            }
        } else {
            assert_eq!(row.confidence, Confidence::Unknown, "{:?}", row.op);
            assert_eq!(row.source, "U-5204", "{:?}", row.op);
            assert!(row.double.is_none(), "{:?}", row.op);
            assert!(row.pattern_single.is_none(), "{:?}", row.op);
            unknown_ops.push(row.op);
        }
    }
    assert_eq!(unknown_ops, [Op::Fsca, Op::Fsrra]);
    for entry in ENTRIES {
        assert!(
            seen_ops.contains(&(entry.op as u8)),
            "decoded Op {:?} missing from TIMING_TABLE",
            entry.op
        );
    }
    assert_eq!(timing::entry(Op::Illegal), None);
}

const TIMING_TSV: &str = include_str!("../../../docs/research/dc/sh4-timing.tsv");

fn parse_group(text: &str) -> Group {
    match text {
        "MT" => Mt,
        "EX" => Ex,
        "BR" => Br,
        "LS" => Ls,
        "FE" => Fe,
        "CO" => Co,
        other => panic!("unexpected group {other}"),
    }
}

fn parse_tsv_latency(op: Op, group: Group, text: &str) -> (u8, u8, u8, Option<u8>) {
    let compare = matches!(op, Op::FcmpEq | Op::FcmpGt);
    let (reg_part, fpscr) = match text.rsplit_once('/') {
        Some((reg, fpscr_str)) if group == Fe || compare => {
            (reg, Some(fpscr_str.parse::<u8>().expect("fpscr latency")))
        }
        _ => (text, None),
    };
    if let Some((taken, zero)) = reg_part.split_once('|') {
        let primary = taken.parse::<u8>().expect("branch taken latency");
        let min = zero.parse::<u8>().expect("branch zero-disp latency");
        return (primary, min, primary, fpscr);
    }
    if let Some((lo, hi)) = reg_part.split_once('-') {
        let min = lo.parse::<u8>().expect("range min");
        let max = hi.parse::<u8>().expect("range max");
        return (min, min, max, fpscr);
    }
    let primary = reg_part
        .split(['/', ','])
        .map(|part| part.parse::<u8>().expect("latency integer"))
        .max()
        .expect("non-empty latency");
    (primary, primary, primary, fpscr)
}

fn verify_tsv_row(cols: &[&str], entry: &TimingEntry, decode_pattern: u16, decode_mask: u16) {
    let (op_name, mode, value_str, mask_str) = (cols[0], cols[2], cols[3], cols[4]);
    let (group_str, issue_str, latency_str, pattern_str) = (cols[5], cols[6], cols[7], cols[8]);
    let (timing_ref, confidence_str) = (cols[11], cols[12]);

    let value = u16::from_str_radix(value_str.trim_start_matches("0x"), 16).expect("hex value");
    let mask = u16::from_str_radix(mask_str.trim_start_matches("0x"), 16).expect("hex mask");
    assert_eq!(value & !mask, 0, "{op_name} value bits outside mask");
    assert_eq!(
        mask & decode_mask,
        decode_mask,
        "{op_name} mask must refine decode mask"
    );
    assert_eq!(
        value & decode_mask,
        decode_pattern,
        "{op_name} value must match decode pattern"
    );

    if confidence_str == "unknown" {
        assert_eq!(entry.confidence, Confidence::Unknown, "{op_name}");
        assert_eq!(entry.single, None, "{op_name}");
        assert_eq!(entry.source, timing_ref, "{op_name}");
        return;
    }

    assert_eq!(confidence_str, "official", "{op_name}");
    assert_eq!(entry.confidence, Confidence::Official, "{op_name}");

    let group = parse_group(group_str);
    let issue = issue_str.parse::<u8>().expect("issue");
    let pattern = pattern_str.parse::<u8>().expect("pattern");
    let (lat, lmin, lmax, fpscr) = parse_tsv_latency(entry.op, group, latency_str);

    let use_double = mode == "PR1" && entry.double.is_some();
    let expected = if use_double {
        entry.double.expect("double timing")
    } else {
        entry.single.expect("single timing")
    };
    assert_eq!(
        (expected.group, expected.issue, expected.latency),
        (group, issue, lat),
        "{op_name} ({mode})"
    );
    if !use_double {
        assert_eq!(entry.latency_min, Some(lmin), "{op_name}");
        assert_eq!(entry.latency_max, Some(lmax), "{op_name}");
    }
    let expected_pattern = if use_double {
        entry.pattern_double
    } else {
        entry.pattern_single
    };
    assert_eq!(expected_pattern, Some(pattern), "{op_name} ({mode})");
    let expected_fpscr = if use_double {
        entry.fpscr_latency_double
    } else {
        entry.fpscr_latency_single
    };
    assert_eq!(expected_fpscr, fpscr, "{op_name} ({mode})");

    let row_tag = timing_ref
        .split_whitespace()
        .next_back()
        .expect("row tag in timing_ref");
    assert!(
        entry.source.contains(row_tag),
        "{op_name}: {row_tag} missing from {}",
        entry.source
    );
}

#[test]
fn timing_table_matches_research_tsv() {
    let by_name: BTreeMap<String, (Op, u16, u16)> = ENTRIES
        .iter()
        .map(|entry| {
            (
                format!("{:?}", entry.op),
                (entry.op, entry.pattern, entry.mask),
            )
        })
        .collect();
    assert_eq!(by_name.len(), ENTRIES.len());

    let mut lines = TIMING_TSV.lines();
    assert_eq!(
        lines.next(),
        Some(
            "op\tform\tmode\tvalue\tmask\tgroup\tissue\tlatency\tpattern\tlocks\tencoding_ref\ttiming_ref\tconfidence"
        )
    );

    let mut row_count = 0usize;
    let mut covered_ops = BTreeSet::new();
    for line in lines {
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 13, "malformed row: {line}");
        let &(op, decode_pattern, decode_mask) = by_name
            .get(cols[0])
            .unwrap_or_else(|| panic!("unknown op in TSV: {}", cols[0]));
        let entry = timing::entry(op).expect("timing entry");
        verify_tsv_row(&cols, entry, decode_pattern, decode_mask);
        covered_ops.insert(op as u8);
        row_count += 1;
    }

    assert_eq!(row_count, 236);
    assert_eq!(covered_ops.len(), ENTRIES.len());
}
