// SPDX-License-Identifier: MPL-2.0
extern crate std;

use crate::cpu::Cpu;
use std::vec::Vec;

use top_x86::Width;

use super::*;
use crate::access::Port;
use crate::decode;
use crate::execute::bench::{Bench, DATA, GLOBAL, START};
use crate::execute::{Step, step};
use crate::regs::gpr;
use crate::table::{Form, field_defined, form, memory_only};
use top_x86::{CF, OF, ZF};

/// Offset of the memory operand of the generic instructions.
const OPERAND: u32 = 0x100;

/// An encoding of the generic run.
struct Encoding {
    map: Map,
    opcode: u8,
    field: u8,
    memory: bool,
    code: Vec<u8>,
}

/// Every defined opcode with each register field, a register or a word in
/// memory, and each operand size. `0F07h` is a form that nothing runs.
fn encodings() -> Vec<Encoding> {
    let mut all = Vec::new();
    for map in [Map::One, Map::Two] {
        for opcode in 0..=255_u8 {
            let form = form(map, opcode);
            let none = matches!(form, Form::Undefined | Form::Prefix | Form::Escape);
            if none || (map == Map::Two && opcode == 0x07) {
                continue;
            }
            let modrm = matches!(
                form,
                Form::ModRm
                    | Form::Registers
                    | Form::ModRmImm8
                    | Form::ModRmImmZ
                    | Form::TestImm8
                    | Form::TestImmZ
            );
            for field in 0..if modrm { 8 } else { 1 } {
                for memory in [false, true] {
                    let skipped = if memory {
                        !modrm || form == Form::Registers
                    } else {
                        modrm && memory_only(map, opcode, field)
                    };
                    if skipped || !field_defined(map, opcode, field) {
                        continue;
                    }
                    for wide in [false, true] {
                        let mut code = Vec::new();
                        if wide {
                            code.push(0x66);
                        }
                        if map == Map::Two {
                            code.push(0x0f);
                        }
                        code.push(opcode);
                        if memory {
                            code.extend([field << 3 | 6, OPERAND as u8, (OPERAND >> 8) as u8]);
                        } else if modrm {
                            // BX
                            code.push(0xc3 | field << 3);
                        }
                        // A jump of 4 bytes, a divisor for AAM, else zero.
                        let jump = matches!(form, Form::Rel8 | Form::RelZ);
                        let four = jump || (map == Map::One && opcode == 0xd4);
                        code.extend([if four { 4 } else { 0 }, 0, 0, 0, 0, 0]);
                        all.push(Encoding {
                            map,
                            opcode,
                            field,
                            memory,
                            code,
                        });
                    }
                }
            }
        }
    }
    all
}

struct Bytes<'a>(&'a [u8]);

impl decode::Source for Bytes<'_> {
    type Fault = ();

    fn next(&mut self) -> Result<u8, ()> {
        let (first, rest) = self.0.split_first().ok_or(())?;
        self.0 = rest;
        Ok(*first)
    }
}

fn decoded(code: &[u8]) -> Instruction {
    decode::decode(&mut Bytes(code), false).unwrap()
}

/// `INT n`, `INT3` and `INT1` have the counts of [`ENTRIES`].
fn is_interrupt(e: &Encoding) -> bool {
    e.map == Map::One && matches!(e.opcode, 0xcc | 0xcd | 0xf1)
}

/// Instructions that real mode does not have.
fn protected_only(e: &Encoding) -> bool {
    match e.map {
        Map::One => e.opcode == 0x63,
        Map::Two => matches!(e.opcode, 0x00 | 0x02 | 0x03),
    }
}

#[test]
fn every_instruction_has_a_row() {
    let mut count = 0;
    for e in encodings() {
        let row = find(&decoded(&e.code), Case::Usual);
        if is_interrupt(&e) {
            assert!(row.is_none());
            continue;
        }
        let row = row.unwrap_or_else(|| panic!("{:?} {:02x} /{}", e.map, e.opcode, e.field));
        assert!(row.protected.is_some(), "{}", row.name);
        assert_eq!(row.real.is_none(), protected_only(&e), "{}", row.name);
        count += 1;
    }
    assert!(count > 1000);
}

