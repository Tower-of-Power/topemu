// SPDX-License-Identifier: MPL-2.0
//! IPL sampling, acknowledge cycles and exception priority (UM figs.
//! 5-31–5-34 and 6-2–6-5, table 6-4).

use super::super::{grant, run_until_waiting};
use super::{Cpu, DATA, Memory, Port, X, cut, program, run_to};
use crate::bus::FC_CPU;
use crate::pending::{EXCEPTION_ACK, EXCEPTION_IDLE, EXCEPTION_STACK};
use crate::state::{SR_I, SR_S, SR_T0};

fn stop(memory: &mut Memory, sr: u16) -> Cpu {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x800;
    program(&mut cpu, memory, &[0x4e72, sr], Port::Long);
    assert!(cpu.registers.stopped);
    cpu
}

#[test]
fn two_matching_samples_wake_stop_and_avec_stacks_the_old_mask() {
    for level in 1..=7 {
        let mut memory = Memory::new();
        let old = SR_S | (u16::from(level - 1) << 8) | X;
        let mut cpu = stop(&mut memory, old);
        cpu.registers.vbr = 0x200;
        let offset = 4 * (24 + u16::from(level));
        memory.write_long(0x200 + u32::from(offset), 0x2000);
        cpu.run_with_ipl(1, 7);
        cpu.run_with_ipl(3, level - 1);
        assert!(cpu.registers.stopped);
        assert_eq!(cpu.pending.ipl, level - 1);
        cpu.run_with_ipl(1, level);
        cut(&mut cpu);
        assert!(cpu.registers.stopped);
        assert_eq!(cpu.run(1).clocks, 1);
        assert!(!cpu.registers.stopped);
        assert_eq!(cpu.pending.exception_step, EXCEPTION_ACK);
        assert_eq!(cpu.registers.interrupt_mask(), u16::from(level));
        assert!(!cpu.autovector_interrupt());
        run_until_waiting(&mut cpu);
        let ack = cpu.waiting_transfer().unwrap();
        assert_eq!(ack.function_code, FC_CPU);
        assert_eq!(ack.driven_address(), 0x00ff_fff1 | (u32::from(level) << 1));
        assert_eq!((ack.write, ack.size), (false, 1));
        cut(&mut cpu);
        cpu.run_with_ipl(4, 0);
        assert_eq!(cpu.waiting_transfer(), Some(ack));
        assert!(cpu.autovector_interrupt());
        assert!(!cpu.reject_interrupt());
        cut(&mut cpu);
        run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2000), None);
        assert_eq!(memory.read_word(0x7f8), old);
        assert_eq!(memory.read_long(0x7fa), 0x1004);
        assert_eq!(memory.read_word(0x7fe), offset);
        assert_eq!(cpu.registers.sr, old + 0x100);
    }
}

#[test]
fn even_level_ack_uses_the_low_byte_of_each_port_and_berr_is_spurious() {
    for (port, vector) in [
        (Some(Port::Byte), 0x41),
        (Some(Port::Word), 0x42),
        (Some(Port::Long), 0x44),
        (None, 24),
    ] {
        let mut memory = Memory::new();
        let mut cpu = stop(&mut memory, SR_S);
        memory.write_long(u32::from(vector) * 4, 0x2000);
        cpu.run_with_ipl(2, 4);
        run_until_waiting(&mut cpu);
        cut(&mut cpu);
        if let Some(port) = port {
            cpu.complete_waiting_transfer(0x4142_4344, port);
        } else {
            assert!(cpu.reject_interrupt());
        }
        assert_eq!(cpu.pending.exception_step, EXCEPTION_STACK);
        assert_eq!(cpu.pending.vector, vector);
        run_to(&mut cpu, &mut memory, &[], Port::Word, Some(0x2000), None);
        assert_eq!(cpu.registers.sr, 0x2400);
        assert_eq!(memory.read_word(0x7fe), u16::from(vector) * 4);
    }
}

#[test]
fn seven_needs_a_new_edge_or_a_lower_mask_to_repeat() {
    let mut memory = Memory::new();
    let mut cpu = stop(&mut memory, SR_S | SR_I);
    memory.write_long(124, 0x2000);
    cpu.run_with_ipl(2, 7);
    run_until_waiting(&mut cpu);
    assert!(cpu.autovector_interrupt());
    let mut held = cpu;
    memory.write_long(0x2000, 0x027c_feff); // ANDI #$feff,SR
    run_to(&mut held, &mut memory, &[], Port::Long, Some(0x2000), None);
    run_until_waiting(&mut held);
    assert_eq!(held.pending.saved_pc, 0x2004);
    assert_eq!(held.pending.saved_sr, 0x2600);
    assert_eq!(held.pending.exception_step, EXCEPTION_ACK);

    memory.write_long(0x2000, 0x4e72_2700); // STOP at mask 7
    run_to(&mut cpu, &mut memory, &[], Port::Long, Some(0x2004), None);
    assert!(cpu.registers.stopped);
    assert_eq!(cpu.registers.a[7], 0x7f8);
    // One low sample cannot rearm the nonmaskable transition.
    cpu.run_with_ipl(1, 3);
    cpu.run_with_ipl(2, 7);
    assert_eq!(cpu.pending.exception_step, EXCEPTION_IDLE);
    assert_eq!(cpu.pending.ipl, 7);
    cpu.run_with_ipl(2, 3);
    assert_eq!(cpu.pending.ipl, 3);
    cpu.run_with_ipl(2, 7);
    run_until_waiting(&mut cpu);
    assert_eq!(cpu.pending.exception_step, EXCEPTION_ACK);
    assert_eq!(cpu.pending.saved_pc, 0x2004);
    assert_eq!(cpu.pending.saved_sr, 0x2700);
}

