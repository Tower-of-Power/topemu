// SPDX-License-Identifier: MPL-2.0
//! System instructions, their visible bus cycles and saved continuations.

use super::super::{grant, run_until_waiting};
use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, X, Z, cut, program, run_to};
use crate::bus::{FC_CPU, FC_USER_PROGRAM};
use crate::state::{CACR_CE, CACR_F, SR_M, SR_S};

#[test]
fn privilege_precedes_extension_checks_address_updates_and_bus_operands() {
    for op in [
        0x4e7a, 0x4e7b, // MOVEC, including a bad register code
        0x0e98, 0x0eb0, // MOVES.L (A0)+ and indexed
        0x40e0, 0x46d8, // MOVE SR,-(A0) and MOVE (A0)+,SR
        0x4e60, 0x4e68, // MOVE to and from USP
        0x007c, 0x027c, 0x0a7c, // ORI, ANDI, EORI to SR
        0x4e72, 0x4e70, // STOP and RESET
    ] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.usp = 0x900;
        cpu.registers.a[0] = 0x300;
        cpu.registers.set_sr(X);
        memory.write_long(32, 0x2000);
        let code = [op, 0x0fff];
        let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
        assert_eq!(cycles.len(), 5, "opcode {op:#06x}");
        assert_eq!(cycles[0], (0x7fe, true, 2, DATA));
        assert_eq!(cycles[4], (32, false, 4, DATA));
        assert_eq!(memory.read_word(0x7f8), X);
        assert_eq!(memory.read_long(0x7fa), 0x1002);
        assert_eq!(memory.read_word(0x7fe), 32);
        assert_eq!(cpu.registers.a[0], 0x300);
        assert_eq!(cpu.registers.usp, 0x900);
        assert!(!cpu.registers.stopped);
        assert!(!cpu.reset_output());
    }
}

#[test]
fn movec_round_trips_all_eight_controls_and_clears_the_selected_entry() {
    for (code, value, expected) in [
        (0, 0xff, 7),
        (1, 0xfa, 2),
        (2, u32::from(CACR_F | CACR_CE), u32::from(CACR_F)),
        (0x800, 0x2000, 0x2000),
        (0x801, 0x4000, 0x4000),
        (0x802, 0x80, 0x80),
        (0x803, 0x900, 0x900),
        (0x804, 0x800, 0x800),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.caar = 4;
        cpu.cache.fill(0x300, true, 1);
        cpu.cache.fill(0x304, true, 2);
        cpu.registers.a[2] = value;
        // MOVEC A2,Rc then MOVEC Rc,D3
        let words = [0x4e7b, 0xa000 | code, 0x4e7a, 0x3000 | code];
        assert!(program(&mut cpu, &mut memory, &words, Port::Long).is_empty());
        assert_eq!(cpu.registers.d[3], expected);
        if code == 2 {
            assert_eq!(cpu.cache.lookup(0x300, true), Some(1));
            assert_eq!(cpu.cache.lookup(0x304, true), None);
        }
        if code == 0x804 {
            assert_eq!(cpu.registers.a[7], 0x800);
        }
    }
}

#[test]
fn illegal_movec_and_illegal_stack_the_opcode_pc() {
    for code in [&[0x4e7a, 0x0805][..], &[0x4e7b, 0x0fff], &[0x4afc]] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        memory.write_long(16, 0x2000);
        run_to(&mut cpu, &mut memory, code, Port::Long, Some(0x2000), None);
        assert_eq!(memory.read_long(0x7fa), 0x1000);
        assert_eq!(memory.read_word(0x7fe), 16);
    }
}

#[test]
fn moves_keeps_the_alternate_function_code_across_each_split() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.sfc = FC_USER_PROGRAM;
    cpu.registers.dfc = FC_USER_DATA;
    cpu.registers.a[0] = 0x201;
    cpu.registers.d[1] = 0x1234_5678;
    cpu.registers.set_ccr(X | V);
    memory.write_word(0x201, 0x8001);
    memory.bytes[0x203] = 0x99;
    let code = [
        0x0e58, 0x9000, // MOVES.W (A0)+,A1
        0x0e18, 0x1000, // MOVES.B (A0)+,D1
        0x0e98, 0x8800, // MOVES.L A0,(A0)+
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!(cycles.len(), 7);
    for (index, &cycle) in cycles.iter().enumerate() {
        let address = 0x201 + u32::try_from(index).unwrap();
        let space = if index < 3 {
            FC_USER_PROGRAM
        } else {
            FC_USER_DATA
        };
        assert_eq!(cycle, (address, index >= 3, 1, space));
    }
    assert_eq!(cpu.registers.a[1], 0xffff_8001);
    assert_eq!(cpu.registers.d[1], 0x1234_5699);
    assert_eq!(cpu.registers.a[0], 0x208);
    assert_eq!(memory.read_long(0x204), 0x208);
    assert_eq!(cpu.registers.sr & 31, X | V);
}

