// SPDX-License-Identifier: MPL-2.0
//! Instruction cache and bus observations, including saved partial fills.

use super::super::run_until_waiting;
use super::{Cpu, DATA, Memory, PROGRAM, Port, cut, program, run_to};
use crate::bus::{FC_USER_PROGRAM, Pipe};
use crate::exception::{Frame, Vector};
use crate::state::{CACR_C, CACR_CE, CACR_E, CACR_F};

#[test]
fn an_odd_word_miss_replaces_the_whole_line_only_on_the_last_grant() {
    let mut cpu = Cpu::new(0xffff_fffe);
    cpu.registers.cacr = CACR_E;
    // Same external address, different internal A31..24.
    let alias = 0x00ff_fffc;
    cpu.cache.fill(alias, true, 0x1234_5678);
    let previous = cpu.cache;
    let line = 0x4afc_60fe_u32; // ILLEGAL, BRA.S to itself
    for (offset, byte) in (0..4).zip(line.to_be_bytes()) {
        run_until_waiting(&mut cpu);
        let cycle = cpu.waiting_transfer().unwrap();
        assert_eq!(cycle.address, 0xffff_fffc + offset);
        assert_eq!(cycle.driven_address(), alias + offset);
        assert_eq!(cycle.function_code, PROGRAM);
        assert_eq!(cpu.cache, previous);
        assert_eq!(cpu.bus.pipe.filled, 0);
        cut(&mut cpu);
        cpu.complete_waiting_transfer(u32::from(byte) << 24, Port::Byte);
        cut(&mut cpu);
    }
    assert_eq!(cpu.cache.lookup(alias, true), None);
    assert_eq!(cpu.cache.lookup(0xffff_fffc, true), Some(line));
    assert_eq!(cpu.bus.pipe.peek(), Some((0x60fe, 0xffff_fffe)));
    assert_eq!(cpu.bus.pipe.next_address, 0);
    // Each taken branch discards the pipe. Only a hit can keep the
    // loop running without a second external fetch.
    assert_eq!(cpu.run(64).clocks, 64);
    assert!(cpu.bus.transfer.is_none());
    assert_eq!(cpu.registers.pc, 0xffff_fffe);
}

#[test]
fn freeze_serves_hits_and_preserves_a_conflicting_line_on_a_miss() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.cacr = CACR_E | CACR_F;
    cpu.cache.fill(0x1000, true, 0x6000_00fe); // BRA.W $1100
    let frozen = cpu.cache;
    memory.write_long(0x1100, 0x6000_fefe); // BRA.W $1000
    run_until_waiting(&mut cpu);
    let fetch = cpu.waiting_transfer().unwrap();
    assert_eq!(fetch.address, 0x1100);
    assert_eq!(cpu.registers.pc, 0x1100);
    cpu.complete_waiting_transfer(memory.read_cycle(fetch, Port::Long), Port::Long);
    cut(&mut cpu);
    assert_eq!(cpu.cache, frozen);
    run_until_waiting(&mut cpu);
    assert_eq!(cpu.waiting_transfer().unwrap().address, 0x1100);
    assert_eq!(cpu.cache, frozen);
}

#[test]
fn disabled_fetch_bypasses_the_entry_and_reenabling_recovers_it() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.cache.fill(0x1000, true, 0x6006_4afc); // BRA.S $1008
    cpu.registers.d[0] = u32::from(CACR_E);
    let code = [
        0x4e7b, 0x0002, // MOVEC D0,CACR
        0x60fa, // BRA.S $1000
    ];
    run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x1008), None);
    assert_eq!(cpu.registers.cacr, CACR_E);
    assert_eq!(cpu.cache.lookup(0x1000, true), Some(0x6006_4afc));
    assert_eq!(cpu.cache.lookup(0x1004, true), Some(0x60fa_0000));
    cpu.begin_reset();
    assert_eq!(cpu.cache.valid, 0);
    assert_eq!(cpu.registers.cacr, 0);
    assert_eq!(cpu.bus.pipe, Pipe::empty(0));
}

#[test]
fn a_privilege_change_refetches_with_the_new_fc2_tag() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.cacr = CACR_E;
    cpu.cache.fill(0x1000, true, 0x46fc_0000); // MOVE #0,SR
    cpu.cache.fill(0x1004, true, 0x4afc_4afc);
    cpu.cache.fill(0x1008, true, 0x4afc_4afc);
    memory.write_long(0x1004, 0x6002_0000);
    run_until_waiting(&mut cpu);
    let fetch = cpu.waiting_transfer().unwrap();
    assert_eq!(fetch.address, 0x1004);
    assert_eq!(fetch.function_code, FC_USER_PROGRAM);
    assert_eq!(cpu.bus.pipe, Pipe::empty(0x1004));
    cpu.complete_waiting_transfer(memory.read_cycle(fetch, Port::Long), Port::Long);
    assert_eq!(cpu.cache.lookup(0x1004, true), None);
    assert_eq!(cpu.cache.lookup(0x1004, false), Some(0x6002_0000));
}

