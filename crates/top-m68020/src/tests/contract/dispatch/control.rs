// SPDX-License-Identifier: MPL-2.0
//! Control transfers with a cut at every step and between stack cycles.

use super::{Cpu, DATA, Memory, N, Port, X, Z, program, run_to};
use crate::bus::Pipe;

#[test]
fn all_conditions_write_only_the_low_byte_and_preserve_flags() {
    // With only N and X set, T, HI, CC, NE, VC, MI, LT and LE hold.
    for condition in 0..16 {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.d[3] = 0x1234_5678;
        cpu.registers.set_ccr(X | N);
        let code = [0x50c3 | (condition << 8)];
        assert!(program(&mut cpu, &mut memory, &code, Port::Long).is_empty());
        let set = matches!(condition, 0 | 2 | 4 | 6 | 8 | 11 | 13 | 15);
        assert_eq!(cpu.registers.d[3], 0x1234_5600 | (u32::from(set) * 255));
        assert_eq!(cpu.registers.sr & 31, X | N);
    }
}

#[test]
fn dbcc_loops_then_expires_and_scc_writes_without_a_read() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[0] = 0x1234_0001;
    cpu.registers.a[7] = 0x200;
    memory.bytes[0x200] = 0xaa;
    // ST D1, DBF D0,$1000, DBT D0,odd, SF (A7)+
    let code = [0x50c1, 0x51c8, 0xfffc, 0x50c8, 1, 0x51df];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(cycles, [(0x200, true, 1, DATA)]);
    assert_eq!(cpu.registers.d[0], 0x1234_ffff);
    assert_eq!(cpu.registers.d[1], 255);
    assert_eq!(cpu.registers.a[7], 0x202);
    assert_eq!(memory.bytes[0x200], 0);
}

#[test]
fn taken_branches_flush_the_pipe_and_untaken_ones_keep_the_next_word() {
    for (code, pc) in [
        (&[0x6006][..], 0x1008),
        (&[0x6600, 0xfff0], 0x0ff2),
        (&[0x60ff, 1, 2], 0x1_1004),
        (&[0x6600, 2], 0x1004), // taken even though PC equals fall-through
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Word, Some(pc), None);
        assert!(cycles.is_empty());
        assert_eq!(cpu.bus.pipe, Pipe::empty(pc));
    }
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(Z);
    memory.write_word(0x1002, 0x50c0);
    assert!(program(&mut cpu, &mut memory, &[0x6601], Port::Long).is_empty());
    assert_eq!(cpu.bus.pipe.peek(), Some((0x50c0, 0x1002)));
}

#[test]
fn long_bsr_and_indirect_jsr_push_the_complete_return_pc_before_rts() {
    for (code, next) in [
        (&[0x61ff, 0xffff, 0xfffc][..], 0x1008),
        (&[0x4eb0, 0x0173, 0, 16, 0, 4], 0x100e),
    ] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x803;
        cpu.registers.a[0] = 0x200;
        memory.write_long(0x210, 0x0ffc);
        memory.write_word(0x1000, 0x4e75); // RTS
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Byte, Some(0x1000), None);
        assert_eq!(cpu.registers.a[7], 0x7ff);
        assert_eq!(memory.read_long(0x7ff), next);
        assert_eq!(cycles.iter().filter(|cycle| cycle.1).count(), 4);
        assert_eq!(cycles.len(), if next == 0x1008 { 4 } else { 8 });
        let reads = run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(next), None);
        assert_eq!(reads.len(), 4);
        assert_eq!(cpu.registers.a[7], 0x803);
        assert_eq!(cpu.bus.pipe, Pipe::empty(next));
    }
}

#[test]
fn link_and_unlink_use_the_saved_frame_pointer_including_a7_aliases() {
    for (code, next) in [
        (&[0x4e56, 0xfff0][..], 0x1004),
        (&[0x480e, 0xffff, 0xfff0], 0x1006),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[6] = 0x1234_5678;
        cpu.registers.a[7] = 0x800;
        memory.write_word(next, 0x4e5e);
        program(&mut cpu, &mut memory, code, Port::Word);
        assert_eq!(&cpu.registers.a[6..], &[0x7fc, 0x7ec]);
        assert_eq!(memory.read_long(0x7fc), 0x1234_5678);
        run_to(&mut cpu, &mut memory, &[], Port::Word, Some(next + 2), None);
        assert_eq!(&cpu.registers.a[6..], &[0x1234_5678, 0x800]);
    }
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    program(&mut cpu, &mut memory, &[0x4e57, 0, 0x4e5f], Port::Byte);
    assert_eq!(memory.read_long(0x7fc), 0x800);
    assert_eq!(cpu.registers.a[7], 0x800);
}

#[test]
fn rtd_and_rtr_pop_in_order_and_jmp_does_not_read_its_destination() {
    for (code, sp, flags, reads) in [
        (&[0x4e74, 0xfffa][..], 0x7fe, 0, 2), // RTD #-6
        (&[0x4e77], 0x806, X | Z, 3),         // RTR
        (&[0x4efa, 0x1fe], 0x800, 0, 0),      // JMP ($1fe,PC)
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        memory.write_word(0x800, 0xffe0 | X | Z);
        memory.write_long(if flags == 0 { 0x800 } else { 0x802 }, 0x1200);
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Word, Some(0x1200), None);
        assert_eq!(cpu.registers.a[7], sp);
        assert_eq!(cpu.registers.sr, 0x2700 | flags);
        assert_eq!(cycles.len(), reads);
    }
}

#[test]
fn odd_call_target_faults_after_the_push_and_before_any_target_fetch() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x200c, 0x3000);
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x6103],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cycles[0], (0x7fc, true, 4, DATA));
    assert_eq!(memory.read_long(0x7fc), 0x1002);
    assert_eq!(cpu.registers.a[7], 0x7dc);
    assert_eq!(memory.read_word(0x7dc), 0x2700);
    assert_eq!(memory.read_long(0x7de), 0x1005);
    assert_eq!(memory.read_word(0x7e2), 0xa00c);
    assert_eq!(memory.read_word(0x7e6), 0x3000);
    assert_eq!(cycles.len(), 18);
    assert_eq!(cycles[17], (0x200c, false, 4, DATA));
}
