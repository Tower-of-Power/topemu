// SPDX-License-Identifier: MPL-2.0
//! Instruction encodings from S-SH2, tables 5.3–5.8.
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum Instruction {
    MovImm,
    Mov,
    StoreB,
    StoreW,
    StoreL,
    LoadB,
    LoadW,
    LoadL,
    PushB,
    PushW,
    PushL,
    PopB,
    PopW,
    PopL,
    StoreIndexB,
    StoreIndexW,
    StoreIndexL,
    LoadIndexB,
    LoadIndexW,
    LoadIndexL,
    StoreDispB,
    StoreDispW,
    LoadDispB,
    LoadDispW,
    StoreDispL,
    LoadDispL,
    StoreGlobalB,
    StoreGlobalW,
    StoreGlobalL,
    LoadGlobalB,
    LoadGlobalW,
    LoadGlobalL,
    LoadPcW,
    LoadPcL,
    Mova,
    Movt,
    SwapB,
    SwapW,
    Xtrct,
    Add,
    AddImm,
    Sub,
    Addc,
    Addv,
    Subc,
    Subv,
    Negc,
    Neg,
    Eq,
    EqImm,
    Hs,
    Ge,
    Div1,
    Dmulu,
    Hi,
    Gt,
    Pz,
    Pl,
    Str,
    Dt,
    Extub,
    Extuw,
    Extsb,
    Extsw,
    Div0u,
    Div0s,
    Mulu,
    Muls,
    Mul,
    Dmuls,
    Macw,
    Macl,
    Tst,
    And,
    Xor,
    Or,
    Tsti,
    Andi,
    Xori,
    Ori,
    TstByte,
    AndByte,
    XorByte,
    OrByte,
    Not,
    Tas,
    Shll,
    Shlr,
    Shal,
    Shar,
    Rotl,
    Rotr,
    Rotcl,
    Rotcr,
    Shll2,
    Shlr2,
    Shll8,
    Shlr8,
    Shll16,
    Shlr16,
    Bt,
    Bf,
    Bts,
    Bfs,
    Bra,
    Bsr,
    Braf,
    Bsrf,
    Jmp,
    Jsr,
    Rts,
    Rte,
    Trapa,
    Clrt,
    Sett,
    Clrmac,
    Nop,
    Sleep,
    LdcSr,
    LdcGbr,
    LdcVbr,
    PopSr,
    PopGbr,
    PopVbr,
    StcSr,
    StcGbr,
    StcVbr,
    PushSr,
    PushGbr,
    PushVbr,
    LdsMach,
    LdsMacl,
    LdsPr,
    PopMach,
    PopMacl,
    PopPr,
    StsMach,
    StsMacl,
    StsPr,
    PushMach,
    PushMacl,
    PushPr,
    Illegal,
}
#[allow(clippy::too_many_lines)]
const fn classify(word: u16) -> Instruction {
    match word & 0xf000 {
        0xe000 => return Instruction::MovImm,
        0x1000 => return Instruction::StoreDispL,
        0x5000 => return Instruction::LoadDispL,
        0x9000 => return Instruction::LoadPcW,
        0xd000 => return Instruction::LoadPcL,
        0x7000 => return Instruction::AddImm,
        0xa000 => return Instruction::Bra,
        0xb000 => return Instruction::Bsr,
        _ => {}
    }
    match word & 0xf00f {
        0x6003 => return Instruction::Mov,
        0x2000 => return Instruction::StoreB,
        0x2001 => return Instruction::StoreW,
        0x2002 => return Instruction::StoreL,
        0x6000 => return Instruction::LoadB,
        0x6001 => return Instruction::LoadW,
        0x6002 => return Instruction::LoadL,
        0x2004 => return Instruction::PushB,
        0x2005 => return Instruction::PushW,
        0x2006 => return Instruction::PushL,
        0x6004 => return Instruction::PopB,
        0x6005 => return Instruction::PopW,
        0x6006 => return Instruction::PopL,
        0x0004 => return Instruction::StoreIndexB,
        0x0005 => return Instruction::StoreIndexW,
        0x0006 => return Instruction::StoreIndexL,
        0x000c => return Instruction::LoadIndexB,
        0x000d => return Instruction::LoadIndexW,
        0x000e => return Instruction::LoadIndexL,
        0x6008 => return Instruction::SwapB,
        0x6009 => return Instruction::SwapW,
        0x200d => return Instruction::Xtrct,
        0x300c => return Instruction::Add,
        0x3008 => return Instruction::Sub,
        0x300e => return Instruction::Addc,
        0x300f => return Instruction::Addv,
        0x300a => return Instruction::Subc,
        0x300b => return Instruction::Subv,
        0x600a => return Instruction::Negc,
        0x600b => return Instruction::Neg,
        0x3000 => return Instruction::Eq,
        0x3002 => return Instruction::Hs,
        0x3003 => return Instruction::Ge,
        0x3004 => return Instruction::Div1,
        0x3005 => return Instruction::Dmulu,
        0x3006 => return Instruction::Hi,
        0x3007 => return Instruction::Gt,
        0x200c => return Instruction::Str,
        0x600c => return Instruction::Extub,
        0x600d => return Instruction::Extuw,
        0x600e => return Instruction::Extsb,
        0x600f => return Instruction::Extsw,
        0x2007 => return Instruction::Div0s,
        0x200e => return Instruction::Mulu,
        0x200f => return Instruction::Muls,
        0x0007 => return Instruction::Mul,
        0x300d => return Instruction::Dmuls,
        0x400f => return Instruction::Macw,
        0x000f => return Instruction::Macl,
        0x2008 => return Instruction::Tst,
        0x2009 => return Instruction::And,
        0x200a => return Instruction::Xor,
        0x200b => return Instruction::Or,
        0x6007 => return Instruction::Not,
        _ => {}
    }
    match word & 0xf0ff {
        0x0029 => return Instruction::Movt,
        0x4011 => return Instruction::Pz,
        0x4015 => return Instruction::Pl,
        0x4010 => return Instruction::Dt,
        0x401b => return Instruction::Tas,
        0x4000 => return Instruction::Shll,
        0x4001 => return Instruction::Shlr,
        0x4020 => return Instruction::Shal,
        0x4021 => return Instruction::Shar,
        0x4004 => return Instruction::Rotl,
        0x4005 => return Instruction::Rotr,
        0x4024 => return Instruction::Rotcl,
        0x4025 => return Instruction::Rotcr,
        0x4008 => return Instruction::Shll2,
        0x4009 => return Instruction::Shlr2,
        0x4018 => return Instruction::Shll8,
        0x4019 => return Instruction::Shlr8,
        0x4028 => return Instruction::Shll16,
        0x4029 => return Instruction::Shlr16,
        0x0023 => return Instruction::Braf,
        0x0003 => return Instruction::Bsrf,
        0x402b => return Instruction::Jmp,
        0x400b => return Instruction::Jsr,
        0x400e => return Instruction::LdcSr,
        0x401e => return Instruction::LdcGbr,
        0x402e => return Instruction::LdcVbr,
        0x4007 => return Instruction::PopSr,
        0x4017 => return Instruction::PopGbr,
        0x4027 => return Instruction::PopVbr,
        0x0002 => return Instruction::StcSr,
        0x0012 => return Instruction::StcGbr,
        0x0022 => return Instruction::StcVbr,
        0x4003 => return Instruction::PushSr,
        0x4013 => return Instruction::PushGbr,
        0x4023 => return Instruction::PushVbr,
        0x400a => return Instruction::LdsMach,
        0x401a => return Instruction::LdsMacl,
        0x402a => return Instruction::LdsPr,
        0x4006 => return Instruction::PopMach,
        0x4016 => return Instruction::PopMacl,
        0x4026 => return Instruction::PopPr,
        0x000a => return Instruction::StsMach,
        0x001a => return Instruction::StsMacl,
        0x002a => return Instruction::StsPr,
        0x4002 => return Instruction::PushMach,
        0x4012 => return Instruction::PushMacl,
        0x4022 => return Instruction::PushPr,
        _ => {}
    }
    match word & 0xff00 {
        0x8000 => return Instruction::StoreDispB,
        0x8100 => return Instruction::StoreDispW,
        0x8400 => return Instruction::LoadDispB,
        0x8500 => return Instruction::LoadDispW,
        0xc000 => return Instruction::StoreGlobalB,
        0xc100 => return Instruction::StoreGlobalW,
        0xc200 => return Instruction::StoreGlobalL,
        0xc400 => return Instruction::LoadGlobalB,
        0xc500 => return Instruction::LoadGlobalW,
        0xc600 => return Instruction::LoadGlobalL,
        0xc700 => return Instruction::Mova,
        0x8800 => return Instruction::EqImm,
        0xc800 => return Instruction::Tsti,
        0xc900 => return Instruction::Andi,
        0xca00 => return Instruction::Xori,
        0xcb00 => return Instruction::Ori,
        0xcc00 => return Instruction::TstByte,
        0xcd00 => return Instruction::AndByte,
        0xce00 => return Instruction::XorByte,
        0xcf00 => return Instruction::OrByte,
        0x8900 => return Instruction::Bt,
        0x8b00 => return Instruction::Bf,
        0x8d00 => return Instruction::Bts,
        0x8f00 => return Instruction::Bfs,
        0xc300 => return Instruction::Trapa,
        _ => {}
    }
    match word {
        0x0019 => return Instruction::Div0u,
        0x000b => return Instruction::Rts,
        0x002b => return Instruction::Rte,
        0x0008 => return Instruction::Clrt,
        0x0018 => return Instruction::Sett,
        0x0028 => return Instruction::Clrmac,
        0x0009 => return Instruction::Nop,
        0x001b => return Instruction::Sleep,
        _ => {}
    }
    Instruction::Illegal
}
#[allow(clippy::large_stack_arrays)] // Built during constant evaluation.
const fn table() -> [Instruction; 65536] {
    let mut words = [Instruction::Illegal; 65536];
    let mut i = 0_u16;
    loop {
        words[i as usize] = classify(i);
        if i == u16::MAX {
            break;
        }
        i += 1;
    }
    words
}
static TABLE: [Instruction; 65536] = table();
const _: () = assert!(core::mem::size_of_val(&TABLE) == 64 * 1024);
#[must_use]
pub const fn decode(word: u16) -> Instruction {
    TABLE[word as usize]
}
pub(crate) const fn system_transfer(op: Instruction) -> bool {
    matches!(
        op,
        Instruction::StcSr
            | Instruction::StcGbr
            | Instruction::StcVbr
            | Instruction::PushSr
            | Instruction::PushGbr
            | Instruction::PushVbr
            | Instruction::StsPr
            | Instruction::StsMach
            | Instruction::StsMacl
            | Instruction::PushPr
            | Instruction::PushMach
            | Instruction::PushMacl
            | Instruction::LdcSr
            | Instruction::LdcGbr
            | Instruction::LdcVbr
            | Instruction::PopSr
            | Instruction::PopGbr
            | Instruction::PopVbr
            | Instruction::LdsPr
            | Instruction::LdsMach
            | Instruction::LdsMacl
            | Instruction::PopPr
            | Instruction::PopMach
            | Instruction::PopMacl
    )
}

pub(crate) const fn product(op: Instruction) -> bool {
    use Instruction as I;
    matches!(
        op,
        I::Mulu | I::Muls | I::Mul | I::Dmulu | I::Dmuls | I::Macw | I::Macl
    )
}
