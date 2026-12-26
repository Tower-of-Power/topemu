// SPDX-License-Identifier: MPL-2.0
//! Trace decisions at instruction start and the format $2 return image.

use super::{Cpu, Memory, Port, X, Z, run_to};
use crate::bus::FC_CPU;
use crate::state::{SR_S, SR_T0, SR_T1};

fn traced(memory: &mut Memory, sr: u16) -> Cpu {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(sr);
    memory.write_long(36, 0x2000);
    cpu
}

fn check_trace(memory: &mut Memory, sr: u16, start: u32, next: u32) {
    assert_eq!(memory.read_word(0x7f4), sr);
    assert_eq!(memory.read_long(0x7f6), next);
    assert_eq!(memory.read_word(0x7fa), 0x2024);
    assert_eq!(memory.read_long(0x7fc), start);
}

#[test]
fn t0_skips_untaken_branches_but_traces_a_taken_branch_to_fall_through() {
    let mut memory = Memory::new();
    let sr = SR_S | SR_T0 | Z;
    let mut cpu = traced(&mut memory, sr);
    // ST D0, BNE.S (false), TRAPV (false), BEQ.W to its own next PC.
    let code = [0x50c0, 0x6606, 0x4e76, 0x6700, 2];
    run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x2000), None);
    assert_eq!(cpu.registers.d[0], 255);
    assert_eq!(cpu.registers.sr, SR_S | Z);
    check_trace(&mut memory, sr, 0x1006, 0x100a);
}

#[test]
fn enabling_t1_traces_the_following_instruction_including_its_write() {
    let mut memory = Memory::new();
    let mut cpu = traced(&mut memory, SR_S);
    cpu.registers.a[0] = 0x300;
    let code = [0x007c, SR_T1, 0x50d8]; // ORI to SR, ST (A0)+
    run_to(&mut cpu, &mut memory, &code, Port::Byte, Some(0x2000), None);
    assert_eq!(memory.bytes[0x300], 255);
    assert_eq!(cpu.registers.a[0], 0x301);
    check_trace(&mut memory, SR_S | SR_T1, 0x1004, 0x1006);
}

#[test]
fn sr_writes_and_stop_use_the_incoming_trace_bits_and_stack_the_new_sr() {
    for mode in [SR_T0, SR_T1] {
        for opcode in [0x46fc, 0x4e72] {
            let mut memory = Memory::new();
            let mut cpu = traced(&mut memory, mode | SR_S);
            cpu.registers.usp = 0x900;
            let code = [opcode, X]; // MOVE #X,SR or STOP #X
            run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x2000), None);
            assert!(!cpu.registers.stopped);
            assert_eq!(cpu.registers.sr, SR_S | X);
            assert_eq!(cpu.registers.usp, 0x900);
            check_trace(&mut memory, X, 0x1000, 0x1004);
        }
    }
}

#[test]
fn rte_traces_the_return_after_restoring_the_stack_and_status() {
    let mut memory = Memory::new();
    let mut cpu = traced(&mut memory, SR_S | SR_T0);
    cpu.registers.a[7] = 0x7f8;
    memory.write_word(0x7f8, SR_S | Z);
    memory.write_long(0x7fa, 0x3100);
    let code = [0x4e73];
    run_to(&mut cpu, &mut memory, &code, Port::Byte, Some(0x2000), None);
    assert_eq!(cpu.registers.a[7], 0x7f4);
    check_trace(&mut memory, SR_S | Z, 0x1000, 0x3100);
}

#[test]
fn breakpoint_traces_only_the_replacement_instruction() {
    for (mode, replacement, end, next) in [
        (SR_T0, 0x50c0, 0x1002, 0x1002), // ST D0
        (SR_T0, 0x6006, 0x2000, 0x1008), // BRA.S
        (SR_T1, 0x50c0, 0x2000, 0x1002),
    ] {
        let mut memory = Memory::new();
        let mut cpu = traced(&mut memory, SR_S | mode);
        memory.write_word(28, replacement);
        let code = [0x484f];
        let cycles = run_to(&mut cpu, &mut memory, &code, Port::Word, Some(end), None);
        assert_eq!(cycles[0], (28, false, 2, FC_CPU));
        if replacement == 0x50c0 {
            assert_eq!(cpu.registers.d[0], 255);
        }
        if end == 0x1002 {
            assert_eq!(cpu.registers.a[7], 0x800);
        } else {
            check_trace(&mut memory, SR_S | mode, 0x1000, next);
        }
    }
}

#[test]
fn rejected_opcodes_and_odd_targets_do_not_trace() {
    for (sr, opcode, offset, sp) in [
        (SR_S | SR_T1, 0x4afc, 16, 0x7f8), // ILLEGAL
        (SR_T1, 0x4e73, 32, 0x7f8),        // user RTE
        (SR_S | SR_T1, 0xf000, 44, 0x7f8), // absent PMMU
        (SR_S | SR_T1, 0x6001, 12, 0x7e0), // odd branch
    ] {
        let mut memory = Memory::new();
        let mut cpu = traced(&mut memory, sr);
        memory.write_long(offset, 0x2100);
        let code = [opcode, 0];
        run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2100), None);
        assert_eq!(cpu.registers.a[7], sp);
        assert_eq!(memory.read_word(sp), sr);
        assert!(!cpu.pending.trace_pending);
    }
}