/// A machine on which nearly all encodings complete.
fn machine(protected: bool, e: &Encoding) -> Bench {
    let mut b = if protected {
        Bench::protected(&e.code, 0)
    } else {
        Bench::new(&e.code)
    };
    b.r.gpr = [1, 1, 0, 1, 0x1000, OPERAND, OPERAND, OPERAND];
    b.poke(DATA, OPERAND, 1, Width::Dword);
    if (e.map, e.opcode) == (Map::One, 0x62) {
        // An upper bound of 1 with either operand size.
        b.poke(DATA, OPERAND + 2, 1, Width::Word);
        b.poke(DATA, OPERAND + 4, 1, Width::Dword);
        if e.code[0] == 0x66 {
            b.poke(DATA, OPERAND, 1, Width::Dword);
        }
    }
    b
}

/// Units that the operands of [`machine`] give.
fn units(e: &Encoding) -> u32 {
    let wide = e.code[0] == 0x66;
    match (e.map, e.opcode, e.field) {
        // A multiplier of 1, and one of 0 as an immediate.
        (Map::One, 0xf6 | 0xf7, 4 | 5) | (Map::One, 0x69 | 0x6b, _) | (Map::Two, 0xaf, _) => 3,
        (Map::Two, 0xbd, _) => {
            if wide {
                31
            } else {
                15
            }
        }
        (Map::One, 0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf, _) => 1,
        _ => 0,
    }
}

#[test]
fn every_row_has_its_own_name() {
    for (index, row) in INSTRUCTIONS.iter().enumerate() {
        assert_eq!(index_of(row), index, "{}", row.name);
    }
}

fn index_of(row: &Row) -> usize {
    INSTRUCTIONS
        .iter()
        .position(|other| other.name == row.name)
        .unwrap()
}

/// Run every encoding alone, with each repeat prefix and with all condition
/// flags clear or set, and compare its clocks with the table. The rows that
/// this does not reach have tests of their own.
#[test]
fn the_executor_takes_the_clocks_of_the_table() {
    let mut reached = [[false; INSTRUCTIONS.len()]; 2];
    let mut slow = Vec::new();
    for mut e in encodings() {
        let plain = e.code.clone();
        for protected in [false, true] {
            for repeat in [None, Some(0xf2), Some(0xf3)] {
                e.code.clone_from(&plain);
                e.code.splice(0..0, repeat);
                let i = decoded(&e.code);
                e.code.clone_from(&plain);
                for flags in [0, CF | ZF | OF] {
                    let mut b = machine(protected, &e);
                    b.code(&[repeat.as_slice(), &plain].concat());
                    b.r.eflags |= flags;
                    b.ram.accesses = 0;
                    let mut port = Port::new(&mut b.ram);
                    let done = step(&mut b.r, &mut b.tlb, &mut port).0 == Step::Done;
                    let (clock, splits) = (port.clock(), port.splits());
                    if !done {
                        continue;
                    }
                    let jumps = matches!(
                        (e.map, e.opcode),
                        (Map::One, 0x70..=0x7f | 0xe3) | (Map::Two, 0x80..=0x8f)
                    );
                    let next = START + u32::from(i.length);
                    let case = if jumps && b.r.eip != next {
                        Case::Taken
                    } else {
                        Case::Usual
                    };
                    let row = find(&i, case).unwrap();
                    let clocks = if protected { row.protected } else { row.real };
                    let clocks = clocks.unwrap();
                    let constant = if e.memory {
                        clocks.memory
                    } else {
                        clocks.register
                    };
                    // Words at even addresses are not split, except the six
                    // bytes of a table register.
                    if plain[0] != 0x66 {
                        let table = (e.map, e.opcode) == (Map::Two, 0x01) && e.field < 4;
                        assert_eq!(splits.total, table.into(), "{}", row.name);
                    }
                    let extra = [0, splits.largest, splits.total][usize::from(clocks.stars)];
                    let count =
                        u32::from(constant) + u32::from(clocks.each) * units(&e) + 2 * extra;
                    assert!(clock >= count, "{} {protected} {i:?}", row.name);
                    let more = (row.name, clock - count);
                    if more.1 > 0 && !slow.contains(&more) {
                        slow.push(more);
                    }
                    reached[usize::from(protected)][index_of(row)] = true;
                }
            }
        }
    }
    assert_eq!(slow, SLOW);
    for (protected, reached) in reached.iter().enumerate() {
        let missing: Vec<_> = INSTRUCTIONS
            .iter()
            .zip(reached)
            .filter(|(row, reached)| {
                let clocks = if protected == 1 {
                    row.protected
                } else {
                    row.real
                };
                clocks.is_some() && !**reached
            })
            .map(|(row, _)| row.name)
            .collect();
        assert_eq!(missing, ELSEWHERE[protected]);
    }
}

