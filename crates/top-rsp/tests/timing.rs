// SPDX-License-Identifier: MPL-2.0
//! Clocks of short programs. The programs and their clocks are the examples
//! of the pipeline page (reference 4 of the crate header).

use top_rsp::{Core, Interface, Memory, Program, Step, Timing};

const NOP: u32 = 0;
const ADDI: u32 = 8;
const VADD: u32 = 16;
const VMUDH: u32 = 7;
const VADDC: u32 = 20;
const VAND: u32 = 40;
const VMRG: u32 = 39;
const VRCP: u32 = 48;
const LQV: u32 = 4;
const LTV: u32 = 11;

struct NoRegisters;

impl Interface for NoRegisters {
    fn read(&mut self, _index: u32) -> u32 {
        0
    }

    fn write(&mut self, _index: u32, _value: u32) {}
}

const fn imm(row: u32, s: u32, t: u32, value: u16) -> u32 {
    row << 26 | s << 21 | t << 16 | value as u32
}

const fn lw(t: u32) -> u32 {
    imm(35, 16, t, 0)
}

const fn sw(t: u32) -> u32 {
    imm(43, 17, t, 0)
}

/// Vector computation; `element` is the selector of the second source.
const fn vector(function: u32, d: u32, s: u32, t: u32, element: u32) -> u32 {
    18 << 26 | 1 << 25 | element << 21 | t << 16 | s << 11 | d << 6 | function
}

/// Vector load (row 50) or store (row 58).
const fn transfer(row: u32, form: u32, t: u32) -> u32 {
    row << 26 | 16 << 21 | t << 16 | form << 11
}

/// Coprocessor move: 0 from, 4 to, 2 from a control register, 6 to one.
const fn moves(unit: u32, kind: u32, t: u32, register: u32) -> u32 {
    (16 + unit) << 26 | kind << 21 | t << 16 | register << 11
}

/// Runs a program from `start` and returns the clock of each instruction,
/// counted from the first one.
fn clocks(start: u32, program: &[u32], steps: usize) -> Vec<u64> {
    let mut instructions: Box<Memory> = Box::new([0; 4096]);
    let mut data: Box<Memory> = Box::new([0; 4096]);
    for (index, word) in program.iter().enumerate() {
        let at = start as usize + 4 * index;
        instructions[at..at + 4].copy_from_slice(&word.to_be_bytes());
    }
    let (mut core, mut timing) = (Core::default(), Timing::default());
    let mut decoded = Program::default();
    core.set_pc(start);
    core.registers.set(1, 1);
    let mut total = 0;
    (0..steps)
        .map(|_| {
            let before = timing.clock;
            let (step, spent) = core.step_timed(
                &mut timing,
                &mut decoded,
                &instructions,
                &mut data,
                &mut NoRegisters,
            );
            assert_eq!(step, Step::Continue);
            assert_eq!(timing.clock - before, u64::from(spent));
            total += u64::from(spent);
            total - 1
        })
        .collect()
}

fn check(program: &[u32], expected: &[u64]) {
    assert_eq!(clocks(0, program, program.len()), expected, "{program:x?}");
}

#[test]
fn fast_multiplies_preserve_every_step_and_stall() {
    let mut seed = 0x193a_462b_u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let mut exact = Core::default();
    exact.set_pc(0);
    for register in &mut exact.vector.registers {
        for lane in register {
            *lane = (next() >> 16).try_into().unwrap();
        }
    }
    let mut fast = exact;
    let (mut reference, mut candidate) = (Program::default(), Program::default());
    assert!(!reference.fast_multiplies);
    candidate.fast_multiplies = true;
    let (mut model_time, mut fast_time) = (Timing::default(), Timing::default());
    let mut instructions: Memory = [0; 4096];
    let mut data: Memory = [0; 4096];
    let mut other = data;
    // Rewrite IMEM on each lap. Every selector meets every function, with
    // both source aliases, identical sources and independent registers.
    for selector in 0..16 {
        for (index, bytes) in (0_u32..).zip(instructions.chunks_exact_mut(4)) {
            // Keep registers 0..8 as nonzero sources throughout the run.
            let (s, t, d) = (next() & 7, 8 + (next() & 7), 16 + (next() & 15));
            let function = index / 16;
            let word = match index % 16 {
                0 => vector(function, d, s, t, selector),
                1 => transfer(58, LQV, d),
                2 => vector(function, t, s, t, selector),
                3 => transfer(50, LQV, d),
                4 => vector(function, d, d, s, selector),
                5 => vector(function, d, s, s, selector),
                6 => imm(ADDI, 1, 1, 1),
                _ => vector(next() & 15, d, next() & 31, s, next() & 15),
            };
            bytes.copy_from_slice(&word.to_be_bytes());
        }
        for step in 0..1024 {
            let expected = exact.step_timed(
                &mut model_time,
                &mut reference,
                &instructions,
                &mut data,
                &mut NoRegisters,
            );
            let actual = fast.step_timed(
                &mut fast_time,
                &mut candidate,
                &instructions,
                &mut other,
                &mut NoRegisters,
            );
            assert_eq!(actual, expected, "selector {selector}, step {step}");
            assert_eq!(fast_time, model_time, "selector {selector}, step {step}");
            assert_eq!(fast, exact, "selector {selector}, step {step}");
            assert_eq!(other, data, "selector {selector}, step {step}");
        }
    }
}

