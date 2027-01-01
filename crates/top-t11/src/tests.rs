// SPDX-License-Identifier: MPL-2.0
//! Programs built by hand from the tables of the user's guide (lib.rs, \[1]).

use std::format;
use std::vec;
use std::vec::Vec;

use top_state::Pod;

use crate::{Bus, CARRY, NEGATIVE, OVERFLOW, T11, TRACE, ZERO};

/// Start at 0x8000, 16-bit bus, standard microcycle.
const MODE: u16 = 0x36ff;
const START: u16 = 0x8000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cycle {
    Read(u16),
    Write(u16, u16, u16),
    Clear,
}

struct Memory {
    words: Vec<u16>,
    cycles: Vec<Cycle>,
}

impl Memory {
    fn new(program: &[u16]) -> Self {
        let mut memory = Self {
            words: vec![0; 0x8000],
            cycles: Vec::new(),
        };
        memory.put(START, program);
        memory
    }

    fn put(&mut self, address: u16, words: &[u16]) {
        let first = usize::from(address / 2);
        self.words[first..first + words.len()].copy_from_slice(words);
    }

    fn word(&self, address: u16) -> u16 {
        self.words[usize::from(address / 2)]
    }
}

impl Bus for Memory {
    fn read(&mut self, address: u16) -> u16 {
        assert_eq!(address & 1, 0);
        self.cycles.push(Cycle::Read(address));
        self.word(address)
    }

    fn write(&mut self, address: u16, data: u16, lanes: u16) {
        assert_eq!(address & 1, 0);
        self.cycles.push(Cycle::Write(address, data, lanes));
        let word = &mut self.words[usize::from(address / 2)];
        *word = *word & !lanes | data & lanes;
    }

    fn bus_clear(&mut self) {
        self.cycles.push(Cycle::Clear);
    }
}

fn run(program: &[u16], registers: &[(usize, u16)]) -> (T11, Memory, u32) {
    let mut memory = Memory::new(program);
    let mut cpu = T11::new(MODE);
    for &(index, value) in registers {
        cpu.set_register(index, value);
    }
    cpu.set_status(0);
    let clocks = cpu.step(&mut memory);
    (cpu, memory, clocks)
}

#[test]
fn power_up_follows_the_mode_word() {
    let starts = [
        0xc000, 0x8000, 0x4000, 0x2000, 0x1000, 0x0000, 0xf600, 0xf400,
    ];
    for (code, start) in (0u16..).zip(starts) {
        let cpu = T11::new(code << 13);
        assert_eq!(cpu.pc(), start);
        assert_eq!(cpu.registers()[6], 0o376);
        assert_eq!(cpu.status(), 0o340);
    }
}

#[test]
fn reset_keeps_general_registers_and_lines() {
    let (mut cpu, mut memory, _) = run(&[0o240], &[(3, 0x1234)]);
    cpu.set_request_lines(8);
    cpu.request_halt();
    cpu.reset();
    assert_eq!(cpu.registers()[3], 0x1234);
    assert_eq!(cpu.pc(), START);
    cpu.set_status(0);
    memory.put(0o114, &[0x9000, 0]);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x9000);
}

/// Registers that make every addressing mode of R1 and R2 reach memory.
fn pointers() -> [(usize, u16); 2] {
    [(1, 0x1000), (2, 0x2000)]
}

#[test]
fn two_operand_times() {
    let source = [9, 15, 15, 21, 18, 24, 24, 30];
    let modify = [3, 12, 12, 18, 15, 21, 21, 27];
    let compare = [3, 9, 9, 15, 12, 18, 18, 24];
    for code in [1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14u16] {
        for from in 0..8u16 {
            for to in 0..8u16 {
                let opcode = code << 12 | from << 9 | 1 << 6 | to << 3 | 2;
                let (_, _, clocks) = run(&[opcode, 0, 0], &pointers());
                let table = if matches!(code & 7, 2 | 3) {
                    &compare
                } else {
                    &modify
                };
                let expected = source[usize::from(from)] + table[usize::from(to)];
                assert_eq!(clocks, expected, "{opcode:06o}");
            }
        }
    }
}

