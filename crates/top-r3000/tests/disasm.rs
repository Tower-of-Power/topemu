// SPDX-License-Identifier: MPL-2.0
//! The printed form of every operand kind.

use top_r3000::{Disassembly, Op, REGISTER_NAMES, Word, cop0_name, decode};

/// Address every word of these tests is printed at.
const ADDRESS: u32 = 0xbfc0_0100;

fn text(word: u32) -> String {
    let address = ADDRESS;
    Disassembly {
        address,
        word: Word(word),
    }
    .to_string()
}

#[test]
fn operand_forms() {
    for (word, expected) in [
        (0x0000_0000, "nop"),
        (0x0004_1080, "sll v0, a0, 2"),
        (0x00a4_1004, "sllv v0, a0, a1"),
        (0x0085_1021, "addu v0, a0, a1"),
        (0x0085_0018, "mult a0, a1"),
        (0x0000_1012, "mflo v0"),
        (0x03e0_0008, "jr ra"),
        (0x0040_f809, "jalr v0"),
        (0x0040_2009, "jalr a0, v0"),
        (0x0000_000c, "syscall"),
        (0x0000_004d, "break 0x1"),
        (0x3c08_0013, "lui t0, 0x13"),
        (0x3508_243f, "ori t0, t0, 0x243f"),
        (0x27bd_ffe0, "addiu sp, sp, -0x20"),
        (0xac28_1010, "sw t0, 0x1010(at)"),
        (0x8fbf_fffc, "lw ra, -0x4(sp)"),
        (0x1000_ffff, "beq zero, zero, 0xbfc00100"),
        (0x0491_0002, "bgezal a0, 0xbfc0010c"),
        (0x0bf0_0054, "j 0xbfc00150"),
        (0x4080_6000, "mtc0 zero, sr"),
        (0x4000_0000, "mfc0 zero, $0"),
        (0x4200_0010, "rfe"),
        (0x4884_0800, "mtc2 a0, $1"),
        (0x4a18_0001, "cop2 0x0180001"),
        (0x4901_0001, "bc2t 0xbfc00108"),
        (0xc881_0004, "lwc2 $1, 0x4(a0)"),
        (0xffff_ffff, ".word 0xffffffff"),
    ] {
        assert_eq!(text(word), expected, "{word:#010x}");
    }
}

#[test]
fn unassigned_encodings_print_as_data() {
    for opcode in 0..64u32 {
        let word = (opcode << 26) | 0x0123_4567;
        let data = matches!(
            decode(Word(word)),
            Op::Reserved | Op::CoprocessorUnusable(_)
        );
        assert_eq!(text(word).starts_with(".word"), data, "{word:#010x}");
    }
}

#[test]
fn register_names_are_distinct() {
    for (index, name) in REGISTER_NAMES.iter().enumerate() {
        assert!(!REGISTER_NAMES[..index].contains(name));
    }
    assert_eq!((REGISTER_NAMES[29], REGISTER_NAMES[31]), ("sp", "ra"));
    assert_eq!((cop0_name(13), cop0_name(16)), (Some("cause"), None));
}
