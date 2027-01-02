// SPDX-License-Identifier: MPL-2.0
//! Instruction encodings and architectural effects (S-SH2 decoder tables).
//!
//! Patterns are hexadecimal nibbles, most significant first; see the crate
//! root header for the evidence convention and references. The `isa` module
//! executes these forms; DIV1, MAC read order and delay-slot acceptance are
//! stated at the end of this section.
//!
//! #### Instruction decoder and execution
//!
//! **Official · \[1] tables 5.3–5.8 and §6 individual instruction descriptions.** Patterns below are hexadecimal nibbles, most significant first. Lowercase n and m select registers, i and d are contiguous immediates/displacements. Within a family, parallel slash-separated lists correspond in order. A k field has only the values stated. All other words raise illegal instruction. In address expressions P is the opcode address. Register arithmetic wraps to 32 bits except where a wider intermediate is specified. Every instruction preserves S/Q/M/T unless its entry says otherwise. Normal fall-through advances two bytes. Counts are minimum issued states with zero additional waits. Stage occupancy and stalls are specified separately.
//!
//! #### Transfers (one issued state each)
//!
//! | Pattern | Mnemonic and effective operation |
//! |---|---|
//! | Enii / 6nm3 | MOV sign-extended imm8 / full Rm into Rn |
//! | 2nmk / 6nmk, k=0,1,2 | MOV.B/W/L store Rm at Rn / load at Rm into Rn |
//! | 2nmk / 6nmk, k=4,5,6 | MOV.B/W/L predecrement store / postincrement load. Store old Rm to old Rn minus size, set Rn to that address. Load from old Rm, increment Rm by size except when m=n |
//! | 0nmk / 0nmj, k=4,5,6 and j=C,D,E | MOV.B/W/L store Rm at R0+Rn / load at R0+Rm into Rn |
//! | 80nd / 81nd / 84md / 85md | MOV.B/W store R0 at Rn+scaled disp4 / load to R0 from Rm+scaled disp4 |
//! | 1nmd / 5nmd | MOV.L store Rm at Rn+4d / load to Rn from Rm+4d |
//! | C0dd/C1dd/C2dd or C4dd/C5dd/C6dd | MOV.B/W/L store R0 / load into R0 at GBR+scaled disp8 |
//! | 9ndd / Dndd / C7dd | MOV.W to Rn at B+2d / MOV.L to Rn at aligned(B)+4d / MOVA put aligned(B)+4d itself into R0 |
//! | 0n29 | MOVT zero-extends T to Rn |
//! | 6nm8 / 6nm9 | SWAP.B exchanges low two bytes of Rm preserving high half / SWAP.W exchanges halves, result to Rn |
//! | 2nmD | XTRCT into Rn with low half from old Rn high half, high half from Rm low half |
//!
//! Sizes B/W/L are 1/2/4. Scale unsigned data displacements by size. Byte/word register loads sign-extend. Stores take the low bits. B is P+4 in ordinary execution, branch destination+2 in a transferred delay slot. Align clears the low two bits.
//!
//! #### Arithmetic, multiply and divide
//!
//! | Pattern | Instruction result | States |
//! |---|---|---|
//! | 3nmC / 7nii / 3nm8 | ADD Rm / ADD sign-extended imm8 / SUB Rm into Rn | 1 |
//! | 3nmE / 3nmA / 6nmA | ADDC adds Rn+Rm+T, SUBC subtracts Rn−Rm−T, NEGC subtracts 0−Rm−T. Rn gets the low 32 bits, T gets carry for addition or borrow for subtraction | 1 |
//! | 3nmF / 3nmB / 6nmB | ADDV / SUBV set T on signed overflow of Rn ± Rm. NEG writes −Rm into Rn preserving T | 1 |
//! | 3nm0 / 88ii | CMP/EQ sets T on Rn=Rm / R0=sign-extended imm8 | 1 |
//! | 3nm2 / 3nm6 / 3nm3 / 3nm7 | CMP/HS, HI, GE, GT set T on Rn ≥, >, ≥, > Rm respectively, first pair unsigned and second signed | 1 |
//! | 4n11 / 4n15 / 2nmC | CMP/PZ or PL tests signed Rn ≥0 or >0. CMP/STR sets T if any corresponding byte pair matches | 1 |
//! | 4n10 | DT decrements Rn and sets T iff result zero | 1 |
//! | 6nmC / 6nmD / 6nmE / 6nmF | EXTU.B/W then EXTS.B/W extend low byte/word of Rm into Rn | 1 |
//! | 0019 / 2nm7 / 3nm4 | DIV0U clears M,Q,T. DIV0S sets Q=sign(Rn), M=sign(Rm), T=Q xor M. DIV1 performs one step below | 1 |
//! | 2nmE / 2nmF | MULU.W / MULS.W multiply low halfwords unsigned / signed, placing product in MACL | 1–3 |
//! | 0nm7 / 3nm5 / 3nmD | MUL.L writes low product to MACL. DMULU.L / DMULS.L write unsigned / signed 64-bit product to MACH:MACL | 2–4 |
//! | 4nmF / 0nmF | MAC.W / MAC.L multiply two signed memory operands and accumulate. Read order and aliasing are specified below | 3 (W paired 2, L paired 2–4) |
//!
//! DIV1: shift Rn left one inserting old T. If old Q=M subtract the divisor from this intermediate, otherwise add the divisor. Let e be unsigned borrow for subtraction or carry for addition. New Q is old Rn bit 31 xor e xor M. T becomes (new Q=M), M stays unchanged. \[1] §6.19's operation reads the divisor register after the shift when m=n.
//!
//! MAC with S=0 adds to the full accumulator modulo 2^64. With S=1, MAC.L saturates MACH:MACL to the signed 48-bit range H'FFFF800000000000 through H'00007FFFFFFFFFFF. That range is the \[1] §6.29 prose. The operation listing in the same section is not normative: it omits a semicolon, it names `fnLm` where it declared `fnLmL`, and on negative saturation it assigns MACH = H'00008000, which is not the stated minimum. Implement the prose endpoints. MAC.W with S=1 saturates signed MACL at H'80000000 through H'7FFFFFFF. \[1] §6.31 prose says word overflow sets MACH bit 0, while the SH-2 operation labels that flag write as SH-1 only. Keep that bit a hypothesis (U-0182).
//!
//! Both MAC forms read the long or word at Rn, add the operand size to Rn, read at Rm, then add the operand size to Rm (\[1] §§6.29, 6.31). When n=m the second read uses the incremented address and both adds apply, so the one register advances by twice the operand size. Post-increment MOV is the instruction that suppresses the second update when m=n. MAC does not. Physical bus order and result availability remain U-0045.
//!
//! #### Logic and shifts
//!
//! | Pattern | Operation | States |
//! |---|---|---|
//! | 2nm8/9/A/B (last nibble varies) | TST sets T iff (Rn AND Rm)=0. AND/XOR/OR combine Rm into Rn | 1 |
//! | C8ii/C9ii/CAii/CBii | Same four operations with zero-extended imm8 and R0 | 1 |
//! | CCii/CDii/CEii/CFii | Same four with immediate and byte at GBR+R0. TST.B only reads, other three read then write | 3 |
//! | 6nm7 | NOT complements Rm into Rn | 1 |
//! | 4n1B | TAS.B locks read/modify/write at Rn, sets T iff original byte zero and writes byte OR 0x80 | 4 |
//! | 4n00/4n20/4n01/4n21 | SHLL/SHAL/SHLR/SHAR shift Rn one bit, set T to shifted-out bit. SHAR replicates sign, others insert zero | 1 |
//! | 4n04/4n05/4n24/4n25 | ROTL/ROTR/ROTCL/ROTCR rotate left/right. C forms insert old T, other forms wrap outgoing bit. All write outgoing bit to T | 1 |
//! | 4n08/4n18/4n28 or 4n09/4n19/4n29 | SHLL2/8/16 or SHLR2/8/16, zero fill and preserve T | 1 |
//!
//! #### Control transfers and system
//!
//! | Pattern | Operation | States |
//! |---|---|---|
//! | 89dd/8Bdd or 8Ddd/8Fdd | BT/BF or BT/S/BF/S take P+4+2×signed disp8 on T=1/0 respectively. /S executes slot before transfer | 3/1 taken/untaken, /S 2/1 |
//! | Addd/Bddd | BRA/BSR to P+4+2×signed disp12 | 2 |
//! | 0m23/0m03 | BRAF/BSRF to P+4+Rm | 2 |
//! | 4m2B/4m0B/000B | JMP/JSR to Rm, RTS to PR | 2 |
//! | 002B | RTE reads new PC from SP then SR from SP+4, advances SP by 8, applies SR mask, executes slot and transfers | 4 |
//! | C3ii | TRAPA saves SR then P+2, loads PC from VBR+4×unsigned imm8 | 8 |
//! | 0008/0018/0028/0009/001B | CLRT/SETT write T=0/1, CLRMAC clears both accumulator halves, NOP, SLEEP | 1 except SLEEP 3 |
//! | 4mkE/4mk7, k=0,1,2 | LDC Rm / LDC.L @Rm+ into SR/GBR/VBR | 1 / 3 |
//! | 0nk2/4nk3, k=0,1,2 | STC into Rn / STC.L to @−Rn from SR/GBR/VBR | 1 / 2 |
//! | 4mkA/4mk6, k=0,1,2 | LDS Rm / LDS.L @Rm+ into MACH/MACL/PR | 1 / 1 |
//! | 0nkA/4nk2, k=0,1,2 | STS into Rn / STS.L to @−Rn from MACH/MACL/PR | 1 / 1 |
//!
//! BRA, BSR, BRAF, BSRF, JMP, JSR, RTS and RTE all execute one slot. Calls write P+4 to PR. Latch the target before executing the slot even if it changes the source register or PR. The operation listings disagree with the descriptions and the examples, and an implementer must not "correct" the results above to match the listings. BRAF and BSRF listings add Rm to the instruction address and omit +4. BSR's listing stores the instruction address in PR. \[1] §§6.9–6.11 descriptions and the worked examples put both the branch destination and PR at the address of the instruction after the slot, which is P+4 plus the displacement or Rm.
//!
//! Longword system transfers adjust their pointer by four. An actual delay slot rejects, before the slot instruction executes, every branch in the tables above (plain BT and BF included), RTE, TRAPA, and any undefined slot word. That set is \[2] table 4.9. \[2] §4.6.1 and table 4.10 are the acceptance rules: a delayed branch and the following instruction are consecutive, and neither an address error nor an interrupt is accepted between them; after LDC, STC, LDS, STS and their .L forms, an interrupt is not accepted and an address error is. An untaken ordinary BT or BF has no slot. The BF/S and BT/S operation listings call `Delay_Slot` only when the condition is taken, while §4.6.1 does not condition on T. Whether an untaken BT/S or BF/S creates a slot is U-0183. Taken and sequential fetch paths are \[1] §7 figures 7.79–81.
//!
//! Manual citations: \[1] P (SH-1/SH-2 Programming Manual), \[2] H (SH7604 Hardware
//! Manual), \[3] S (Sega MAR-32-R4); the numbered reference list is in the crate
//! root header (`crates/top-sh7604/src/lib.rs`). Board-specific bus behaviour
//! owned by the 32X system is in `crates/top-core/src/x32/mod.rs` and its
//! sibling module headers.