#[test]
fn register_latency() {
    // Two vector instructions, a scalar load, a vector load.
    check(
        &[vector(VADD, 2, 10, 11, 0), vector(VADDC, 2, 2, 12, 0)],
        &[0, 4],
    );
    check(&[lw(8), imm(ADDI, 8, 8, 2)], &[0, 3]);
    check(&[transfer(50, LQV, 0), vector(VADDC, 0, 1, 0, 0)], &[0, 4]);
    // The result of a scalar computation is ready at once.
    check(&[imm(ADDI, 8, 8, 1), imm(ADDI, 8, 8, 1)], &[0, 1]);
    // The coprocessor moves, and register 0.
    for unit in [0, 2] {
        check(&[moves(unit, 0, 8, 4), imm(ADDI, 8, 9, 0)], &[0, 3]);
        check(&[moves(unit, 0, 0, 4), imm(ADDI, 0, 9, 0)], &[0, 1]);
    }
    check(&[moves(2, 2, 8, 0), imm(ADDI, 8, 9, 0)], &[0, 3]);
    // LTV writes registers 8 to 15; STV reads all of a group.
    check(&[transfer(50, LTV, 8), vector(VADDC, 0, 1, 11, 0)], &[0, 4]);
    check(&[transfer(50, LTV, 8), vector(VADDC, 0, 1, 16, 0)], &[0, 0]);
    let program = [vector(VADD, 19, 1, 1, 0), NOP, transfer(58, LTV, 16)];
    check(&program, &[0, 0, 4]);
}

#[test]
fn branches_lose_a_clock() {
    // AND, BNE taken, a vector instruction in the slot, the target.
    let branch = imm(5, 1, 0, 2);
    let program = [imm(12, 1, 8, 1), branch, vector(0, 0, 1, 2, 0), NOP, NOP];
    assert_eq!(clocks(0, &program, 4), [0, 1, 2, 4]);
    // A stall in the slot adds to it.
    let program = [lw(4), branch, imm(ADDI, 4, 4, 8), NOP, imm(ADDI, 4, 4, 1)];
    assert_eq!(clocks(0, &program, 4), [0, 1, 3, 5]);
    // Not taken: no clock is lost, but the slot does not pair either.
    let program = [imm(4, 1, 0, 2), vector(VADD, 1, 2, 3, 0), NOP];
    assert_eq!(clocks(0, &program, 3), [0, 1, 2]);
}

#[test]
fn stores_after_loads() {
    // Exactly two clocks apart, whatever the registers.
    let load = lw(8);
    let store = transfer(58, LQV, 4);
    check(&[load, NOP, store], &[0, 1, 3]);
    check(&[load, store], &[0, 1]);
    check(&[load, NOP, NOP, store], &[0, 1, 2, 3]);
    check(&[load, load, store], &[0, 1, 2 + 2]);
    // The coprocessor moves count as both.
    check(&[load, NOP, moves(0, 4, 2, 4)], &[0, 1, 3]);
    check(&[load, NOP, moves(0, 0, 2, 4)], &[0, 1, 3]);
    check(&[moves(2, 4, 8, 4), NOP, sw(24)], &[0, 1, 3]);
    check(&[moves(2, 4, 8, 4), NOP, moves(2, 2, 2, 1)], &[0, 1, 3]);
}