#[test]
fn a_program_space_operand_still_uses_the_external_bus() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.cacr = CACR_E;
    cpu.registers.sfc = PROGRAM;
    cpu.registers.a[0] = 0x240;
    cpu.cache.fill(0x240, true, 0xaaaa_5555);
    memory.write_long(0x240, 0x1234_5678);
    let code = [0x0e90, 0x1000]; // MOVES.L (A0),D1
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(cycles, [(0x240, false, 4, PROGRAM)]);
    assert_eq!(cpu.registers.d[1], 0x1234_5678);
    assert_eq!(cpu.cache.lookup(0x240, true), Some(0xaaaa_5555));
}

#[test]
fn cached_handler_fills_all_three_stages_after_an_uncached_vector_read() {
    let mut memory = Memory::new();
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.cacr = CACR_E;
    cpu.registers.a[7] = 0x800;
    cpu.cache.fill(0x80, true, 0x3000);
    memory.write_long(0x80, 0x2002);
    cpu.cache.fill(0x2000, true, 0x4afc_60ff); // BRA.L $2020
    cpu.cache.fill(0x2004, true, 0x0000_001c);
    let before = cpu.cache;
    cpu.take_exception(Vector::trap(0), Frame::Short, 0x1002, 0x1000);
    let cycles = run_to(&mut cpu, &mut memory, &[], Port::Long, Some(0x2020), None);
    assert_eq!(cycles.len(), 5);
    assert_eq!(cycles[4], (0x80, false, 4, DATA));
    assert_eq!(cpu.cache, before);
}

#[test]
fn self_modification_stays_hidden_across_jumps_until_movec_clears_the_line() {
    for control in [
        CACR_E | CACR_CE,
        CACR_E | CACR_F | CACR_CE,
        CACR_CE,
        CACR_E | CACR_C,
        CACR_F | CACR_C | CACR_CE,
    ] {
        let mut memory = Memory::new();
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[0] = u32::from(CACR_E);
        cpu.registers.d[1] = 0xff00_010b; // same CAAR index as $1008
        cpu.registers.d[2] = u32::from(control);
        cpu.registers.a[0] = 0x1008;
        cpu.registers.a[1] = 0x100c;
        let code = [
            0x4e7b, 0x0002, // MOVEC D0,CACR
            0x4e7b, 0x1802, // MOVEC D1,CAAR
            0x50c3, 0x4ed1, // ST D3, JMP (A1)
            0x0850, 0x0000, // BCHG #0,(A0) changes ST to SF
            0x4ed0, // JMP (A0)
        ];
        let cycles = run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x1010), None);
        assert_eq!(cycles, [(0x1008, false, 1, DATA), (0x1008, true, 1, DATA)]);
        assert_eq!(memory.read_word(0x1008), 0x51c3);
        assert_eq!(cpu.cache.lookup(0x1008, true), Some(0x50c3_4ed1));
        assert_eq!(cpu.registers.d[3], 255);

        // Jump back through a fresh pipe to execute the stale ST.
        cpu.registers.d[3] = 0;
        cpu.registers.a[1] = 0x1020;
        memory.write_long(0x1020, 0x4e7b_2002); // MOVEC D2,CACR
        memory.write_word(0x1024, 0x4ed0); // JMP (A0)
        run_to(&mut cpu, &mut memory, &[], Port::Word, Some(0x1020), None);
        assert_eq!(cpu.registers.d[3], 255);
        run_to(&mut cpu, &mut memory, &[], Port::Word, Some(0x1024), None);
        assert_eq!(cpu.registers.cacr, control & (CACR_E | CACR_F));
        assert_eq!(cpu.cache.lookup(0x1008, true), None);
        if control & CACR_C != 0 {
            assert_eq!(cpu.cache.valid, 0);
        } else {
            assert_eq!(cpu.cache.lookup(0x100c, true), Some(0x0850_0000));
        }

        // The next jump now sees SF, even with fills frozen or disabled.
        run_to(&mut cpu, &mut memory, &[], Port::Byte, Some(0x100a), None);
        assert_eq!(cpu.registers.d[3], 0);
        let refill = (cpu.registers.cacr == CACR_E).then_some(0x51c3_4ed1);
        assert_eq!(cpu.cache.lookup(0x1008, true), refill);
    }
}