#[test]
fn pending_level_survives_a_wait_and_never_splits_a_locked_instruction() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_sr(SR_S);
    cpu.registers.a[0] = 0x200;
    cpu.registers.a[7] = 0x800;
    memory.write_word(0x1000, 0x4ad0); // TAS (A0)
    assert_eq!(cpu.run_with_ipl(8, 7).clocks, 0);
    assert_eq!(cpu.pending.ipl_previous, 0);
    run_until_waiting(&mut cpu);
    grant(&mut cpu, &mut memory);
    run_until_waiting(&mut cpu);
    if cpu.waiting_transfer().unwrap().function_code != DATA {
        grant(&mut cpu, &mut memory);
        run_until_waiting(&mut cpu);
    }
    let read = cpu.waiting_transfer().unwrap();
    assert!(cpu.rmw_locked());
    cpu.run_with_ipl(2, 3);
    cpu.run_with_ipl(2, 5);
    cpu.run_with_ipl(2, 0);
    cut(&mut cpu);
    assert_eq!(cpu.waiting_transfer(), Some(read));
    assert!(cpu.pending.interrupt_pending);
    assert!(!cpu.autovector_interrupt());
    cpu.complete_waiting_transfer(0, Port::Long);
    run_until_waiting(&mut cpu);
    let write = cpu.waiting_transfer().unwrap();
    assert!(write.write && cpu.rmw_locked());
    assert_eq!(write.data, 0x80);
    cpu.complete_waiting_transfer(0, Port::Long);
    run_until_waiting(&mut cpu);
    assert!(!cpu.rmw_locked());
    assert_eq!(cpu.pending.exception_step, EXCEPTION_ACK);
    assert_eq!(cpu.registers.interrupt_mask(), 5);
    assert_eq!(cpu.pending.saved_pc, 0x1002);
}

#[test]
fn a_higher_request_during_ack_waits_for_the_first_handlers_prefetch() {
    let mut memory = Memory::new();
    let mut cpu = stop(&mut memory, SR_S);
    memory.write_long(0x68, 0x2000); // level 2 autovector
    memory.write_word(0x2000, 0x50c0); // ST D0 must not execute
    memory.bytes[0x3ffd] = 0x62; // level 6 supplies vector $62
    memory.write_long(0x188, 0x2100);
    cpu.run_with_ipl(2, 2);
    run_until_waiting(&mut cpu);
    cpu.run_with_ipl(2, 6);
    cut(&mut cpu);
    assert_eq!(cpu.waiting_transfer().unwrap().address, 0xffff_fff5);
    assert!(cpu.autovector_interrupt());
    let cycles = run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2100), None);
    assert_eq!(cycles[8], (0x68, false, 1, DATA));
    assert_eq!(cycles[12], (0xffff_fffd, false, 1, FC_CPU));
    assert_eq!(cpu.registers.d[0], 0);
    assert_eq!(memory.read_word(0x7f0), 0x2200);
    assert_eq!(memory.read_long(0x7f2), 0x2000);
    assert_eq!(cpu.registers.sr, 0x2600);
}

#[test]
fn simultaneous_trap_trace_and_interrupt_stack_in_priority_order() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T0 | X);
    memory.write_word(0x1000, 0x4e40); // TRAP #0
    memory.write_long(0x80, 0x2000);
    memory.write_long(36, 0x2100);
    memory.bytes[0x3ff7] = 0x55; // byte port during level 3 IACK
    memory.write_long(0x154, 0x2200);
    for address in [0x2000, 0x2100, 0x2200] {
        memory.write_word(address, 0x4e73); // RTE
    }
    run_until_waiting(&mut cpu);
    grant(&mut cpu, &mut memory);
    cpu.run_with_ipl(2, 3);
    let cycles = run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x2200), None);
    assert_eq!(cycles[8], (0x80, false, 1, DATA));
    assert_eq!(cycles[24], (36, false, 1, DATA));
    assert_eq!(cycles[28], (0xffff_fff7, false, 1, FC_CPU));
    assert_eq!(cycles[37], (0x154, false, 1, DATA));
    assert_eq!(cpu.registers.a[7], 0x7e4);
    assert_eq!(cpu.registers.sr, 0x2310);
    assert_eq!(memory.read_word(0x7f8), 0x6010);
    assert_eq!(memory.read_long(0x7fa), 0x1002);
    assert_eq!(memory.read_long(0x7ee), 0x2000);
    assert_eq!(memory.read_word(0x7f2), 0x2024);
    assert_eq!(memory.read_long(0x7f4), 0x1000);
    assert_eq!(memory.read_long(0x7e6), 0x2100);
    assert_eq!(memory.read_word(0x7ea), 0x154);
    cpu.run_with_ipl(2, 0);
    for target in [0x2100, 0x2000, 0x1002] {
        run_to(&mut cpu, &mut memory, &[], Port::Word, Some(target), None);
    }
    assert_eq!(cpu.registers.a[7], 0x800);
    assert_eq!(cpu.registers.sr, SR_S | SR_T0 | X);
}