#[test]
fn ccr_moves_and_immediate_logic_are_available_in_user_mode() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_sr(0);
    cpu.registers.d[0] = 0xaaaa_ffff;
    cpu.registers.a[0] = 0x200;
    let code = [
        0x44fc,
        0xff10, // MOVE #$ff10,CCR
        0x003c,
        N | C,
        0x023c,
        X | N,
        0x0a3c,
        N | Z,  // ORI, ANDI, EORI
        0x42d8, // MOVE CCR,(A0)+
        0x44c1, // MOVE D1,CCR
        0x44e0, // MOVE -(A0),CCR
        0x42c0, // MOVE CCR,D0
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(
        cycles,
        [
            (0x200, true, 2, FC_USER_DATA),
            (0x200, false, 2, FC_USER_DATA)
        ]
    );
    assert_eq!(cpu.registers.sr, X | Z);
    assert_eq!(cpu.registers.d[0], 0xaaaa_0014);
    assert_eq!(cpu.registers.a[0], 0x200);
}

#[test]
fn status_changes_select_the_active_stack_and_transfer_whole_words() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.a[0] = 0x900;
    cpu.registers.msp = 0xa00;
    memory.write_word(0x1022, SR_S | SR_M | X);
    let code = [
        0x46fa, 32,     // MOVE (32,PC),SR
        0x40e7, // MOVE SR,-(A7)
        0x4e60, 0x4e69, // MOVE A0,USP then MOVE USP,A1
        0x007c, Z, 0x0a7c, X, 0x027c, 0xefff, // clear M
        0x40c2, // MOVE SR,D2
        0x46fc, 0, // MOVE #0,SR switches to USP
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [(0x1022, false, 2, PROGRAM), (0x9fe, true, 2, DATA)]
    );
    assert_eq!(memory.read_word(0x9fe), SR_S | SR_M | X);
    assert_eq!(cpu.registers.a[1], 0x900);
    assert_eq!(cpu.registers.d[2], u32::from(SR_S | Z));
    assert_eq!(cpu.registers.msp, 0x9fe);
    assert_eq!(cpu.registers.isp, 0x800);
    assert_eq!(cpu.registers.a[7], 0x900);
    assert_eq!(cpu.registers.sr, 0);
}

#[test]
fn instruction_traps_stack_the_pc_past_all_extensions() {
    for (words, vector, next) in [
        (&[0x4e4b][..], 43, 0x1002),  // TRAP #11
        (&[0x4e76], 7, 0x1002),       // TRAPV
        (&[0x59fc], 7, 0x1002),       // TRAPVS
        (&[0x50fa, 1], 7, 0x1004),    // TRAPT.W
        (&[0x50fb, 1, 2], 7, 0x1006), // TRAPT.L
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.set_ccr(V);
        cpu.registers.a[7] = 0x800;
        cpu.registers.vbr = 0x200;
        memory.write_long(0x200 + vector * 4, 0x2000);
        run_to(&mut cpu, &mut memory, words, Port::Long, Some(0x2000), None);
        let sp = cpu.registers.a[7];
        assert_eq!(memory.read_long(sp + 2), next);
        if vector == 7 {
            assert_eq!(sp, 0x7f4);
            assert_eq!(memory.read_word(sp + 6), 0x201c);
            assert_eq!(memory.read_long(sp + 8), 0x1000);
        } else {
            assert_eq!(sp, 0x7f8);
            assert_eq!(memory.read_word(sp + 6), 43 * 4);
        }
    }
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    let code = [
        0x4e76, 0x51fb, 0x4afc, 0x4afc, 0x51fa, 0x4afc, 0x51fc, 0x50c0,
    ];
    assert!(program(&mut cpu, &mut memory, &code, Port::Word).is_empty());
    assert_eq!(cpu.registers.d[0], 0xff);
}

