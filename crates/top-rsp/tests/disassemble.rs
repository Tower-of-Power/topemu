// SPDX-License-Identifier: MPL-2.0
//! Disassembler text.

use std::collections::HashSet;

use top_rsp::{Instruction, Op, VectorOp, decode};

fn text(word: u32) -> String {
    Instruction { word, pc: 0x100 }.to_string()
}

#[test]
fn samples() {
    for (word, expected) in [
        (0x0000_0000, "nop"),
        (0x0000_000d, "break"),
        (0x03e0_0008, "jr ra"),
        (0x0c00_0420, "jal 0x80"),
        (0x1480_ffff, "bne a0, zero, 0x100"),
        (0x2001_ffff, "addi at, zero, -0x1"),
        (0x3408_ffff, "ori t0, zero, 0xffff"),
        (0x0008_4080, "sll t0, t0, 2"),
        (0x8c08_0010, "lw t0, 0x10(zero)"),
        (0x4008_2000, "mfc0 t0, SP_STATUS"),
        (0x4088_4800, "mtc0 t0, DP_END"),
        (0x4808_0900, "mfc2 t0, $v1[2]"),
        (0x48c8_0800, "ctc2 t0, vcc"),
        (0x4a02_0810, "vadd $v0, $v1, $v2"),
        (0x4a42_0810, "vadd $v0, $v1, $v2[0q]"),
        (0x4ae2_0810, "vadd $v0, $v1, $v2[3h]"),
        (0x4be2_0810, "vadd $v0, $v1, $v2[7]"),
        (0x4b22_1830, "vrcp $v0[3], $v2[1]"),
        (0x4b00_005d, "vsar $v1, acc_hi"),
        (0x4a00_0037, "vnop"),
        (0xc901_2001, "lqv $v1[0], 0x10(t0)"),
        (0xc901_187f, "ldv $v1[0], -0x8(t0)"),
        (0xe901_5c00, "stv $v1[8], 0x0(t0)"),
        (0x7c00_0000, ".word 0x7c000000"),
        (0x4a00_0012, ".word 0x4a000012"),
    ] {
        assert_eq!(text(word), expected, "{word:08x}");
    }
}

#[test]
fn every_table_entry_has_its_own_name() {
    // One word per selector of every table: primary, special, branches,
    // coprocessor moves, vector computations, vector loads and stores.
    let rows = (0..64).map(|row| row << 26 | 1);
    let special = (0..64).map(|low| low | 1 << 21);
    let branches = (0..32).map(|field| 1 << 26 | field << 16);
    let moves = (0..32).flat_map(|field| [16, 18].map(|row| row << 26 | field << 21));
    let vectors = (0..64).map(|low| 0x4a00_0000 | low);
    let transfers = (0..32).flat_map(|field| [50, 58].map(|row| row << 26 | field << 11));
    let mut names = HashSet::new();
    let mut operations = Vec::new();
    for word in rows
        .chain(special)
        .chain(branches)
        .chain(moves)
        .chain(vectors)
        .chain(transfers)
    {
        let op = decode(word);
        let line = text(word);
        if matches!(op, Op::Rsvd | Op::Vector(VectorOp::Rsvd)) {
            assert!(line.starts_with(".word"), "{word:08x} {line}");
            continue;
        }
        let name = line.split(' ').next().unwrap().to_string();
        assert!(!name.is_empty() && name != ".word", "{word:08x} {line}");
        if !operations.contains(&op) {
            operations.push(op);
            assert!(names.insert(name), "{word:08x} {line}");
        }
    }
    assert_eq!(names.len(), operations.len());
}
