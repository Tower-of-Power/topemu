// SPDX-License-Identifier: MPL-2.0
//! Cycle counts of both profiles on `t1_timing.s`. The expected (address, cycles) list is in
//! execution order and is derived from the timing table of the crate header (P = 3, load
//! pipelining, unaligned penalties, zero wait states); the addresses come from the disassembly
//! of the committed image and check that the program takes the intended path.

mod common;

use common::{CODE, boot};
use top_cortexm::{Profile, Stop};

const IMAGE: &[u8] = include_bytes!("../../../testroms/a2600/elf/core/t1_timing.thumb");

/// `(offset of the instruction, M4 cycles, what it is)`.
const M4: &[(u32, u32, &str)] = &[
    (0x00, 2, "ldr r4, =lit: first load, not pipelined"),
    (0x02, 1, "movs"),
    (0x04, 2, "ldr after a non-load"),
    (0x06, 1, "ldr behind a load, other base: pipelined"),
    (0x08, 2, "ldr whose base is the previous destination"),
    (0x0a, 1, "str behind a load: pipelined"),
    (0x0c, 2, "ldr behind a store"),
    (0x0e, 2, "ldrb whose index is the previous destination"),
    (0x10, 1, "ldrh behind a load: pipelined"),
    (0x12, 3, "ldm of two registers: 1 + 2"),
    (0x16, 2, "ldr behind an ldm"),
    (0x18, 3, "ldrd"),
    (0x1c, 2, "ldr behind an ldrd"),
    (0x1e, 1, "nop"),
    (0x20, 2, "ldr"),
    (0x22, 1, "nop"),
    (0x24, 3, "ldr at a halfword-aligned address: 2 + 1"),
    (0x28, 1, "nop"),
    (0x2a, 4, "ldr at an odd address: 2 + 2"),
    (0x2e, 1, "nop"),
    (0x30, 3, "ldrh at an odd address: 2 + 1"),
    (0x34, 1, "nop"),
    (0x36, 4, "str at an odd address: 2 + 2"),
    (0x3a, 1, "nop"),
    (0x3c, 3, "strh at an odd address: 2 + 1"),
    (0x40, 2, "ldr behind a store"),
    (0x42, 2, "unaligned ldr behind a load: (2 - 1) + 1"),
    (0x46, 4, "b: 1 + P"),
    (0x4a, 1, "cmp"),
    (0x4c, 4, "beq taken: 1 + P"),
    (0x50, 1, "bne not taken"),
    (0x52, 1, "adr.w"),
    (0x56, 1, "adds"),
    (0x58, 4, "blx r5: 1 + P"),
    (0x5c, 3, "push {r4, lr}: 1 + 2"),
    (0x5e, 6, "pop {r4, pc}: 1 + 2 + P"),
    (0x5a, 4, "b"),
    (0x60, 1, "movs"),
    (0x62, 4, "cbz taken: 1 + P"),
    (0x66, 1, "cbnz not taken"),
    (0x68, 1, "adr"),
    (0x6a, 1, "adds"),
    (0x6c, 2, "str"),
    (0x6e, 5, "ldr pc: 2 + P"),
    (0x74, 1, "movs"),
    (0x76, 1, "adr"),
    (0x78, 4, "mov pc, r5: 1 + P"),
    (0x7c, 6, "tbb: 2 + 1 + P"),
    (0x84, 6, "tbh: 2 + 1 + P"),
    (0x8e, 4, "stm of three: 1 + 3"),
    (0x90, 4, "ldmdb of three: 1 + 3"),
    (0x94, 5, "push of four: 1 + 4"),
    (0x96, 5, "pop of four: 1 + 4"),
    (0x98, 3, "push.w of two"),
    (0x9c, 3, "pop.w of two"),
    (0xa0, 1, "mul"),
    (0xa4, 1, "umull"),
    (0xa8, 1, "smlal"),
    (0xac, 1, "mla"),
    (0xb0, 6, "udiv"),
    (0xb4, 6, "sdiv"),
    (0xb8, 1, "add.w"),
    (0xbc, 1, "movw"),
    (0xc0, 1, "ubfx"),
    (0xc4, 1, "clz"),
    (0xc8, 2, "ldrex"),
    (0xcc, 2, "strex"),
    (0xd0, 1, "clrex"),
    (0xd4, 1, "mrs"),
    (0xd8, 1, "msr"),
    (0xdc, 1, "cpsid"),
    (0xde, 1, "wfi"),
    (0xe0, 1, "dmb"),
    (0xe4, 1, "dsb"),
    (0xe8, 4, "isb: 1 + P"),
    (0xec, 1, "cmp"),
    (0xee, 1, "it ne"),
    (0xf0, 1, "movne skipped"),
    (0xf2, 1, "it ne"),
    (0xf4, 1, "movwne skipped (32-bit)"),
    (0xf8, 1, "it eq"),
    (0xfa, 1, "moveq"),
];

fn trace(profile: Profile) -> (Vec<(u32, u32)>, u64) {
    let (mut cpu, mut mem) = boot(IMAGE, profile);
    let mut seen = Vec::new();
    loop {
        let pc = cpu.registers()[15] - CODE;
        match cpu.step(&mut mem) {
            Ok(cycles) => seen.push((pc, cycles)),
            Err(Stop::Bkpt(0)) => break,
            Err(stop) => panic!("unexpected {stop:?} at {pc:#x}"),
        }
        assert!(seen.len() < 1000, "runaway program");
    }
    (seen, cpu.cycles())
}

#[test]
fn m4_cycle_table() {
    let (seen, total) = trace(Profile::M4);
    for (i, (want, got)) in M4.iter().zip(&seen).enumerate() {
        assert_eq!(
            (want.0, want.1),
            *got,
            "instruction {i}: {} (offset, cycles)",
            want.2
        );
    }
    assert_eq!(seen.len(), M4.len(), "number of executed instructions");
    assert_eq!(total, M4.iter().map(|m| u64::from(m.1)).sum::<u64>());
}

#[test]
fn unit_profile_costs_one_cycle_everywhere() {
    let (seen, total) = trace(Profile::Unit);
    let path: Vec<u32> = M4.iter().map(|m| m.0).collect();
    assert_eq!(seen.iter().map(|s| s.0).collect::<Vec<_>>(), path);
    assert!(seen.iter().all(|s| s.1 == 1));
    assert_eq!(total, path.len() as u64);
}

#[test]
fn run_stops_at_the_budget_and_at_a_stop() {
    let (mut cpu, mut mem) = boot(IMAGE, Profile::M4);
    // The first three instructions cost 2 + 1 + 2: a budget of 4 ends after the third.
    let result = cpu.run(&mut mem, 4);
    assert_eq!(result.stop, None);
    assert_eq!(result.cycles, 5);
    assert_eq!(cpu.cycles(), 5);
    let rest = cpu.run(&mut mem, 100_000);
    assert_eq!(rest.stop, Some(Stop::Bkpt(0)));
    let total: u64 = M4.iter().map(|m| u64::from(m.1)).sum();
    assert_eq!(result.cycles + rest.cycles, total);
}