/// Decoded SH-2 opcode forms, grouped into contiguous dispatch ranges for
/// [`crate::master::Sh7604::stretch`] (`Illegal` stays last for `FORMS`).
#[derive(Clone, Copy, Debug)]
#[repr(u8)]
pub enum Instruction {
    // Register-only forms (0..=LAST_REGISTER).
    MovImm,
    Mov,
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
    Hi,
    Ge,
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
    Div1,
    Tst,
    And,
    Xor,
    Or,
    Not,
    Tsti,
    Andi,
    Xori,
    Ori,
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
    Clrt,
    Sett,
    Nop,
    // Branch forms (LAST_REGISTER + 1..=LAST_BRANCH).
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
    // Load forms (LAST_BRANCH + 1..=LAST_LOAD).
    LoadB,
    LoadW,
    LoadL,
    PopB,
    PopW,
    PopL,
    LoadIndexB,
    LoadIndexW,
    LoadIndexL,
    LoadDispB,
    LoadDispW,
    LoadDispL,
    LoadGlobalB,
    LoadGlobalW,
    LoadGlobalL,
    LoadPcW,
    LoadPcL,
    // Internal forms without interrupt deferral (from FIRST_INTERNAL).
    Mulu,
    Muls,
    Mul,
    Dmulu,
    Dmuls,
    Clrmac,
    // Internal system-register transfers (..=LAST_INTERNAL).
    StcSr,
    StcGbr,
    StcVbr,
    StsPr,
    StsMach,
    StsMacl,
    LdcGbr,
    LdcVbr,
    LdsPr,
    LdsMach,
    LdsMacl,
    // Store forms (LAST_INTERNAL + 1..=LAST_STORE).
    StoreB,
    StoreW,
    StoreL,
    PushB,
    PushW,
    PushL,
    StoreIndexB,
    StoreIndexW,
    StoreIndexL,
    StoreDispB,
    StoreDispW,
    StoreDispL,
    StoreGlobalB,
    StoreGlobalW,
    StoreGlobalL,
    // Forms that load SR (LAST_STORE + 1..=LAST_STATUS). They leave a stretch,
    // because a new SR can unmask a sampled level.
    LdcSr,
    PopSr,
    // Forms with one or two operands outside the ranges above, and MOVA
    // (LAST_STATUS + 1..=LAST_HELD).
    PopGbr,
    PopVbr,
    PushSr,
    PushGbr,
    PushVbr,
    PopMach,
    PopMacl,
    PopPr,
    PushMach,
    PushMacl,
    PushPr,
    Mova,
    Macw,
    Macl,
    TstByte,
    AndByte,
    XorByte,
    OrByte,
    // The other forms that leave a stretch (> LAST_HELD): TAS locks the bus,
    // and the rest enter an exception or sleep.
    Tas,
    Rte,
    Trapa,
    Sleep,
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
#[inline]
#[must_use]
pub const fn decode(word: u16) -> Instruction {
    TABLE[word as usize]
}
/// Contiguous `Instruction as u8` bounds used by stretches to classify
/// decoded opcodes without a second lookup table.
pub(crate) mod range {
    use super::Instruction as I;