#[test]
fn one_operand_times() {
    let single = [12, 21, 21, 27, 24, 30, 30, 36];
    let test = [12, 18, 18, 24, 21, 27, 27, 33];
    let to_status = [24, 30, 30, 36, 33, 39, 39, 45];
    let plain = [
        0o000_300, 0o005_000, 0o005_100, 0o005_200, 0o005_300, 0o005_400, 0o005_500, 0o005_600,
        0o006_000, 0o006_100, 0o006_200, 0o006_300, 0o006_700, 0o105_000, 0o105_600, 0o106_300,
        0o106_700, 0o074_300,
    ];
    for to in 0..8u16 {
        let at = usize::from(to);
        for base in plain {
            let (_, _, clocks) = run(&[base | to << 3 | 2, 0], &pointers());
            assert_eq!(clocks, single[at], "{base:06o} mode {to}");
        }
        for base in [0o005_700, 0o105_700] {
            assert_eq!(run(&[base | to << 3 | 2, 0], &pointers()).2, test[at]);
        }
        assert_eq!(
            run(&[0o106_400 | to << 3 | 2, 0], &pointers()).2,
            to_status[at]
        );
    }
}

#[test]
fn control_times() {
    let jump = [48, 15, 18, 18, 18, 21, 21, 27];
    let call = [48, 27, 30, 30, 30, 33, 33, 39];
    for to in 0..8u16 {
        let at = usize::from(to);
        assert_eq!(run(&[0o100 | to << 3 | 2, 0], &pointers()).2, jump[at]);
        assert_eq!(run(&[0o4_500 | to << 3 | 2, 0], &pointers()).2, call[at]);
    }
    for (opcode, clocks) in [
        (0o000_000, 42),
        (0o000_001, 12),
        (0o000_002, 24),
        (0o000_003, 48),
        (0o000_004, 48),
        (0o000_005, 110),
        (0o000_006, 33),
        (0o000_007, 15),
        (0o000_205, 21),
        (0o000_240, 18),
        (0o000_277, 18),
        (0o000_401, 12),
        (0o001_001, 12),
        (0o001_401, 12),
        (0o077_201, 18),
        (0o104_000, 48),
        (0o104_400, 48),
    ] {
        assert_eq!(run(&[opcode], &[]).2, clocks, "{opcode:06o}");
    }
}

#[test]
fn addressing_modes_reach_the_right_word() {
    // (mode of R1, value left in R1), all reading 0xbeef from 0x1000.
    for (mode, start, left) in [
        (1u16, 0x1000, 0x1000),
        (2, 0x1000, 0x1002),
        (3, 0x3000, 0x3002),
        (4, 0x1002, 0x1000),
        (5, 0x3002, 0x3000),
        (6, 0x0ff0, 0x0ff0),
        (7, 0x2ff0, 0x2ff0),
    ] {
        let mut memory = Memory::new(&[0o010_003 | mode << 9 | 1 << 6, 0x10]);
        memory.put(0x1000, &[0xbeef]);
        memory.put(0x3000, &[0x1000]);
        let mut cpu = T11::new(MODE);
        cpu.set_register(1, start);
        cpu.step(&mut memory);
        assert_eq!(cpu.registers()[3], 0xbeef, "mode {mode}");
        assert_eq!(cpu.registers()[1], left, "mode {mode}");
    }
}

#[test]
fn program_counter_modes() {
    // Immediate, absolute, relative, relative deferred.
    for (mode, operand) in [
        (2u16, 0xbeef),
        (3, 0x1000),
        (6, 0x1000u16.wrapping_sub(START + 4)),
        (7, 0x3000u16.wrapping_sub(START + 4)),
    ] {
        let mut memory = Memory::new(&[0o010_703 | mode << 9, operand]);
        memory.put(0x1000, &[0xbeef]);
        memory.put(0x3000, &[0x1000]);
        let mut cpu = T11::new(MODE);
        cpu.step(&mut memory);
        assert_eq!(cpu.registers()[3], 0xbeef, "mode {mode}");
        assert_eq!(cpu.pc(), START + 4);
    }
}

