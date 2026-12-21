// SPDX-License-Identifier: MPL-2.0
//! ARM60 big-endian and DSPP word disassembly for the 3DO debugger.

use alloc::{format, string::String, vec::Vec};

pub use top_core::tdo::debug::ArmFlow;
use top_core::tdo::debug::{Armv3Class, arm_branch_target, arm_flow, class_of};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArmInstruction {
    pub word: u32,
    pub text: String,
    pub flow: ArmFlow,
    pub target: Option<u32>,
}

/// Decode one aligned four-byte `ARMv3` instruction in memory order.
#[must_use]
pub fn arm(pc: u32, bytes: &[u8]) -> Option<ArmInstruction> {
    let word = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
    let flow = arm_flow(word);
    let (text, target) = if flow == ArmFlow::Undefined && class_of(word) != Armv3Class::Coprocessor
    {
        (format!(".word 0x{word:08x}"), None)
    } else {
        arm_text(pc, word)
    };
    Some(ArmInstruction {
        word,
        text,
        flow,
        target,
    })
}

fn bit(word: u32, index: u8) -> bool {
    word & (1 << index) != 0
}

fn reg(word: u32, shift: u8) -> &'static str {
    const REGS: [&str; 16] = [
        "r0", "r1", "r2", "r3", "r4", "r5", "r6", "r7", "r8", "r9", "r10", "r11", "r12", "sp",
        "lr", "pc",
    ];
    REGS[((word >> shift) & 15) as usize]
}

fn immediate(word: u32) -> String {
    let value = (word & 255).rotate_right(((word >> 8) & 15) * 2);
    format!("#0x{value:x}")
}

fn shifted(word: u32) -> String {
    let source = reg(word, 0);
    let shift = ["lsl", "lsr", "asr", "ror"][((word >> 5) & 3) as usize];
    if bit(word, 4) {
        return format!("{source}, {shift} {}", reg(word, 8));
    }
    match (shift, (word >> 7) & 31) {
        ("lsl", 0) => String::from(source),
        ("ror", 0) => format!("{source}, rrx"),
        (_, 0) => format!("{source}, {shift} #32"),
        (_, amount) => format!("{source}, {shift} #{amount}"),
    }
}

fn data_processing(word: u32, cond: &str) -> String {
    let opcode = ((word >> 21) & 15) as usize;
    let mnemonic = [
        "and", "eor", "sub", "rsb", "add", "adc", "sbc", "rsc", "tst", "teq", "cmp", "cmn", "orr",
        "mov", "bic", "mvn",
    ][opcode];
    let operand = if bit(word, 25) {
        immediate(word)
    } else {
        shifted(word)
    };
    let dest = reg(word, 12);
    let left = reg(word, 16);
    let flags = if bit(word, 20) { "s" } else { "" };
    match opcode {
        8..=11 => {
            let psr = if dest == "pc" { "p" } else { "" };
            format!("{mnemonic}{cond}{psr} {left}, {operand}")
        }
        13 | 15 => format!("{mnemonic}{cond}{flags} {dest}, {operand}"),
        _ => format!("{mnemonic}{cond}{flags} {dest}, {left}, {operand}"),
    }
}

fn psr_transfer(word: u32, cond: &str, class: Armv3Class) -> String {
    let psr = if bit(word, 22) { "spsr" } else { "cpsr" };
    if class == Armv3Class::Mrs {
        return format!("mrs{cond} {}, {psr}", reg(word, 12));
    }
    let mask: String = [(16, 'c'), (17, 'x'), (18, 's'), (19, 'f')]
        .into_iter()
        .filter_map(|(index, ch)| bit(word, index).then_some(ch))
        .collect();
    let value = if class == Armv3Class::MsrImm {
        immediate(word)
    } else {
        String::from(reg(word, 0))
    };
    format!("msr{cond} {psr}_{mask}, {value}")
}

fn single(word: u32, cond: &str) -> String {
    let mnemonic = if bit(word, 20) { "ldr" } else { "str" };
    let byte = if bit(word, 22) { "b" } else { "" };
    let translated = if !bit(word, 24) && bit(word, 21) {
        "t"
    } else {
        ""
    };
    let dest = reg(word, 12);
    let base = reg(word, 16);
    let sign = if bit(word, 23) { "" } else { "-" };
    let offset = if bit(word, 25) {
        format!("{sign}{}", shifted(word))
    } else {
        format!("#{sign}0x{:x}", word & 0xfff)
    };
    let address = if bit(word, 24) {
        let update = if bit(word, 21) { "!" } else { "" };
        if word & 0x0200_0fff == 0 {
            format!("[{base}]{update}")
        } else {
            format!("[{base}, {offset}]{update}")
        }
    } else {
        format!("[{base}], {offset}")
    };
    format!("{mnemonic}{cond}{byte}{translated} {dest}, {address}")
}