    pub const LAST_REGISTER: u8 = I::Nop as u8;
    pub const LAST_BRANCH: u8 = I::Rts as u8;
    pub const LAST_LOAD: u8 = I::LoadPcL as u8;
    pub const FIRST_INTERNAL: u8 = I::Mulu as u8;
    pub const LAST_INTERNAL: u8 = I::LdsMacl as u8;
    pub const LAST_STORE: u8 = I::StoreGlobalL as u8;
    pub const LAST_STATUS: u8 = I::PopSr as u8;
    pub const LAST_HELD: u8 = I::OrByte as u8;
}

/// Facts the Play dispatch asks about every instruction, one bit each.
pub(crate) mod class {
    pub const REGISTER: u8 = 1;
    pub const BRANCH: u8 = 2;
    pub const LOAD: u8 = 4;
    pub const STORE: u8 = 8;
    pub const SYSTEM_TRANSFER: u8 = 16;
    pub const INTERNAL: u8 = 32;
}

const fn class_of(op: Instruction) -> u8 {
    let mut bits = 0;
    if crate::isa::register_only(op) {
        bits |= class::REGISTER;
    }
    if crate::isa::branch(op) {
        bits |= class::BRANCH;
    }
    if crate::isa::Load::decode(op).is_some() {
        bits |= class::LOAD;
    }
    if crate::isa::store(op) {
        bits |= class::STORE;
    }
    if system_transfer(op) {
        bits |= class::SYSTEM_TRANSFER;
    }
    if crate::isa::internal(op) {
        bits |= class::INTERNAL;
    }
    bits
}

// Every decoded instruction appears in TABLE, so walking the words fills
// every row that a lookup can reach and verifies the stretch ranges.
static CLASS: [u8; 256] = {
    assert!(range::LAST_LOAD + 1 == range::FIRST_INTERNAL);
    assert!(Instruction::LdcSr as u8 == range::LAST_STORE + 1);
    assert!(Instruction::PopSr as u8 == range::LAST_STORE + 2);
    let mut rows = [0; 256];
    let mut i = 0;
    while i < TABLE.len() {
        let op = TABLE[i];
        let code = op as u8;
        let kind = class_of(op);
        assert!((code <= range::LAST_REGISTER) == (kind & class::REGISTER != 0));
        assert!(
            (code > range::LAST_REGISTER && code <= range::LAST_BRANCH)
                == (kind & class::BRANCH != 0)
        );
        assert!(
            (code > range::LAST_BRANCH && code <= range::LAST_LOAD) == (kind & class::LOAD != 0)
        );
        assert!(
            (code >= range::FIRST_INTERNAL && code <= range::LAST_INTERNAL)
                == (kind & class::INTERNAL != 0)
        );
        assert!(
            (code > range::LAST_INTERNAL && code <= range::LAST_STORE)
                == (kind & class::STORE != 0)
        );
        rows[code as usize] = kind;
        i += 1;
    }
    rows
};

#[inline]
pub(crate) const fn classes(op: Instruction) -> u8 {
    CLASS[op as usize]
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

#[cfg(test)]
mod class_tests {
    use super::*;

    #[test]
    fn class_rows_answer_the_same_as_their_predicates() {
        for word in 0..=u16::MAX {
            let op = decode(word);
            let kind = classes(op);
            assert_eq!(kind, class_of(op), "{word:04x}");
            let code = op as u8;
            assert_eq!(
                code <= range::LAST_REGISTER,
                kind & class::REGISTER != 0,
                "{word:04x}"
            );
            assert_eq!(
                code > range::LAST_REGISTER && code <= range::LAST_BRANCH,
                kind & class::BRANCH != 0,
                "{word:04x}"
            );
            assert_eq!(
                code > range::LAST_BRANCH && code <= range::LAST_LOAD,
                kind & class::LOAD != 0,
                "{word:04x}"
            );
            assert_eq!(
                (range::FIRST_INTERNAL..=range::LAST_INTERNAL).contains(&code),
                kind & class::INTERNAL != 0,
                "{word:04x}"
            );
            assert_eq!(
                code > range::LAST_INTERNAL && code <= range::LAST_STORE,
                kind & class::STORE != 0,
                "{word:04x}"
            );
        }
    }

    /// A stretch relies on this: no bus access, no exception, no new delay
    /// slot, and the interrupt mask it was admitted with.
    #[test]
    fn internal_forms_retire_at_once_and_keep_the_status_register() {
        use crate::isa::{Action, IsaHypotheses, Registers};
        let isa = IsaHypotheses {
            macw_overflow_flag: false,
            reverse_mac_bus: false,
            untaken_slot: false,
        };
        for word in 0..=u16::MAX {
            let op = decode(word);
            if classes(op) & class::INTERNAL == 0 {
                continue;
            }
            for slot in [None, Some(0x0600_0100)] {
                let mut regs = Registers {
                    r: [0x8123_4567; 16],
                    pc: 0x0600_0000,
                    sr: 0x51,
                    pr: 1,
                    gbr: 2,
                    vbr: 3,
                    mach: 4,
                    macl: 5,
                };
                let action = regs.execute_decoded(op, word, slot, 0, [0; 2], isa);
                let expected_slots = match op {
                    Instruction::Mul | Instruction::Dmulu | Instruction::Dmuls => 2,
                    _ => 1,
                };
                assert!(
                    matches!(
                        action,
                        Action::Retire {
                            slot_target: None,
                            slots,
                        } if slots == expected_slots
                    ),
                    "{word:04x}"
                );
                assert_eq!(regs.sr, 0x51, "{word:04x}");
                assert_eq!(regs.pc, slot.unwrap_or(0x0600_0002), "{word:04x}");
            }
        }
    }
}