#[test]
fn bytes_use_one_lane_and_step_by_one() {
    // MOVB (R1)+,(R2)+ from an odd address to an odd address.
    let mut memory = Memory::new(&[0o112_122]);
    memory.put(0x1000, &[0xab12]);
    memory.put(0x2000, &[0x3456]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(1, 0x1001);
    cpu.set_register(2, 0x2001);
    cpu.step(&mut memory);
    assert_eq!(memory.word(0x2000), 0xab56);
    assert_eq!(cpu.registers()[1..3], [0x1002, 0x2002]);
    assert_eq!(
        memory.cycles.last(),
        Some(&Cycle::Write(0x2000, 0xabab, 0xff00))
    );
    // The stack pointer keeps its alignment: MOVB (SP)+,R0.
    let (cpu, ..) = run(&[0o112_600], &[(6, 0x1000)]);
    assert_eq!(cpu.registers()[6], 0x1002);
}

#[test]
fn byte_moves_extend_into_a_register_and_others_do_not() {
    let (cpu, ..) = run(&[0o110_102], &[(1, 0x1280), (2, 0x5555)]);
    assert_eq!(cpu.registers()[2], 0xff80);
    let (cpu, ..) = run(&[0o110_102], &[(1, 0xff7f), (2, 0x5555)]);
    assert_eq!(cpu.registers()[2], 0x007f);
    let (cpu, ..) = run(&[0o105_002], &[(2, 0x5555)]);
    assert_eq!(cpu.registers()[2], 0x5500);
    let (cpu, ..) = run(&[0o150_102], &[(1, 0xff80), (2, 0x5501)]);
    assert_eq!(cpu.registers()[2], 0x5581);
}

#[test]
fn a_write_is_preceded_by_a_read() {
    // MOV, CLR, SXT, MFPS and INCB to (R2).
    for opcode in [0o010_112, 0o005_012, 0o006_712, 0o106_712, 0o105_212] {
        let (_, memory, _) = run(&[opcode], &pointers());
        assert_eq!(memory.cycles.len(), 3, "{opcode:06o}");
        assert_eq!(
            memory.cycles[..2],
            [Cycle::Read(START), Cycle::Read(0x2000)]
        );
        assert!(matches!(memory.cycles[2], Cycle::Write(0x2000, ..)));
    }
    // TST and CMP write nothing.
    for opcode in [0o005_712, 0o020_112] {
        let (_, memory, _) = run(&[opcode], &pointers());
        assert_eq!(memory.cycles, [Cycle::Read(START), Cycle::Read(0x2000)]);
    }
}

#[test]
fn a_register_source_sees_the_change_of_the_destination() {
    let (_, memory, _) = run(&[0o010_020], &[(0, 0x1000)]);
    assert_eq!(memory.word(0x1000), 0x1002);
    let (_, memory, _) = run(&[0o010_040], &[(0, 0x1000)]);
    assert_eq!(memory.word(0x0ffe), 0x0ffe);
    // MOV PC,X(R1) stores the address of the instruction plus four.
    let (_, memory, _) = run(&[0o010_761, 0x10], &pointers());
    assert_eq!(memory.word(0x1010), START + 4);
    // A memory source is read before the destination changes its register.
    let mut memory = Memory::new(&[0o012_020]);
    memory.put(0x1000, &[0x7777, 0]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(0, 0x1000);
    cpu.step(&mut memory);
    assert_eq!(memory.word(0x1002), 0x7777);
}

fn conditions(result: u32, width: u32, overflow: bool, carry: bool) -> u8 {
    let mut flags = 0;
    if result >> (width - 1) & 1 != 0 {
        flags |= NEGATIVE;
    }
    if result.trailing_zeros() >= width {
        flags |= ZERO;
    }
    if overflow {
        flags |= OVERFLOW;
    }
    if carry {
        flags |= CARRY;
    }
    flags
}

fn signed(value: u32, width: u32) -> i32 {
    let value = i32::try_from(value).unwrap();
    if value >> (width - 1) & 1 == 0 {
        value
    } else {
        value - (1 << width)
    }
}

fn fits(value: i32, width: u32) -> bool {
    (-(1 << (width - 1))..1 << (width - 1)).contains(&value)
}

const SAMPLES: [u16; 12] = [
    0, 1, 2, 0x7e, 0x7f, 0x80, 0xff, 0x100, 0x7fff, 0x8000, 0x8001, 0xffff,
];

/// Addition and subtraction against the same sums in signed and unsigned
/// integers of more bits.
#[test]
fn arithmetic_conditions() {
    for source in SAMPLES {
        for old in SAMPLES {
            let (a, b) = (u32::from(source), u32::from(old));
            let registers = [(1, source), (2, old)];
            let (cpu, ..) = run(&[0o060_102], &registers);
            let sum = signed(a, 16) + signed(b, 16);
            assert_eq!(cpu.registers()[2], source.wrapping_add(old));
            let expected = conditions((a + b) & 0xffff, 16, !fits(sum, 16), a + b > 0xffff);
            assert_eq!(cpu.status(), expected, "{source:x} + {old:x}");

            let (cpu, ..) = run(&[0o160_102], &registers);
            let difference = signed(b, 16) - signed(a, 16);
            let result = old.wrapping_sub(source);
            assert_eq!(cpu.registers()[2], result);
            let expected = conditions(result.into(), 16, !fits(difference, 16), b < a);
            assert_eq!(cpu.status(), expected, "{old:x} - {source:x}");

            for (opcode, width) in [(0o020_102, 16), (0o120_102, 8)] {
                let all = (1 << width) - 1;
                let (a, b) = (a & all, b & all);
                let (cpu, ..) = run(&[opcode], &registers);
                let difference = signed(a, width) - signed(b, width);
                let result = a.wrapping_sub(b) & all;
                let expected = conditions(result, width, !fits(difference, width), a < b);
                assert_eq!(cpu.status(), expected, "{a:x} ? {b:x}");
                assert_eq!(cpu.registers()[1..3], [source, old]);
            }
        }
    }
}

/// Every one-operand instruction on a value, as (code, carry in, value,
/// result, N Z V C).
#[test]
fn one_operand_results() {
    let cases: [(u16, bool, u16, u16, u8); 32] = [
        (0o005_002, true, 0x1234, 0, 0b0100),
        (0o005_102, false, 0xffff, 0, 0b0101),
        (0o005_102, false, 0x00ff, 0xff00, 0b1001),
        (0o005_202, true, 0x7fff, 0x8000, 0b1011),
        (0o005_202, false, 0xffff, 0, 0b0100),
        (0o005_302, true, 0x8000, 0x7fff, 0b0011),
        (0o005_302, false, 0, 0xffff, 0b1000),
        (0o005_402, true, 0, 0, 0b0100),
        (0o005_402, false, 1, 0xffff, 0b1001),
        (0o005_402, false, 0x8000, 0x8000, 0b1011),
        (0o005_502, true, 0x7fff, 0x8000, 0b1010),
        (0o005_502, true, 0xffff, 0, 0b0101),
        (0o005_502, false, 0xffff, 0xffff, 0b1000),
        (0o005_602, true, 0, 0xffff, 0b1001),
        (0o005_602, true, 0x8000, 0x7fff, 0b0010),
        (0o005_602, false, 0x8000, 0x8000, 0b1010),
        (0o005_702, true, 0x8000, 0x8000, 0b1000),
        (0o006_002, true, 0, 0x8000, 0b1010),
        (0o006_002, false, 1, 0, 0b0111),
        (0o006_102, true, 0x8000, 1, 0b0011),
        (0o006_102, false, 0x4000, 0x8000, 0b1010),
        (0o006_202, false, 0x8001, 0xc000, 0b1001),
        (0o006_202, true, 2, 1, 0),
        (0o006_302, true, 0xc000, 0x8000, 0b1001),
        (0o006_302, false, 0x8000, 0, 0b0111),
        (0o105_202, false, 0x017f, 0x0180, 0b1010),
        (0o105_402, false, 0x0101, 0x01ff, 0b1001),
        (0o105_502, true, 0x01ff, 0x0100, 0b0101),
        (0o105_602, true, 0x0100, 0x01ff, 0b1001),
        (0o106_002, true, 0x0100, 0x0180, 0b1010),
        (0o106_102, false, 0x0180, 0x0100, 0b0111),
        (0o106_202, false, 0x0181, 0x01c0, 0b1001),
    ];
    for (opcode, carry, old, new, flags) in cases {
        let mut memory = Memory::new(&[opcode]);
        let mut cpu = T11::new(MODE);
        cpu.set_register(2, old);
        cpu.set_status(u8::from(carry));
        cpu.step(&mut memory);
        assert_eq!(cpu.registers()[2], new, "{opcode:06o} {old:x}");
        assert_eq!(cpu.status(), flags, "{opcode:06o} {old:x}");
    }
}

#[test]
fn logic_keeps_carry() {
    for (opcode, result, flags) in [
        (0o030_102, 0x0ff0, ZERO),
        (0o040_102, 0x0ff0, 0),
        (0o050_102, 0xffff, NEGATIVE),
        (0o074_102, 0xffff, NEGATIVE),
        (0o010_102, 0xf00f, NEGATIVE),
    ] {
        let mut memory = Memory::new(&[opcode]);
        let mut cpu = T11::new(MODE);
        cpu.set_register(1, 0xf00f);
        cpu.set_register(2, 0x0ff0);
        cpu.set_status(CARRY | OVERFLOW);
        cpu.step(&mut memory);
        assert_eq!(cpu.registers()[2], result, "{opcode:06o}");
        assert_eq!(cpu.status(), flags | CARRY, "{opcode:06o}");
    }
}

#[test]
fn swap_extend_and_status_moves() {
    let (cpu, ..) = run(&[0o000_302], &[(2, 0x80ff)]);
    assert_eq!((cpu.registers()[2], cpu.status()), (0xff80, NEGATIVE));
    let (cpu, ..) = run(&[0o000_302], &[(2, 0x00ff)]);
    assert_eq!((cpu.registers()[2], cpu.status()), (0xff00, ZERO));

    for (before, result, after) in [
        (NEGATIVE | CARRY | OVERFLOW, 0xffff, NEGATIVE | CARRY),
        (0, 0, ZERO),
    ] {
        let mut cpu = T11::new(MODE);
        cpu.set_status(before);
        cpu.step(&mut Memory::new(&[0o006_702]));
        assert_eq!((cpu.registers()[2], cpu.status()), (result, after));
    }

    // MFPS fills the register with the sign, MTPS leaves T alone.
    let mut cpu = T11::new(MODE);
    cpu.set_status(0xe1);
    cpu.step(&mut Memory::new(&[0o106_702]));
    assert_eq!((cpu.registers()[2], cpu.status()), (0xffe1, 0xe9));
    let (cpu, ..) = run(&[0o106_402], &[(2, 0xff)]);
    assert_eq!(cpu.status(), 0xef);

    let (cpu, ..) = run(&[0o000_007], &[(0, 0xffff)]);
    assert_eq!(cpu.registers()[0], 4);
}

#[test]
fn branches_follow_their_conditions() {
    for flags in 0..16u8 {
        let n = flags & NEGATIVE != 0;
        let z = flags & ZERO != 0;
        let v = flags & OVERFLOW != 0;
        let c = flags & CARRY != 0;
        for (code, taken) in [
            (0o000_400u16, true),
            (0o001_000, !z),
            (0o001_400, z),
            (0o002_000, n == v),
            (0o002_400, n != v),
            (0o003_000, !z && n == v),
            (0o003_400, z || n != v),
            (0o100_000, !n),
            (0o100_400, n),
            (0o101_000, !c && !z),
            (0o101_400, c || z),
            (0o102_000, !v),
            (0o102_400, v),
            (0o103_000, !c),
            (0o103_400, c),
        ] {
            for (offset, distance) in [(0x7f, 0xfe), (0x80, 0xff00), (0xff, 0xfffe)] {
                let mut cpu = T11::new(MODE);
                cpu.set_status(flags);
                cpu.step(&mut Memory::new(&[code | offset]));
                let distance = if taken { distance } else { 0u16 };
                let target = (START + 2).wrapping_add(distance);
                assert_eq!(cpu.pc(), target, "{code:06o} {flags:04b}");
                assert_eq!(cpu.status(), flags);
            }
        }
    }
}

#[test]
fn counted_loop() {
    let (cpu, ..) = run(&[0o077_102], &[(1, 2)]);
    assert_eq!((cpu.registers()[1], cpu.pc()), (1, START - 2));
    let (cpu, ..) = run(&[0o077_102], &[(1, 1)]);
    assert_eq!((cpu.registers()[1], cpu.pc()), (0, START + 2));
}

#[test]
fn calls_and_returns() {
    // JSR R5,(R2), then RTS R5.
    let mut memory = Memory::new(&[0o004_512]);
    memory.put(0x2000, &[0o000_205]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(2, 0x2000);
    cpu.set_register(5, 0x5555);
    cpu.set_register(6, 0x1000);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x2000);
    assert_eq!(cpu.registers()[5..7], [START + 2, 0x0ffe]);
    assert_eq!(memory.word(0x0ffe), 0x5555);
    cpu.step(&mut memory);
    assert_eq!(cpu.registers()[5..], [0x5555, 0x1000, START + 2]);

    // JSR PC,@(SP)+ exchanges the program counter with the stack top.
    let mut memory = Memory::new(&[0o004_736]);
    memory.put(0x1000, &[0x4000]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(6, 0x1000);
    cpu.step(&mut memory);
    assert_eq!((cpu.pc(), cpu.registers()[6]), (0x4000, 0x1000));
    assert_eq!(memory.word(0x1000), START + 2);
}

/// The vector a code traps through, by the list in the user's guide.
fn expected_vector(opcode: u16) -> Option<u16> {
    let reserved = matches!(
        opcode,
        0o000_010..=0o000_077
            | 0o000_210..=0o000_237
            | 0o006_400..=0o006_677
            | 0o007_000..=0o007_777
            | 0o070_000..=0o073_777
            | 0o075_000..=0o076_777
            | 0o106_500..=0o106_677
            | 0o107_000..=0o107_777
            | 0o170_000..=0o177_777
    );
    let to_register = matches!(opcode, 0o000_100..=0o000_107) || opcode & 0o177_070 == 0o004_000;
    match opcode {
        _ if reserved => Some(0o10),
        _ if to_register => Some(0o4),
        0o000_003 => Some(0o14),
        0o000_004 => Some(0o20),
        0o104_000..=0o104_377 => Some(0o30),
        0o104_400..=0o104_777 => Some(0o34),
        _ => None,
    }
}

#[test]
fn every_code_is_an_instruction_or_the_right_trap() {
    let mut memory = Memory::new(&[]);
    for vector in [0o4, 0o10, 0o14, 0o20, 0o30, 0o34] {
        memory.put(vector, &[0xe000 + vector, 0]);
    }
    let image = memory.words.clone();
    for opcode in 0..=0xffff {
        for cycle in std::mem::take(&mut memory.cycles) {
            if let Cycle::Write(address, ..) = cycle {
                let at = usize::from(address / 2);
                memory.words[at] = image[at];
            }
        }
        memory.put(START, &[opcode]);
        let mut cpu = T11::new(MODE);
        for register in 0..7 {
            cpu.set_register(register, 0x1000);
        }
        cpu.step(&mut memory);
        let trapped = memory.cycles.get(1).and_then(|cycle| match cycle {
            Cycle::Read(address) if *address < 0o40 => Some(*address),
            _ => None,
        });
        assert_eq!(trapped, expected_vector(opcode), "{opcode:06o}");
        if let Some(vector) = trapped {
            assert_eq!(cpu.pc(), 0xe000 + vector);
            assert_eq!(memory.word(0x0ffe), 0o340);
            assert_eq!(memory.word(0x0ffc), START + 2);
        }
    }
}

#[test]
fn coded_requests_select_priority_and_vector() {
    let vectors = [
        (1, 4, 0o70),
        (2, 4, 0o64),
        (3, 4, 0o60),
        (4, 5, 0o134),
        (5, 5, 0o130),
        (6, 5, 0o124),
        (7, 5, 0o120),
        (8, 6, 0o114),
        (9, 6, 0o110),
        (10, 6, 0o104),
        (11, 6, 0o100),
        (12, 7, 0o154),
        (13, 7, 0o150),
        (14, 7, 0o144),
        (15, 7, 0o140),
    ];
    for (code, priority, vector) in vectors {
        for level in 0..8u8 {
            let mut memory = Memory::new(&[0o000_240]);
            memory.put(vector, &[0x9000, 0o340]);
            let mut cpu = T11::new(MODE);
            cpu.set_register(6, 0x1000);
            cpu.set_status(level << 5);
            cpu.set_request_lines(code);
            let clocks = cpu.step(&mut memory);
            if priority > level {
                assert_eq!(clocks, 49);
                assert_eq!((cpu.pc(), cpu.status()), (0x9000, 0o340));
                assert_eq!(
                    memory.cycles,
                    [
                        Cycle::Read(vector),
                        Cycle::Read(vector + 2),
                        Cycle::Write(0x0ffe, u16::from(level) << 5, 0xffff),
                        Cycle::Write(0x0ffc, START, 0xffff),
                    ]
                );
            } else {
                assert_eq!(cpu.pc(), START + 2, "code {code} level {level}");
            }
        }
    }
}

#[test]
fn halt_and_power_fail_ignore_the_priority() {
    let mut memory = Memory::new(&[0o000_240]);
    memory.put(0o24, &[0x9000, 0]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(6, 0x1000);
    cpu.request_halt();
    cpu.request_power_fail();
    cpu.step(&mut memory);
    assert_eq!((cpu.pc(), cpu.status()), (START + 4, 0o340));
    assert_eq!([memory.word(0x0ffc), memory.word(0x0ffe)], [START, 0o340]);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x9000);
}

#[test]
fn wait_ends_with_a_request_above_the_priority() {
    let mut memory = Memory::new(&[0o000_001]);
    memory.put(0o70, &[0x9000, 0]);
    let mut cpu = T11::new(MODE);
    assert!(cpu.starts_instruction());
    cpu.step(&mut memory);
    assert!(cpu.is_idle() && !cpu.starts_instruction());
    assert_eq!(cpu.step(&mut memory), 9);
    cpu.set_request_lines(1);
    assert!(cpu.is_idle(), "priority 7 masks it");
    assert_eq!(cpu.step(&mut memory), 9);
    cpu.set_status(0);
    assert!(!cpu.is_idle() && !cpu.starts_instruction());
    cpu.step(&mut memory);
    assert!(cpu.starts_instruction());
    assert_eq!(cpu.pc(), 0x9000);
    assert_eq!(
        memory.cycles.last(),
        Some(&Cycle::Write(0o372, START + 2, 0xffff))
    );
    for (span, clocks) in [(0, 0), (1, 9), (9, 9), (10, 18)] {
        assert_eq!(T11::idle(span), clocks);
    }
}

/// A processor about to run `program` with T set, and a trace handler at
/// 0x9000 that returns with `last`.
fn traced(program: &[u16], last: u16) -> (T11, Memory) {
    let mut memory = Memory::new(program);
    memory.put(0o14, &[0x9000, 0]);
    memory.put(0x9000, &[last]);
    let mut cpu = T11::new(MODE);
    cpu.set_register(6, 0x1000);
    cpu.set_status(TRACE);
    (cpu, memory)
}

#[test]
fn the_trace_trap_follows_each_instruction() {
    // RTT runs one instruction between traps, RTI none.
    let (mut cpu, mut memory) = traced(&[0o000_240, 0o000_240], 0o000_006);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), START + 2);
    cpu.step(&mut memory);
    assert_eq!((cpu.pc(), cpu.status()), (0x9000, 0));
    assert_eq!(memory.word(0x0ffe), u16::from(TRACE));
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), START + 2);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), START + 4);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x9000);

    let (mut cpu, mut memory) = traced(&[0o000_240, 0o000_240], 0o000_002);
    for _ in 0..3 {
        cpu.step(&mut memory);
    }
    assert_eq!(cpu.pc(), START + 2);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x9000);
}

