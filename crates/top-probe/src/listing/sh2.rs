// SPDX-License-Identifier: MPL-2.0
//! SH-2 disassembly and static PC-relative references.
//!
//! 1. MOV.W scales by two and sign-extends. MOV.L and MOVA align the base
//!    down to a longword before adding the displacement scaled by four.
//! 2. A transferred slot uses the latched destination plus two in place
//!    of PC plus four. An unresolved transfer leaves the reference unknown.
//!    A listing cannot decide the T bit for BT/S or BF/S (see U-0183).
//!
//! References (official): SH-1/SH-2 Programming Manual, tables 5.3–5.8
//! and §6, as summarized in `crates/top-sh7604/src/decode.rs:24-29,71-85`.

use alloc::{format, string::String};
use top_core::sh2_decode::{Instruction, decode};

/// Context of the first word. An independent entry is ordinary even when
/// the preceding halfword happens to encode a delayed branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Context {
    Ordinary,
    Transferred(u32),
    Unresolved,
}

/// A prediction from the listing, never evidence of a CPU read. A missing
/// literal value means at least one byte was unavailable in backing storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Target {
    Branch(u32),
    Address(u32),
    Word { address: u32, value: Option<u32> },
    Long { address: u32, value: Option<u32> },
}

#[derive(Debug, Eq, PartialEq)]
pub struct Row {
    pub pc: u32,
    pub bytes: [u8; 2],
    pub instruction: String,
    pub target: Option<Target>,
}

/// Walk consecutive words, stopping at an incomplete opcode. Both callbacks
/// must be side-effect free. Supply a storage-only view for literals, returning
/// `None` for ports, holes or any byte the board cannot safely inspect.
pub fn listing(
    start: u32,
    rows: usize,
    mut context: Context,
    opcode: impl Fn(u32) -> Option<u8>,
    storage: impl Fn(u32) -> Option<u8>,
) -> impl Iterator<Item = Row> {
    (0..rows).map_while(move |i| {
        let pc = start.checked_add(u32::try_from(i).ok()?.checked_mul(2)?)?;
        let bytes = [opcode(pc)?, opcode(pc.checked_add(1)?)?];
        let word = u16::from_be_bytes(bytes);
        let op = decode(word);
        let base = match context {
            Context::Ordinary => Some(pc.wrapping_add(4)),
            Context::Transferred(destination) => Some(destination.wrapping_add(2)),
            Context::Unresolved => None,
        };
        let branch = branch_address(pc, word, op);
        let target = match op {
            Instruction::LoadPcW | Instruction::LoadPcL | Instruction::Mova => {
                base.map(|base| literal(base, word, op, &storage))
            }
            _ if context == Context::Ordinary => branch.map(Target::Branch),
            _ => None,
        };
        // A branch in a slot is illegal and cannot establish another slot.
        context = match (context, op) {
            (Context::Ordinary, Instruction::Bra | Instruction::Bsr) => {
                Context::Transferred(branch?)
            }
            (
                Context::Ordinary,
                Instruction::Bts
                | Instruction::Bfs
                | Instruction::Braf
                | Instruction::Bsrf
                | Instruction::Jmp
                | Instruction::Jsr
                | Instruction::Rts
                | Instruction::Rte,
            ) => Context::Unresolved,
            _ => Context::Ordinary,
        };
        Some(Row {
            pc,
            bytes,
            instruction: format_instruction(word, op, branch),
            target,
        })
    })
}

fn literal(base: u32, word: u16, op: Instruction, peek: impl Fn(u32) -> Option<u8>) -> Target {
    let displacement = u32::from(word & 0xff);
    let half = |address: u32| Some([peek(address)?, peek(address.checked_add(1)?)?]);
    if matches!(op, Instruction::LoadPcW) {
        let address = base.wrapping_add(2 * displacement);
        let value = half(address)
            .map(|bytes| u32::from_ne_bytes(i32::from(i16::from_be_bytes(bytes)).to_ne_bytes()));
        return Target::Word { address, value };
    }
    let address = (base & !3).wrapping_add(4 * displacement);
    if matches!(op, Instruction::Mova) {
        return Target::Address(address);
    }
    let value = half(address).and_then(|[a, b]| {
        let [c, d] = half(address + 2)?;
        Some(u32::from_be_bytes([a, b, c, d]))
    });
    Target::Long { address, value }
}