/// Counts that are too short for the bus cycles of a doubleword, and the clocks
/// they miss. The end of a write is not part of them.
const SLOW: &[(&str, u32)] = &[("PUSHA", 12), ("POPA", 9), ("MOV r, r/m", 1), ("LEAVE", 1)];

/// Rows in real and in protected mode that tests with literal numbers cover:
/// here, and in the modules of the strings, the far transfers and the gates.
const ELSEWHERE: [&[&str]; 2] = [
    &[
        "IN imm, bitmap",
        "IN DX, bitmap",
        "OUT imm, bitmap",
        "OUT DX, bitmap",
        "REP INS, bitmap",
        "INS, bitmap",
        "REP OUTS, bitmap",
        "OUTS, bitmap",
        "JCXZ, taken",
        "ENTER, level 1",
        "ENTER, more levels",
    ],
    &[
        "IN imm, bitmap",
        "IN DX, bitmap",
        "OUT imm, bitmap",
        "OUT DX, bitmap",
        "LSS",
        "REP INS, bitmap",
        "INS, bitmap",
        "REP OUTS, bitmap",
        "OUTS, bitmap",
        "CALL far",
        "CALL far m",
        "CALL gate",
        "CALL gate, inner",
        "CALL gate, inner, copy",
        "CALL gate m",
        "CALL gate m, inner",
        "CALL gate m, inner, copy",
        "JMP far",
        "JMP far m",
        "JMP gate",
        "JMP gate m",
        "RET far",
        "RET far, outer",
        "JCXZ, taken",
        "ENTER, level 1",
        "ENTER, more levels",
        "IRET",
        "IRET, outer",
        "IRET, to virtual 8086",
        "LSL, pages",
        "LTR",
    ],
];

/// Clocks of `code` in real mode with these values in `BX` and at the operand.
fn real(code: &[u8], bx: u32, operand: u32) -> u32 {
    let mut b = Bench::new(code);
    b.r.gpr[gpr::EBX] = bx;
    b.poke(DATA, OPERAND, operand, Width::Dword);
    b.clocks()
}

#[test]
fn extra_bus_cycles_of_starred_counts() {
    for (code, real, protected) in [
        // MOV AX, [101h] has its star in protected mode only. The count of 4
        // is too short for one clock and two cycles.
        (&[0x8b, 0x06, 1, 1][..], 5, 6),
        // CMP [101h], AX: a read.
        (&[0x39, 0x06, 1, 1], 7, 7),
        // ADD [m], AX and EAX: a read and a write.
        (&[0x01, 0x06, 0, 1], 7, 7),
        (&[0x01, 0x06, 1, 1], 11, 11),
        (&[0x66, 0x01, 0x06, 0, 1], 11, 11),
        (&[0x66, 0x01, 0x06, 1, 1], 15, 15),
        // AND word [101h], 0 has a second star in protected mode.
        (&[0x81, 0x26, 1, 1, 0, 0], 9, 11),
        // DEC [101h] has no star, and the count of 6 covers its read.
        (&[0xff, 0x0e, 1, 1], 6, 6),
    ] {
        assert_eq!(Bench::new(code).clocks(), real, "{code:x?}");
        assert_eq!(Bench::protected(code, 0).clocks(), protected, "{code:x?}");
    }
}