fn block(word: u32, cond: &str) -> String {
    let mnemonic = if bit(word, 20) { "ldm" } else { "stm" };
    let mode = match (bit(word, 23), bit(word, 24)) {
        (true, false) => "ia",
        (true, true) => "ib",
        (false, false) => "da",
        (false, true) => "db",
    };
    let list: Vec<_> = (0..16)
        .filter(|&index| bit(word, index))
        .map(|index| reg(u32::from(index), 0))
        .collect();
    let update = if bit(word, 21) { "!" } else { "" };
    let user = if bit(word, 22) { "^" } else { "" };
    format!(
        "{mnemonic}{cond}{mode} {}{update}, {{{}}}{user}",
        reg(word, 16),
        list.join(", ")
    )
}

fn arm_text(pc: u32, word: u32) -> (String, Option<u32>) {
    use Armv3Class as C;
    let cond = [
        "eq", "ne", "cs", "cc", "mi", "pl", "vs", "vc", "hi", "ls", "ge", "lt", "gt", "le", "",
        "nv",
    ][(word >> 28) as usize];
    let class = class_of(word);
    let text = match class {
        C::DpReg | C::DpImm => data_processing(word, cond),
        C::Mrs | C::MsrReg | C::MsrImm => psr_transfer(word, cond, class),
        C::Mul => multiply(word, cond),
        C::Swp => {
            let byte = if bit(word, 22) { "b" } else { "" };
            format!(
                "swp{cond}{byte} {}, {}, [{}]",
                reg(word, 12),
                reg(word, 0),
                reg(word, 16)
            )
        }
        C::Single => single(word, cond),
        C::Block => block(word, cond),
        C::Branch => {
            let link = if bit(word, 24) { "l" } else { "" };
            let target = arm_branch_target(pc, word);
            return (format!("b{link}{cond} 0x{target:08x}"), Some(target));
        }
        C::Swi => format!("swi{cond} #0x{:x}", word & 0x00ff_ffff),
        C::Coprocessor => coprocessor(word, cond),
        C::Undefined => format!(".word 0x{word:08x}"),
    };
    (text, None)
}

fn coprocessor(word: u32, cond: &str) -> String {
    let coproc = (word >> 8) & 15;
    let dest = (word >> 12) & 15;
    let left = (word >> 16) & 15;
    let right = word & 15;
    let info = (word >> 5) & 7;
    if !bit(word, 25) {
        let mnemonic = if bit(word, 20) { "ldc" } else { "stc" };
        let long = if bit(word, 22) { "l" } else { "" };
        let base = reg(word, 16);
        let sign = if bit(word, 23) { "" } else { "-" };
        let offset = (word & 255) * 4;
        let address = match (bit(word, 24), bit(word, 21)) {
            (false, false) => format!("[{base}], {{{}}}", word & 255),
            (false, true) => format!("[{base}], #{sign}{offset}"),
            (true, false) => format!("[{base}, #{sign}{offset}]"),
            (true, true) => format!("[{base}, #{sign}{offset}]!"),
        };
        format!("{mnemonic}{cond}{long} p{coproc}, c{dest}, {address}")
    } else if bit(word, 4) {
        let mnemonic = if bit(word, 20) { "mrc" } else { "mcr" };
        let opcode = (word >> 21) & 7;
        format!(
            "{mnemonic}{cond} p{coproc}, #{opcode}, {}, c{left}, c{right}, #{info}",
            reg(word, 12)
        )
    } else {
        let opcode = (word >> 20) & 15;
        format!("cdp{cond} p{coproc}, #{opcode}, c{dest}, c{left}, c{right}, #{info}")
    }
}