pub(crate) fn branch_address(pc: u32, word: u16, op: Instruction) -> Option<u32> {
    let displacement = match op {
        Instruction::Bra | Instruction::Bsr => i16::from_ne_bytes((word << 4).to_ne_bytes()) >> 4,
        Instruction::Bt | Instruction::Bf | Instruction::Bts | Instruction::Bfs => {
            i16::from(i8::from_ne_bytes([word.to_le_bytes()[0]]))
        }
        _ => return None,
    };
    Some(
        pc.wrapping_add(4)
            .wrapping_add_signed(2 * i32::from(displacement)),
    )
}

/// Format captured instruction bytes without consulting current memory.
#[must_use]
pub fn instruction(pc: u32, word: u16) -> String {
    let op = decode(word);
    format_instruction(word, op, branch_address(pc, word, op))
}

/// Whether the operand is a distance from the PC. BRAF and BSRF take theirs
/// from a register, so their text holds at any address.
pub(crate) fn pc_relative(word: u16) -> bool {
    matches!(
        decode(word),
        Instruction::LoadPcW
            | Instruction::LoadPcL
            | Instruction::Mova
            | Instruction::Bt
            | Instruction::Bf
            | Instruction::Bts
            | Instruction::Bfs
            | Instruction::Bra
            | Instruction::Bsr
    )
}