#[test]
fn trace_corner_cases() {
    // A trap instruction goes to its own vector and keeps T on the stack.
    let (mut cpu, mut memory) = traced(&[0o104_000], 0);
    memory.put(0o30, &[0xa000, 0]);
    memory.put(0xa000, &[0o000_240]);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0xa000);
    assert_eq!(memory.word(0x0ffe), u16::from(TRACE));
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0xa002);

    // T ends a WAIT, and comes before a coded request.
    let (mut cpu, mut memory) = traced(&[0o000_001], 0);
    memory.put(0o70, &[0xb000, 0]);
    cpu.step(&mut memory);
    cpu.set_request_lines(1);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0x9000);
    cpu.step(&mut memory);
    assert_eq!(cpu.pc(), 0xb000);
}

#[test]
fn reset_instruction_pulses_the_bus() {
    let (_, memory, _) = run(&[0o000_005], &[]);
    assert_eq!(memory.cycles, [Cycle::Read(START), Cycle::Clear]);
}

#[test]
fn state_layout_is_registered() {
    let lock = include_str!("../../../schemas/shared.lock");
    let digest = top_state::file::layout::<T11>();
    let row = format!("44543131 {} {digest:016x}", T11::VERSION);
    assert!(lock.lines().any(|entry| entry == row), "{row}");
}

struct Wire(Vec<u8>);

impl top_state::Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    let (mut cpu, mut memory) = traced(&[0o000_001], 0);
    cpu.step(&mut memory);
    cpu.request_power_fail();
    cpu.set_request_lines(5);
    let mut wire = Wire(Vec::new());
    cpu.put(&mut wire);
    let mut restored = T11::new(0);
    restored.get(&mut wire.0.as_slice()).unwrap();
    assert_eq!(restored, cpu);
    assert!(restored.validate(MODE).is_ok());
    assert!(restored.validate(0).is_err());
}