#[test]
fn neighbours_of_both_units_pair() {
    let add = imm(ADDI, 9, 9, 1);
    let high = vector(VMUDH, 2, 4, 6, 15);
    check(&[high, add], &[0, 0]);
    check(&[add, high], &[0, 0]);
    // One instruction is in one pair.
    check(&[add, high, add, high], &[0, 0, 1, 1]);
    // The first writes a register that the second writes or reads.
    let and = vector(VAND, 4, 30, 31, 0);
    let load = transfer(50, LQV, 4);
    let from = moves(2, 0, 8, 4);
    check(&[and, load], &[0, 1]);
    check(&[and, from], &[0, 4]);
    check(&[from, and], &[0, 0]);
    // Control registers: every vector use counts as a write.
    check(&[moves(2, 6, 8, 0), vector(VADD, 0, 1, 2, 0)], &[0, 1]);
    check(&[vector(VMRG, 0, 1, 2, 0), moves(2, 6, 8, 1)], &[0, 1]);
    check(&[vector(VMRG, 0, 1, 2, 0), moves(2, 6, 8, 2)], &[0, 0]);
    check(&[moves(2, 2, 8, 1), vector(VMRG, 0, 1, 2, 0)], &[0, 0]);
}

#[test]
fn a_pair_waits_together() {
    let program = [
        transfer(50, LQV, 20),
        imm(ADDI, 9, 9, 1),
        imm(ADDI, 10, 10, 2),
        vector(VADD, 20, 20, 21, 0),
        imm(ADDI, 11, 11, 3),
    ];
    check(&program, &[0, 1, 2, 4, 5]);
    // The load that waited gives its register later as well.
    let program = [
        transfer(50, LQV, 20),
        lw(8),
        vector(VADD, 22, 20, 21, 0),
        imm(ADDI, 8, 8, 1),
    ];
    check(&program, &[0, 1, 4, 7]);
}

#[test]
fn single_element_instructions_see_a_register_too_many() {
    // VRCP $v01.e4, $v02.e7 after MTC2 to $v04; e12 names $v12 instead.
    let to = moves(2, 4, 8, 4);
    check(&[to, vector(VRCP, 1, 4, 2, 15)], &[0, 1]);
    check(&[to, vector(VRCP, 1, 12, 2, 15)], &[0, 0]);
}

#[test]
fn a_branch_target_pairs_when_aligned() {
    // The target is instruction 4 or 5; its neighbour is a vector one.
    let add = vector(VADD, 2, 3, 4, 0);
    let program = [imm(4, 0, 0, 3), NOP, NOP, NOP, NOP, add];
    assert_eq!(clocks(0, &program, 4), [0, 1, 3, 3]);
    let program = [imm(4, 0, 0, 4), NOP, NOP, NOP, NOP, NOP, add];
    assert_eq!(clocks(0, &program, 4), [0, 1, 3, 4]);
}

/// What a program keeps between steps changes no clock, also when the words
/// under it change or the last instruction came from the same place.
#[test]
fn a_kept_program_counts_like_an_empty_one() {
    let words = [
        lw(8),
        imm(ADDI, 8, 8, 2),
        transfer(50, LQV, 4),
        vector(VADD, 2, 4, 6, 0),
        transfer(50, LTV, 8),
        vector(VRCP, 1, 9, 10, 15),
        transfer(58, LTV, 8),
        sw(24),
        moves(2, 4, 8, 4),
        vector(VMRG, 0, 1, 2, 0),
        imm(5, 1, 0, 0xfffe),
        imm(4, 0, 0, 0xffff),
        NOP,
    ];
    let mut data: Box<Memory> = Box::new([0; 4096]);
    let mut instructions: Box<Memory> = Box::new([0; 4096]);
    let mut core = Core::default();
    core.registers.set(1, 1);
    let mut kept = Program::default();
    let mut timing = Timing::default();
    let mut seed = 1_u32;
    for _ in 0..4000 {
        // Four slots only, so that entries change all the time.
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let at = (seed >> 16) as usize % 4 * 4;
        let word = words[(seed >> 20) as usize % words.len()];
        instructions[at..at + 4].copy_from_slice(&word.to_be_bytes());
        if core.registers.pc >= 16 {
            core.set_pc(0);
        }
        let (mut fresh_core, mut fresh_timing, mut fresh_data) = (core, timing, data.clone());
        let fresh = fresh_core.step_timed(
            &mut fresh_timing,
            &mut Program::default(),
            &instructions,
            &mut fresh_data,
            &mut NoRegisters,
        );
        let step = core.step_timed(
            &mut timing,
            &mut kept,
            &instructions,
            &mut data,
            &mut NoRegisters,
        );
        assert_eq!(step, fresh);
        assert!(timing == fresh_timing && core == fresh_core && data == fresh_data);
    }
}
