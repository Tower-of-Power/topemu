// SPDX-License-Identifier: MPL-2.0
//! Disassembler text. Encodings follow NEC's user's manual U10504E, figure
//! 16-1 and section 17.6.

use std::collections::HashMap;

use top_vr4300::{Instruction, Op, decode};

const PC: u64 = 0xffff_ffff_8000_1000;

fn text(word: u32) -> String {
    Instruction { word, pc: PC }.to_string()
}

#[test]
fn samples() {
    for (word, expected) in [
        (0x0000_0000, "nop"),
        (0x0000_0040, "sll zero, zero, 1"),
        (0x27bd_ffe8, "addiu sp, sp, -0x18"),
        (0x2404_0010, "li a0, 0x10"),
        (0x3c08_a430, "lui t0, 0xa430"),
        (0x3508_ffff, "ori t0, t0, 0xffff"),
        (0x00a0_2025, "move a0, a1"),
        (0x00a6_2021, "addu a0, a1, a2"),
        (0x00a6_2004, "sllv a0, a2, a1"),
        (0xafbf_0014, "sw ra, 0x14(sp)"),
        (0x8fa8_fffc, "lw t0, -0x4(sp)"),
        (0xffbf_0010, "sd ra, 0x10(sp)"),
        (0x6be4_0000, "ldl a0, 0x0(ra)"),
        (0x0c00_0400, "jal 0xffffffff80001000"),
        (0x03e0_0008, "jr ra"),
        (0x0320_f809, "jalr t9"),
        (0x0320_1009, "jalr v0, t9"),
        (0x1000_ffff, "b 0xffffffff80001000"),
        (0x1480_0003, "bnez a0, 0xffffffff80001010"),
        (0x5085_0003, "beql a0, a1, 0xffffffff80001010"),
        (0x0491_0000, "bgezal a0, 0xffffffff80001004"),
        (0x0085_0018, "mult a0, a1"),
        (0x0000_1012, "mflo v0"),
        (0x0085_01f4, "teq a0, a1"),
        (0x048c_0001, "teqi a0, 0x1"),
        (0x0000_000c, "syscall"),
        (0x0000_014d, "break 0x5"),
        (0x4008_6000, "mfc0 t0, Status"),
        (0x4088_3800, "mtc0 t0, $7"),
        (0x4200_0018, "eret"),
        (0x4200_0002, "tlbwi"),
        (0xbd15_0000, "cache 0x15, 0x0(t0)"),
        (0x4448_f800, "cfc1 t0, $31"),
        (0x4488_6000, "mtc1 t0, $f12"),
        (0xc7ac_0010, "lwc1 $f12, 0x10(sp)"),
        (0x460e_6000, "add.s $f0, $f12, $f14"),
        (0x4620_6004, "sqrt.d $f0, $f12"),
        (0x4680_6021, "cvt.d.w $f0, $f12"),
        (0x4600_600d, "trunc.w.s $f0, $f12"),
        (0x462e_603c, "c.lt.d $f12, $f14"),
        (0x4501_0002, "bc1t 0xffffffff8000100c"),
        (0xc8a4_0008, "lwc2 $4, 0x8(a1)"),
        (0x7c00_0000, ".word 0x7c000000"),
    ] {
        assert_eq!(text(word), expected, "{word:08x}");
    }
}

#[test]
fn every_table_entry_prints_its_own_name() {
    let mut names: HashMap<String, Op> = HashMap::new();
    // Every field that selects an instruction, with operands that no alias
    // uses.
    let selectors = (0..64_u32).flat_map(|row| {
        let words: Vec<u32> = match row {
            0 => (0..64).map(|code| 0x0085_3000 | code).collect(),
            1 => (0..32).map(|code| 0x0480_0008 | code << 16).collect(),
            16 | 17 => (0..32)
                .flat_map(|kind| (0..64).map(move |code| kind << 21 | 3 << 16 | code))
                .collect(),
            _ => vec![0x0085_0008],
        };
        words.into_iter().map(move |word| row << 26 | word)
    });
    for word in selectors {
        let op = decode(word);
        let text = text(word);
        let name = text.split(' ').next().unwrap().to_owned();
        assert!(!name.is_empty());
        let nothing = matches!(op, Op::Rsvd | Op::Cop0Invalid);
        assert_eq!(name == ".word", nothing, "{word:08x} {text}");
        if nothing || op == Op::Cop2 {
            continue;
        }
        let previous = *names.entry(name).or_insert(op);
        assert_eq!(previous, op, "{word:08x} {text}");
    }
    assert!(names.len() > 180, "{}", names.len());
}