#[test]
fn two_registers_in_an_address_take_one_more_clock() {
    // ADD AX, [BX+SI]; [SI]; [EBX+ECX*2]; [ECX*2+disp32]
    assert_eq!(real(&[0x03, 0x00], 0, 0), 7);
    assert_eq!(real(&[0x03, 0x04], 0, 0), 6);
    assert_eq!(real(&[0x67, 0x03, 0x04, 0x4b], 0, 0), 7);
    assert_eq!(real(&[0x67, 0x03, 0x04, 0x4d, 0, 0, 0, 0], 0, 0), 6);
}

#[test]
fn multiplication_follows_the_size_of_the_multiplier() {
    // MUL BX
    for (multiplier, clocks) in [
        (0, 12),
        (1, 12),
        (8, 12),
        (9, 13),
        (0x100, 17),
        (0x101, 18),
        (0xffff, 25),
    ] {
        assert_eq!(real(&[0xf7, 0xe3], multiplier, 0), clocks);
    }
    // IMUL BX: the multiplier is -1, then -8000h.
    assert_eq!(real(&[0xf7, 0xeb], 0xffff, 0), 12);
    assert_eq!(real(&[0xf7, 0xeb], 0x8000, 0), 24);
    // IMUL AX, BX, 100h: the immediate.
    assert_eq!(real(&[0x69, 0xc3, 0, 1], 0, 0), 18);
    // MUL dword [m]: 17 to 46 clocks in the manual, more at an odd address.
    let double = [0x66, 0xf7, 0x26, 0, 1];
    assert_eq!(real(&double, 0, 1), 17);
    assert_eq!(real(&double, 0, u32::MAX), 46);
    assert_eq!(real(&[0x66, 0xf7, 0x26, 1, 1], 0, 0), 19);
}

#[test]
fn a_bit_scan_counts_the_clear_bits_before_the_set_one() {
    // BSF and BSR AX, BX
    for (source, forward, reverse) in [(0x10, 22, 43), (1, 10, 55), (0x8000, 55, 10), (0, 58, 58)] {
        assert_eq!(real(&[0x0f, 0xbc, 0xc3], source, 0), forward);
        assert_eq!(real(&[0x0f, 0xbd, 0xc3], source, 0), reverse);
    }
}

#[test]
fn each_element_of_a_repeated_string_pays_its_part() {
    let run = |code: &[u8], protected: bool, count: u32, expected: &[u32]| {
        let mut b = if protected {
            Bench::protected(code, 0)
        } else {
            Bench::new(code)
        };
        b.r.gpr[gpr::ECX] = count;
        let mut cpu = Cpu::reset();
        cpu.registers = b.r;
        cpu.warm(&mut b.ram);
        for clocks in expected {
            let mut port = Port::new(&mut b.ram);
            cpu.step(&mut port, false);
            assert_eq!(port.clock(), *clocks);
        }
        assert_eq!(cpu.registers.eip, START + code.len() as u32);
    };
    // REP MOVSW, and MOVSD: two operands of two cycles. An element goes on
    // when its write has begun.
    run(&[0xf3, 0xa5], false, 3, &[4, 4, 11]);
    run(&[0xf3, 0xa5], false, 0, &[7]);
    run(&[0xf3, 0x66, 0xa5], true, 2, &[8, 15]);
    // Real mode has one star: 7+6n. But the bus needs 8 clocks for an element,
    // so the second waits 2 for the write of the first.
    run(&[0xf3, 0x66, 0xa5], false, 2, &[6, 2 + 13]);
    // REPNE CMPSB ends at once: the elements are equal.
    run(&[0xf2, 0xa6], false, 5, &[14]);
}