#[test]
fn reset_prefetches_three_words_before_executing_a_single_word_opcode() {
    for pc in [0x1000, 0x1002] {
        let mut cpu = Cpu::new(0);
        let mut memory = Memory::new();
        memory.write_long(0, 0x800);
        memory.write_long(4, pc);
        memory.write_word(pc, 0x50c0); // ST D0
        memory.write_word(pc + 2, 0x50c1); // ST D1
        memory.write_word(pc + 4, 0x4afc); // ILLEGAL
        cpu.begin_reset();
        for address in [0, 4] {
            run_until_waiting(&mut cpu);
            assert_eq!(cpu.waiting_transfer().unwrap().address, address);
            grant(&mut cpu, &mut memory);
        }
        cut(&mut cpu);
        // A 16-bit port splits each aligned prefetch into two cycles.
        for address in [0x1000, 0x1002, 0x1004, 0x1006] {
            run_until_waiting(&mut cpu);
            cut(&mut cpu);
            let transfer = cpu.waiting_transfer().unwrap();
            assert_eq!(transfer.address, address);
            assert_eq!(transfer.function_code, PROGRAM);
            assert_eq!(cpu.registers.pc, pc);
            let data = memory.read_cycle(transfer, Port::Word);
            cpu.complete_waiting_transfer(data, Port::Word);
            cut(&mut cpu);
        }
        assert_eq!(cpu.bus.pipe.filled, 3);
        assert_eq!(cpu.bus.pipe.words, [0x50c0, 0x50c1, 0x4afc]);
        assert_eq!(cpu.registers.pc, pc);
        assert_eq!(&cpu.registers.d[..2], &[0, 0]);
        let cycles = run_to(&mut cpu, &mut memory, &[], Port::Word, Some(pc + 4), None);
        assert!(cycles.is_empty());
        assert_eq!(&cpu.registers.d[..2], &[0xff, 0xff]);
    }
}

#[test]
fn stop_suppresses_prefetch_until_reset() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x700;
    program(&mut cpu, &mut memory, &[0x4e72, X], Port::Long);
    assert!(cpu.registers.stopped);
    assert_eq!(cpu.registers.sr, X);
    assert_eq!(cpu.registers.a[7], 0x700);
    let stopped = cpu;
    assert_eq!(cpu.run(50).clocks, 50);
    cut(&mut cpu);
    assert_eq!(cpu, stopped);
    cpu.begin_reset();
    assert!(!cpu.registers.stopped);
    run_until_waiting(&mut cpu);
    assert_eq!(cpu.waiting_transfer().unwrap().address, 0);
}

#[test]
fn external_reset_pulse_survives_a_cut_at_each_of_512_clocks() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[1] = 0x1234;
    cpu.registers.vbr = 0x300;
    memory.write_long(0x1000, 0x4e70_50c0); // RESET then ST D0
    run_until_waiting(&mut cpu);
    assert!(!cpu.reject_breakpoint());
    grant(&mut cpu, &mut memory);
    let mut expected = cpu.registers;
    expected.pc += 2;
    assert!(!cpu.reset_output());
    assert!(cpu.run(1024).clocks < 512);
    let mut bulk = cpu;
    assert_eq!(bulk.run(1024).clocks, 512);
    for _ in 0..512 {
        assert!(cpu.reset_output());
        assert!(cpu.bus.transfer.is_none());
        cut(&mut cpu);
        assert_eq!(cpu.run(1).clocks, 1);
    }
    assert_eq!(cpu, bulk);
    assert!(!cpu.reset_output());
    assert_eq!(cpu.registers, expected);
    run_to(&mut cpu, &mut memory, &[], Port::Long, Some(0x1004), None);
    assert_eq!(cpu.registers.d[0], 0xff);
}

#[test]
fn unanswered_breakpoint_takes_illegal_at_the_breakpoint_address() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    memory.write_long(16, 0x2000);
    memory.write_word(0x1000, 0x484d); // BKPT #5
    run_until_waiting(&mut cpu);
    grant(&mut cpu, &mut memory);
    run_until_waiting(&mut cpu);
    let ack = cpu.waiting_transfer().unwrap();
    assert_eq!((ack.function_code, ack.address, ack.size), (FC_CPU, 20, 2));
    assert!(!ack.write);
    cut(&mut cpu);
    cpu.run(10);
    assert_eq!(cpu.waiting_transfer(), Some(ack));
    assert!(cpu.reject_breakpoint());
    assert!(!cpu.reject_breakpoint());
    cut(&mut cpu);
    run_to(&mut cpu, &mut memory, &[], Port::Long, Some(0x2000), None);
    assert_eq!(memory.read_long(0x7fa), 0x1000);
    assert_eq!(memory.read_word(0x7fe), 16);
}

#[test]
fn breakpoint_replacement_uses_the_queued_extension_after_two_grants() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    memory.write_word(28, 0x003c); // supply ORI #imm,CCR for BKPT #7
    let cycles = program(&mut cpu, &mut memory, &[0x484f, X | C], Port::Byte);
    assert_eq!(cycles, [(28, false, 1, FC_CPU), (29, false, 1, FC_CPU)]);
    assert_eq!(cpu.registers.sr & 31, X | C);
}