#[allow(clippy::too_many_lines)]
fn format_instruction(word: u16, op: Instruction, branch: Option<u32>) -> String {
    let n = (word >> 8) & 15;
    let m = (word >> 4) & 15;
    let imm = word.to_le_bytes()[0];
    let signed = i8::from_ne_bytes([imm]);
    let d4 = word & 15;
    let (w4, l4) = (2 * d4, 4 * d4);
    let (word_disp, long_disp) = (2 * u16::from(imm), 4 * u16::from(imm));
    let target = branch.unwrap_or_default();
    match op {
        Instruction::Nop => "nop".into(),
        Instruction::Rts => "rts".into(),
        Instruction::Rte => "rte".into(),
        Instruction::Sleep => "sleep".into(),
        Instruction::Clrt => "clrt".into(),
        Instruction::Sett => "sett".into(),
        Instruction::Clrmac => "clrmac".into(),
        Instruction::Div0u => "div0u".into(),
        Instruction::Mov => format!("mov r{m},r{n}"),
        Instruction::Add => format!("add r{m},r{n}"),
        Instruction::Sub => format!("sub r{m},r{n}"),
        Instruction::Addc => format!("addc r{m},r{n}"),
        Instruction::Addv => format!("addv r{m},r{n}"),
        Instruction::Subc => format!("subc r{m},r{n}"),
        Instruction::Subv => format!("subv r{m},r{n}"),
        Instruction::Negc => format!("negc r{m},r{n}"),
        Instruction::Neg => format!("neg r{m},r{n}"),
        Instruction::Div1 => format!("div1 r{m},r{n}"),
        Instruction::Not => format!("not r{m},r{n}"),
        Instruction::Xtrct => format!("xtrct r{m},r{n}"),
        Instruction::Div0s => format!("div0s r{m},r{n}"),
        Instruction::Tst => format!("tst r{m},r{n}"),
        Instruction::And => format!("and r{m},r{n}"),
        Instruction::Or => format!("or r{m},r{n}"),
        Instruction::Xor => format!("xor r{m},r{n}"),
        Instruction::SwapB => format!("swap.b r{m},r{n}"),
        Instruction::SwapW => format!("swap.w r{m},r{n}"),
        Instruction::Dmulu => format!("dmulu.l r{m},r{n}"),
        Instruction::Dmuls => format!("dmuls.l r{m},r{n}"),
        Instruction::Mulu => format!("mulu.w r{m},r{n}"),
        Instruction::Muls => format!("muls.w r{m},r{n}"),
        Instruction::Mul => format!("mul.l r{m},r{n}"),
        Instruction::Extub => format!("extu.b r{m},r{n}"),
        Instruction::Extuw => format!("extu.w r{m},r{n}"),
        Instruction::Extsb => format!("exts.b r{m},r{n}"),
        Instruction::Extsw => format!("exts.w r{m},r{n}"),
        Instruction::Eq => format!("cmp/eq r{m},r{n}"),
        Instruction::Hs => format!("cmp/hs r{m},r{n}"),
        Instruction::Ge => format!("cmp/ge r{m},r{n}"),
        Instruction::Hi => format!("cmp/hi r{m},r{n}"),
        Instruction::Gt => format!("cmp/gt r{m},r{n}"),
        Instruction::Str => format!("cmp/str r{m},r{n}"),
        Instruction::Movt => format!("movt r{n}"),
        Instruction::Pz => format!("cmp/pz r{n}"),
        Instruction::Pl => format!("cmp/pl r{n}"),
        Instruction::Dt => format!("dt r{n}"),
        Instruction::Shll => format!("shll r{n}"),
        Instruction::Shlr => format!("shlr r{n}"),
        Instruction::Shal => format!("shal r{n}"),
        Instruction::Shar => format!("shar r{n}"),
        Instruction::Rotl => format!("rotl r{n}"),
        Instruction::Rotr => format!("rotr r{n}"),
        Instruction::Rotcl => format!("rotcl r{n}"),
        Instruction::Rotcr => format!("rotcr r{n}"),
        Instruction::Shll2 => format!("shll2 r{n}"),
        Instruction::Shlr2 => format!("shlr2 r{n}"),
        Instruction::Shll8 => format!("shll8 r{n}"),
        Instruction::Shlr8 => format!("shlr8 r{n}"),
        Instruction::Shll16 => format!("shll16 r{n}"),
        Instruction::Shlr16 => format!("shlr16 r{n}"),
        Instruction::Braf => format!("braf r{n}"),
        Instruction::Bsrf => format!("bsrf r{n}"),
        Instruction::Tas => format!("tas.b @r{n}"),
        Instruction::Jmp => format!("jmp @r{n}"),
        Instruction::Jsr => format!("jsr @r{n}"),
        Instruction::Trapa => format!("trapa #{imm}"),
        Instruction::AddImm => format!("add #{signed},r{n}"),
        Instruction::MovImm => format!("mov #{signed},r{n}"),
        Instruction::EqImm => format!("cmp/eq #{signed},r0"),
        Instruction::Macw => format!("mac.w @r{m}+,@r{n}+"),
        Instruction::Macl => format!("mac.l @r{m}+,@r{n}+"),
        Instruction::Bra => format!("bra {target:#010x}"),
        Instruction::Bsr => format!("bsr {target:#010x}"),
        Instruction::LoadPcW => format!("mov.w @({word_disp},pc),r{n}"),
        Instruction::LoadPcL => format!("mov.l @({long_disp},pc),r{n}"),
        Instruction::Mova => format!("mova @({long_disp},pc),r0"),
        Instruction::Bt => format!("bt {target:#010x}"),
        Instruction::Bf => format!("bf {target:#010x}"),
        Instruction::Bts => format!("bt/s {target:#010x}"),
        Instruction::Bfs => format!("bf/s {target:#010x}"),
        Instruction::Tsti => format!("tst #{imm},r0"),
        Instruction::Andi => format!("and #{imm},r0"),
        Instruction::Xori => format!("xor #{imm},r0"),
        Instruction::Ori => format!("or #{imm},r0"),
        Instruction::TstByte => format!("tst.b #{imm},@(r0,gbr)"),
        Instruction::AndByte => format!("and.b #{imm},@(r0,gbr)"),
        Instruction::XorByte => format!("xor.b #{imm},@(r0,gbr)"),
        Instruction::OrByte => format!("or.b #{imm},@(r0,gbr)"),
        Instruction::StoreB => format!("mov.b r{m},@r{n}"),
        Instruction::StoreW => format!("mov.w r{m},@r{n}"),
        Instruction::StoreL => format!("mov.l r{m},@r{n}"),
        Instruction::LoadB => format!("mov.b @r{m},r{n}"),
        Instruction::LoadW => format!("mov.w @r{m},r{n}"),
        Instruction::LoadL => format!("mov.l @r{m},r{n}"),
        Instruction::PushB => format!("mov.b r{m},@-r{n}"),
        Instruction::PushW => format!("mov.w r{m},@-r{n}"),
        Instruction::PushL => format!("mov.l r{m},@-r{n}"),
        Instruction::PopB => format!("mov.b @r{m}+,r{n}"),
        Instruction::PopW => format!("mov.w @r{m}+,r{n}"),
        Instruction::PopL => format!("mov.l @r{m}+,r{n}"),
        Instruction::StoreIndexB => format!("mov.b r{m},@(r0,r{n})"),
        Instruction::StoreIndexW => format!("mov.w r{m},@(r0,r{n})"),
        Instruction::StoreIndexL => format!("mov.l r{m},@(r0,r{n})"),
        Instruction::LoadIndexB => format!("mov.b @(r0,r{m}),r{n}"),
        Instruction::LoadIndexW => format!("mov.w @(r0,r{m}),r{n}"),
        Instruction::LoadIndexL => format!("mov.l @(r0,r{m}),r{n}"),
        Instruction::StoreDispB => format!("mov.b r0,@({d4},r{m})"),
        Instruction::LoadDispB => format!("mov.b @({d4},r{m}),r0"),
        Instruction::StoreGlobalB => format!("mov.b r0,@({imm},gbr)"),
        Instruction::LoadGlobalB => format!("mov.b @({imm},gbr),r0"),
        Instruction::StoreDispW => format!("mov.w r0,@({w4},r{m})"),
        Instruction::LoadDispW => format!("mov.w @({w4},r{m}),r0"),
        Instruction::StoreGlobalW => format!("mov.w r0,@({word_disp},gbr)"),
        Instruction::LoadGlobalW => format!("mov.w @({word_disp},gbr),r0"),
        Instruction::StoreDispL => format!("mov.l r{m},@({l4},r{n})"),
        Instruction::LoadDispL => format!("mov.l @({l4},r{m}),r{n}"),
        Instruction::StoreGlobalL => format!("mov.l r0,@({long_disp},gbr)"),
        Instruction::LoadGlobalL => format!("mov.l @({long_disp},gbr),r0"),
        Instruction::LdcSr => format!("ldc r{n},sr"),
        Instruction::StcSr => format!("stc sr,r{n}"),
        Instruction::PushSr => format!("stc.l sr,@-r{n}"),
        Instruction::PopSr => format!("ldc.l @r{n}+,sr"),
        Instruction::LdcGbr => format!("ldc r{n},gbr"),
        Instruction::StcGbr => format!("stc gbr,r{n}"),
        Instruction::PushGbr => format!("stc.l gbr,@-r{n}"),
        Instruction::PopGbr => format!("ldc.l @r{n}+,gbr"),
        Instruction::LdcVbr => format!("ldc r{n},vbr"),
        Instruction::StcVbr => format!("stc vbr,r{n}"),
        Instruction::PushVbr => format!("stc.l vbr,@-r{n}"),
        Instruction::PopVbr => format!("ldc.l @r{n}+,vbr"),
        Instruction::LdsMach => format!("lds r{n},mach"),
        Instruction::StsMach => format!("sts mach,r{n}"),
        Instruction::PushMach => format!("sts.l mach,@-r{n}"),
        Instruction::PopMach => format!("lds.l @r{n}+,mach"),
        Instruction::LdsMacl => format!("lds r{n},macl"),
        Instruction::StsMacl => format!("sts macl,r{n}"),
        Instruction::PushMacl => format!("sts.l macl,@-r{n}"),
        Instruction::PopMacl => format!("lds.l @r{n}+,macl"),
        Instruction::LdsPr => format!("lds r{n},pr"),
        Instruction::StsPr => format!("sts pr,r{n}"),
        Instruction::PushPr => format!("sts.l pr,@-r{n}"),
        Instruction::PopPr => format!("lds.l @r{n}+,pr"),
        Instruction::Illegal => format!(".word {word:#06x}"),
    }
}

#[cfg(test)]
mod tests;