#[test]
fn jcxz_with_and_without_a_jump() {
    for (count, clocks) in [(0, 9), (1, 5)] {
        let mut b = Bench::new(&[0xe3, 4]);
        b.r.gpr[gpr::ECX] = count;
        assert_eq!(b.clocks(), clocks);
    }
}

#[test]
fn enter_counts_its_levels() {
    for (level, clocks) in [(0, 10), (1, 14), (2, 25), (3, 33), (31, 257)] {
        assert_eq!(Bench::new(&[0xc8, 0, 0, level]).clocks(), clocks);
    }
}

#[test]
fn a_segment_limit_in_pages_takes_longer() {
    // LSL AX, BX and [100h]
    for (granular, register, memory) in [(0, 20, 21), (0x80, 25, 26)] {
        for (code, clocks) in [
            (&[0x0f, 0x03, 0xc3][..], register),
            (&[0x0f, 0x03, 0x06, 0, 1], memory),
        ] {
            let mut b = Bench::protected(code, 0);
            b.segment(0x20, 0, 0, 0x92);
            b.poke(0, GLOBAL + 0x26, granular, Width::Byte);
            b.r.gpr[gpr::EBX] = 0x20;
            b.poke(DATA, OPERAND, 0x20, Width::Word);
            assert_eq!(b.clocks(), clocks);
        }
    }
}

#[test]
fn loads_that_need_a_descriptor() {
    // LTR BX and [102h]; LSS AX and MOV SS from [100h]
    for (code, access, clocks) in [
        (&[0x0f, 0x00, 0xdb][..], 0x89, 23),
        (&[0x0f, 0x00, 0x1e, 2, 1], 0x89, 27),
        (&[0x0f, 0xb2, 0x06, 0, 1], 0x92, 26),
        (&[0x8e, 0x16, 2, 1], 0x92, 23),
    ] {
        let mut b = Bench::protected(code, 0);
        b.segment(0x20, 0, 0x67, access);
        b.r.gpr[gpr::EBX] = 0x20;
        b.poke(DATA, OPERAND, 0x0020_0000, Width::Dword);
        assert_eq!(b.clocks(), clocks);
    }
}

#[test]
fn a_blank_task_cell_takes_the_count_of_a_direct_call() {
    use Task::{Narrow, Virtual, Wide};
    let count = |code: &[u8], from, to| {
        let clocks = instruction(&decoded(code), Case::Switch(from, to), true);
        clocks.unwrap().register
    };
    let call = &[0x9a, 0, 0, 0, 0];
    let jump = &[0xea, 0, 0, 0, 0];
    let call_memory = &[0xff, 0x1e, 0, 0];
    let jump_memory = &[0xff, 0x2e, 0, 0];
    for (from, to, counts) in [
        (Narrow, Narrow, [285, 285, 285, 285]),
        (Narrow, Wide, [310, 310, 310, 310]),
        (Narrow, Virtual, [229, 229, 229, 229]),
        (Wide, Narrow, [285, 285, 285, 285]),
        (Wide, Wide, [392, 392, 399, 328]),
        (Wide, Virtual, [309, 395, 309, 309]),
        // A program in virtual 8086 mode counts as a 386 task.
        (Virtual, Wide, [392, 392, 399, 328]),
    ] {
        let found = [&call[..], jump, call_memory, jump_memory].map(|code| count(code, from, to));
        assert_eq!(found, counts, "{from:?} {to:?}");
    }
    // An interrupt from one virtual 8086 task to another.
    let both = Case::Switch(Virtual, Virtual);
    assert_eq!(entry(Source::Immediate, both), 384);
    assert_eq!(entry(Source::Event, both), 328);
}