fn multiply(word: u32, cond: &str) -> String {
    let flags = if bit(word, 20) { "s" } else { "" };
    let dest = reg(word, 16);
    let rm = reg(word, 0);
    let rs = reg(word, 8);
    if bit(word, 21) {
        format!("mla{cond}{flags} {dest}, {rm}, {rs}, {}", reg(word, 12))
    } else {
        format!("mul{cond}{flags} {dest}, {rm}, {rs}")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DsppFlow {
    Plain,
    Branch,
    Call,
    Return,
    Sleep,
    Reserved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DsppInstruction {
    pub word: u16,
    pub text: String,
    pub flow: DsppFlow,
    pub target: Option<u16>,
}

/// Decode a DSPP instruction word. Use [`dspp_operand`] on following
/// operand words, whose count depends on the active operand mask.
///
/// # Panics
/// Never panics; `word >> 10` in `0x28..=0x3f` maps to `0..24`, matching the 24-entry branch mnemonic table.
#[must_use]
pub fn dspp(word: u16) -> DsppInstruction {
    use DsppFlow as F;
    let addr = word & 0x3ff;
    let (text, flow, target) = match word >> 10 {
        0..=0x1f => (arithmetic(word), F::Plain, None),
        0x20 => super_special(word),
        0x21 => (format!("jump 0x{addr:03x}"), F::Branch, Some(addr)),
        0x22 => (format!("jsr 0x{addr:03x}"), F::Call, Some(addr)),
        0x23 => (format!("bfm 0x{addr:03x}"), F::Branch, Some(addr)),
        0x24 => (format!("movereg {}", dsp_reg(word)), F::Plain, None),
        0x26 => (format!("moved [0x{addr:03x}]"), F::Plain, None),
        0x27 => (format!("movei @[0x{addr:03x}]"), F::Plain, None),
        0x28..=0x3f => {
            let mnemonic = [
                "bzx", "bvs", "bmi", "bnv", "bnzx", "beq", "bcs", "bcz", "bnever0", "bvc", "bpl",
                "bnnv", "bnever1", "bne", "bcc", "bncz", "blt", "ble", "bge", "bgt", "bhi", "bls",
                "bxs", "bxc",
            ][usize::from((word >> 10) - 0x28)];
            (format!("{mnemonic} 0x{addr:03x}"), F::Branch, Some(addr))
        }
        _ => (format!(".word 0x{word:04x}"), F::Reserved, None),
    };
    DsppInstruction {
        word,
        text,
        flow,
        target,
    }
}

fn super_special(word: u16) -> (String, DsppFlow, Option<u16>) {
    use DsppFlow as F;
    let (text, flow) = match (word >> 7) & 7 {
        0 => (String::from("nop"), F::Plain),
        1 => (String::from("bac"), F::Branch),
        2 => (format!("rbase #0x{:02x}", word & 63), F::Plain),
        3 => (format!("rmap #{}", word & 7), F::Plain),
        4 => (String::from("rts"), F::Return),
        5 => (format!("op_mask #0x{:02x}", word & 31), F::Plain),
        7 => (String::from("sleep"), F::Sleep),
        _ => (format!(".word 0x{word:04x}"), F::Reserved),
    };
    (text, flow, None)
}

fn arithmetic(word: u16) -> String {
    let alu = [
        "a", "neg", "add", "addc", "sub", "subb", "inc", "dec", "copy", "not", "and", "nand", "or",
        "nor", "xor", "xnor",
    ][usize::from((word >> 4) & 15)];
    let mux = ["acc", "alu1", "alu2", "mult"];
    let left = mux[usize::from((word >> 10) & 3)];
    let right = mux[usize::from((word >> 8) & 3)];
    let mult = if word & 0x1000 == 0 { "acc" } else { "mult2" };
    format!(
        "{alu} {left}, {right}, m2={mult}, num_ops={}, bsel={}",
        word >> 13,
        word & 15
    )
}

fn dsp_reg(word: u16) -> String {
    let indirect = if word & 16 == 0 { "" } else { "@" };
    format!("{indirect}r{}", word & 15)
}

/// Format one DSPP operand word. Packed operands appear in consumption order.
#[must_use]
pub fn dspp_operand(word: u16) -> String {
    match word >> 13 {
        0..=3 => format!(
            "{}, {}, {}",
            dsp_reg(word >> 10),
            dsp_reg(word >> 5),
            dsp_reg(word)
        ),
        4 => {
            let indirect = if word & 0x400 == 0 { "" } else { "@" };
            let writeback = if word & 0x800 == 0 { "" } else { "!" };
            format!("{indirect}[0x{:03x}]{writeback}", word & 0x3ff)
        }
        5 => {
            let first = dsp_reg(word);
            let wb_first = if word & 0x800 == 0 { "" } else { "!" };
            if word & 0x400 == 0 {
                return format!("{first}{wb_first}");
            }
            let wb_second = if word & 0x1000 == 0 { "" } else { "!" };
            format!("{}{wb_second}, {first}{wb_first}", dsp_reg(word >> 5))
        }
        _ => {
            let value = if word & 0x2000 != 0 {
                word << 3
            } else if word & 0x1000 != 0 {
                word | 0xe000
            } else {
                word & 0x1fff
            };
            format!("#0x{value:04x}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llvm_mc_big_endian_fixtures_cover_every_decode_class() {
        use ArmFlow as F;
        let cases = [
            (0xe3a0_0001, "mov r0, #0x1", F::Plain),
            (0xe082_1023, "add r1, r2, r3, lsr #32", F::Plain),
            (0xe082_1453, "add r1, r2, r3, asr r4", F::Plain),
            (0xe10f_1000, "mrs r1, cpsr", F::Plain),
            (0xe128_f002, "msr cpsr_f, r2", F::Plain),
            (0xe328_f102, "msr cpsr_f, #0x80000000", F::Plain),
            (0xe030_3291, "mlas r0, r1, r2, r3", F::Plain),
            (0xe143_1092, "swpb r1, r2, [r3]", F::Plain),
            (0xe732_1103, "ldr r1, [r2, -r3, lsl #2]!", F::Plain),
            (0xe4e1_0001, "strbt r0, [r1], #0x1", F::Plain),
            (0xe8bd_8010, "ldmia sp!, {r4, pc}", F::Return),
            (0xeb00_0004, "bl 0x03000058", F::Call),
            (0xeaff_fffe, "b 0x03000040", F::Branch),
            (0xef00_000b, "swi #0xb", F::SoftwareInterrupt),
            (0xe1b0_f00e, "movs pc, lr", F::Return),
            (0xee42_13a7, "cdp p3, #4, c1, c2, c7, #5", F::Undefined),
            (0xee92_13b7, "mrc p3, #4, r1, c2, c7, #5", F::Undefined),
            (0xee82_13b7, "mcr p3, #4, r1, c2, c7, #5", F::Undefined),
            (0xed72_1302, "ldcl p3, c1, [r2, #-8]!", F::Undefined),
            (0xeca2_1303, "stc p3, c1, [r2], #12", F::Undefined),
            (0xe12f_ff10, ".word 0xe12fff10", F::Undefined),
        ];
        for (word, text, flow) in cases {
            let insn = arm(0x0300_0040, &u32::to_be_bytes(word)).unwrap();
            assert_eq!(
                (insn.word, insn.text.as_str(), insn.flow),
                (word, text, flow)
            );
        }
        assert!(arm(0, &[0xea, 0, 0]).is_none());
        assert_eq!(arm(0xffff_fffc, &[0xea, 0, 0, 0]).unwrap().target, Some(4));
    }

    #[test]
    fn assembler_dspp_fixtures_cover_word_formats_and_every_special() {
        use DsppFlow as F;
        let cases = [
            (0x8000, "nop", F::Plain),
            (0x8080, "bac", F::Branch),
            (0x813f, "rbase #0x3f", F::Plain),
            (0x8187, "rmap #7", F::Plain),
            (0x8200, "rts", F::Return),
            (0x829f, "op_mask #0x1f", F::Plain),
            (0x8300, ".word 0x8300", F::Reserved),
            (0x8380, "sleep", F::Sleep),
            (0x8721, "jump 0x321", F::Branch),
            (0x8b21, "jsr 0x321", F::Call),
            (0x8f21, "bfm 0x321", F::Branch),
            (0x9013, "movereg @r3", F::Plain),
            (0x9400, ".word 0x9400", F::Reserved),
            (0x9b21, "moved [0x321]", F::Plain),
            (0x9f21, "movei @[0x321]", F::Plain),
            (
                0x57e8,
                "xor alu1, mult, m2=mult2, num_ops=2, bsel=8",
                F::Plain,
            ),
        ];
        for (word, text, flow) in cases {
            let insn = dspp(word);
            assert_eq!(
                (insn.word, insn.text.as_str(), insn.flow),
                (word, text, flow)
            );
        }
        assert_eq!(dspp_operand(0xdfff), "#0xffff");
        assert_eq!(dspp_operand(0xffff), "#0xfff8");
        assert_eq!(dspp_operand(0x8f21), "@[0x321]!");
        assert_eq!(dspp_operand(0xb6e2), "@r7!, r2");
        assert_eq!(dspp_operand(0x0e41), "r3, @r2, r1");
    }

    #[test]
    fn every_dspp_branch_and_alu_encoding_decodes() {
        let branches = [
            "bzx", "bvs", "bmi", "bnv", "bnzx", "beq", "bcs", "bcz", "bnever0", "bvc", "bpl",
            "bnnv", "bnever1", "bne", "bcc", "bncz", "blt", "ble", "bge", "bgt", "bhi", "bls",
            "bxs", "bxc",
        ];
        for (opcode, mnemonic) in (0x28..=0x3f).zip(branches) {
            let insn = dspp(opcode << 10 | 0x321);
            assert_eq!(insn.text, format!("{mnemonic} 0x321"));
            assert_eq!(insn.target, Some(0x321));
        }
        for word in 0..=0x7fff {
            let insn = dspp(word);
            assert_eq!(insn.word, word);
            assert_eq!(insn.flow, DsppFlow::Plain);
        }
    }
}
