// SPDX-License-Identifier: MPL-2.0
use std::{hint::black_box, time::Instant};

use top_w65c816::{Cpu, CycleCompletion, CycleKind, InterruptLines, Registers};

#[test]
#[ignore = "run in release mode to measure instructions per second"]
fn instructions_per_second() {
    // INX; TXA; ADC #$07; STA $1000; BRA back to INX.
    let program = [0xe8, 0x8a, 0x69, 0x07, 0x8d, 0x00, 0x10, 0x80, 0xf7];
    let mut memory = [0; 8192];
    memory[..program.len()].copy_from_slice(&program);
    let mut cpu = Cpu::from_registers(Registers {
        a: 0,
        x: 0,
        y: 0,
        s: 0x1ff,
        d: 0,
        pc: 0,
        k: 0,
        dbr: 0,
        p: 0x34,
        e: true,
    });
    let lines = InterruptLines::default();
    let instructions = 5_000_000;
    let start = Instant::now();
    for _ in 0..instructions {
        loop {
            let cycle = cpu.propose_cycle(lines).unwrap();
            let data = if cycle.kind == CycleKind::Internal {
                0
            } else {
                let cell = &mut memory[usize::try_from(cycle.addr).unwrap()];
                if cycle.is_write() {
                    *cell = cycle.data;
                }
                *cell
            };
            let _ = cpu.complete_cycle(CycleCompletion { data, lines });
            if cpu.at_instruction_boundary() {
                break;
            }
        }
    }
    let elapsed = start.elapsed().as_nanos().max(1);
    black_box((cpu, memory[0x1000]));
    let ips = instructions * 1_000_000_000 / elapsed;
    eprintln!("{instructions} instructions in {elapsed} ns ({ips} instructions/s)");
}
