// SPDX-License-Identifier: MPL-2.0
//! Program-control instructions (`BRA`, `BSR`, `Bcc`, `DBcc`, `Scc`, `JMP`,
//! `JSR`, `RTS`, `RTR`, `RTD`, `LINK`, `LINK.L`, `UNLK`) through the
//! instruction pipe, with delayed grants and save/restore at every clock in
//! the shared dispatch harness.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, Vec, X, Z, program, run_to};
use crate::bus::{FC_USER_PROGRAM, Pipe};
use crate::cond;
use crate::state::{SR_M, SR_S, SR_T0, SR_T1};

fn split_cycles(start: u32, len: u32, write: bool, port: Port, fc: u8) -> Vec<(u32, bool, u8, u8)> {
    let mut out = Vec::new();
    let width = u32::from(port.bytes());
    let mut addr = start;
    let end = start.wrapping_add(len);
    while addr != end {
        let remaining = end.wrapping_sub(addr);
        let room = width - (addr % width);
        let moved = remaining.min(room);
        out.push((addr, write, u8::try_from(moved).unwrap(), fc));
        addr = addr.wrapping_add(moved);
    }
    out
}

fn check_address_error_frame(memory: &mut Memory, frame_sp: u32, saved_sr: u16, odd_target: u32) {
    assert_eq!(memory.read_word(frame_sp), saved_sr);
    assert_eq!(memory.read_long(frame_sp + 2), odd_target);
    assert_eq!(memory.read_word(frame_sp + 6), 0xa00c);
    assert_eq!(memory.read_word(frame_sp + 10), 0x3000);
}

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
    check_address_error_frame(&mut memory, 0x7dc, 0x2700, 0x1005);
    assert_eq!(cycles.len(), 18);
    assert_eq!(cycles[17], (0x200c, false, 4, DATA));
}

#[test]
fn bcc_all_fourteen_conditions_across_byte_word_and_long_displacements() {
    let flags_set = [0, C, Z, N, V, N | V, C | Z, X | N | Z | V | C];
    for condition in 2_u16..16 {
        for &ccr in &flags_set {
            let taken = cond::test(condition, ccr);
            let forms: [(&[u16], u32, u32); 3] = [
                (&[0x6008 | (condition << 8)], 0x100a, 0x1002),
                (&[0x6000 | (condition << 8), 0x0010], 0x1012, 0x1004),
                (
                    &[0x60ff | (condition << 8), 0x0001, 0x0020],
                    0x1_1022,
                    0x1006,
                ),
            ];
            for (code, taken_pc, fallthrough_pc) in forms {
                let mut cpu = Cpu::new(0x1000);
                let mut memory = Memory::new();
                cpu.registers.set_ccr(ccr);
                let end = if taken { taken_pc } else { fallthrough_pc };
                assert!(
                    run_to(&mut cpu, &mut memory, code, Port::Word, Some(end), None).is_empty()
                );
                assert_eq!(cpu.registers.sr, 0x2700 | ccr);
                if taken {
                    assert_eq!(cpu.bus.pipe, Pipe::empty(taken_pc));
                }
            }
        }
    }
}

#[test]
fn bra_and_bcc_extreme_displacements_wrap_and_untaken_odd_never_faults() {
    let cases: [(u32, &[u16], u32, Port); 9] = [
        (0x1002, &[0x60fc], 0x1000, Port::Long), // BRA.B -4
        (0x1000, &[0x6080], 0x0f82, Port::Word), // BRA.B -128
        (0x1000, &[0x607e], 0x1080, Port::Byte), // BRA.B +126
        (0x1002, &[0x6000, 0x8000], 0xffff_9004, Port::Word), // BRA.W -32768
        (0x1002, &[0x6000, 0x7ffe], 0x9002, Port::Long), // BRA.W +32766
        (0x1002, &[0x60ff, 0xffff, 0x0000], 0xffff_1004, Port::Byte), // BRA.L -65536
        (0x1000, &[0x60ff, 0x8000, 0x0000], 0x8000_1002, Port::Long), // BRA.L i32::MIN
        (0x1000, &[0x60ff, 0x0000, 0x0000], 0x1002, Port::Word), // BRA.L +0 -> op+2
        (0x1002, &[0x60ff, 0x0000, 0x0004], 0x1008, Port::Word), // BRA.L +4 -> fall-through
    ];
    for (start_pc, code, expected_pc, port) in cases {
        let mut cpu = Cpu::new(start_pc);
        let mut memory = Memory::new();
        assert!(run_to(&mut cpu, &mut memory, code, port, Some(expected_pc), None).is_empty());
        assert_eq!(cpu.bus.pipe, Pipe::empty(expected_pc));
    }

    // BRA.B -2 ($60FE) loops onto itself and flushes the pipe.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    memory.write_word(0x1000, 0x60fe);
    memory.write_word(0x1002, 0x4e71);
    let mut started = false;
    let mut completed = false;
    for _ in 0..128 {
        if let Some(transfer) = cpu.waiting_transfer() {
            let data = memory.read_cycle(transfer, Port::Long);
            cpu.complete_waiting_transfer(data, Port::Long);
        } else {
            if cpu.sequencer != crate::cpu::Sequencer::idle() {
                started = true;
            }
            if started && cpu.sequencer == crate::cpu::Sequencer::idle() {
                completed = true;
                break;
            }
            cpu.run(1);
        }
    }
    assert!(started && completed);
    assert_eq!(cpu.registers.pc, 0x1000);
    assert_eq!(cpu.bus.pipe, Pipe::empty(0x1000));

    // Untaken BNE.W #1 (word-aligned so successor is already queued in the pipe) and
    // BNE.L #1 (long-aligned so successor stays in the holding register) do not flush or fault.
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(Z);
    memory.write_word(0x1006, 0x4e71); // NOP already queued in pipe behind untaken BNE.W
    assert!(program(&mut cpu, &mut memory, &[0x6600, 0x0001], Port::Long).is_empty());
    assert_eq!(cpu.registers.pc, 0x1006);
    assert_eq!(cpu.bus.pipe.peek(), Some((0x4e71, 0x1006)));

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(Z);
    memory.write_word(0x1006, 0x4e71); // NOP held in holding register behind untaken BNE.L
    assert!(program(&mut cpu, &mut memory, &[0x66ff, 0x0000, 0x0001], Port::Long).is_empty());
    assert_eq!(cpu.registers.pc, 0x1006);
    assert_eq!(cpu.bus.pipe.holding_word(0x1006), Some(0x4e71));
}

#[test]
fn bsr_sizes_and_rts_handle_dynamic_ports_odd_sp_and_privilege_stacks() {
    for port in [Port::Byte, Port::Word, Port::Long] {
        for align in 0..4_u32 {
            let initial_sp = 0x800 + align;
            for (code, return_pc, target_pc) in [
                (&[0x6108][..], 0x1004_u32, 0x100c_u32),
                (&[0x6100, 0x0010], 0x1006, 0x1014),
                (&[0x61ff, 0x0000, 0x0020], 0x1008, 0x1024),
            ] {
                let mut cpu = Cpu::new(0x1002);
                let mut memory = Memory::new();
                cpu.registers.a[7] = initial_sp;
                memory.write_word(target_pc, 0x4e75); // RTS
                let push_cycles = run_to(&mut cpu, &mut memory, code, port, Some(target_pc), None);
                assert_eq!(
                    push_cycles,
                    split_cycles(initial_sp - 4, 4, true, port, DATA)
                );
                assert_eq!(cpu.registers.a[7], initial_sp - 4);
                assert_eq!(memory.read_long(initial_sp - 4), return_pc);
                let pop_cycles = run_to(&mut cpu, &mut memory, &[], port, Some(return_pc), None);
                assert_eq!(
                    pop_cycles,
                    split_cycles(initial_sp - 4, 4, false, port, DATA)
                );
                assert_eq!(cpu.registers.a[7], initial_sp);
            }
        }
    }

    // User mode uses USP (FC_USER_DATA); supervisor master mode uses MSP (DATA).
    for (initial_sr, expected_fc) in [(0_u16, FC_USER_DATA), (SR_S | SR_M, DATA)] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.usp = 0x700;
        cpu.registers.msp = 0x700;
        cpu.registers.set_sr(initial_sr);
        memory.write_word(0x1022, 0x4e75); // RTS
        let push = run_to(
            &mut cpu,
            &mut memory,
            &[0x61ff, 0x0000, 0x0020],
            Port::Long,
            Some(0x1022),
            None,
        );
        assert_eq!(push, [(0x6fc, true, 4, expected_fc)]);
        assert_eq!(memory.read_long(0x6fc), 0x1006);
        let pop = run_to(&mut cpu, &mut memory, &[], Port::Long, Some(0x1006), None);
        assert_eq!(pop, [(0x6fc, false, 4, expected_fc)]);
        assert_eq!(cpu.registers.a[7], 0x700);
    }
}

#[test]
fn dbcc_all_conditions_wrap_ffff_and_preserve_pipe_when_not_taken() {
    // Condition true: Dn untouched, queued successor kept, odd displacement ignored.
    // Start at $1002 so the second long fetch ($1004..$1008) queues the successor NOP at $1006.
    for condition in 0_u16..16 {
        for ccr in [0, Z, C | N | V] {
            let cond_holds = cond::test(condition, ccr);
            let mut cpu = Cpu::new(0x1002);
            let mut memory = Memory::new();
            cpu.registers.set_ccr(ccr);
            cpu.registers.d[2] = 0xabcd_0003;
            memory.write_word(0x1006, 0x4e71);
            let disp: u16 = if cond_holds { 0x0001 } else { 0x0008 };
            let end = if cond_holds { 0x1006 } else { 0x100c };
            let code = [0x50ca | (condition << 8), disp];
            assert!(run_to(&mut cpu, &mut memory, &code, Port::Word, Some(end), None).is_empty());
            if cond_holds {
                assert_eq!(cpu.registers.d[2], 0xabcd_0003);
                assert_eq!(cpu.bus.pipe.peek(), Some((0x4e71, 0x1006)));
            } else {
                assert_eq!(cpu.registers.d[2], 0xabcd_0002);
                assert_eq!(cpu.bus.pipe, Pipe::empty(0x100c));
            }
            assert_eq!(cpu.registers.sr, 0x2700 | ccr);
        }
    }

    // Dn.W = $FFFF wraps to $FFFE and still branches; Dn.W = $0000 expires to $FFFF without faulting on odd disp.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[4] = 0x55aa_ffff;
    assert!(
        run_to(
            &mut cpu,
            &mut memory,
            &[0x51cc, 0x0002],
            Port::Long,
            Some(0x1004),
            None
        )
        .is_empty()
    );
    assert_eq!(cpu.registers.d[4], 0x55aa_fffe);
    assert_eq!(cpu.bus.pipe, Pipe::empty(0x1004));

    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.d[4] = 0x55aa_0000;
    memory.write_word(0x1006, 0x4e71);
    assert!(program(&mut cpu, &mut memory, &[0x51cc, 0x0001], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[4], 0x55aa_ffff);
    assert_eq!(cpu.bus.pipe.peek(), Some((0x4e71, 0x1006)));
}

#[test]
fn scc_covers_all_data_alterable_memory_modes_and_user_stack_stepping() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x202;
    cpu.registers.set_sr(X | Z); // User mode: Z=1, X=1
    cpu.registers.a[0] = 0x300;
    cpu.registers.a[1] = 0x220;
    cpu.registers.d[1] = 3;
    memory.bytes[0x200..0x360].fill(0x5a);
    memory.write_long(0x230, 0x340);
    let code = [
        0x57d0, // SEQ (A0)            -> $300 = $FF
        0x56d8, // SNE (A0)+           -> $300 = $00, A0=$301
        0x57e0, // SEQ -(A0)           -> $300 = $FF, A0=$300
        0x57e7, // SEQ -(A7)           -> $200 = $FF, A7=$200
        0x56df, // SNE (A7)+           -> $200 = $00, A7=$202
        0x57df, // SEQ (A7)+           -> $202 = $FF, A7=$204
        0x57e8, 4, // SEQ (4,A0)       -> $304 = $FF
        0x56f0, 0x1204, // SNE (4,A0,D1.W*2) -> $30A = $00
        0x57f1, 0x0173, 0, 16, 0, 3, // SEQ ([16.L,A1],3.L) -> $343 = $FF
        0x57f8, 0x0350, // SEQ ($0350).W -> $350 = $FF
        0x56f9, 0, 0x0351, // SNE ($00000351).L -> $351 = $00
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!((cpu.registers.a[0], cpu.registers.a[7]), (0x300, 0x204));
    assert_eq!(memory.bytes[0x300], 0xff);
    assert_eq!(memory.bytes[0x200], 0x00);
    assert_eq!(memory.bytes[0x202], 0xff);
    assert_eq!(memory.bytes[0x304], 0xff);
    assert_eq!(memory.bytes[0x30a], 0x00);
    assert_eq!(memory.bytes[0x343], 0xff);
    assert_eq!(memory.bytes[0x350], 0xff);
    assert_eq!(memory.bytes[0x351], 0x00);
    assert_eq!(cpu.registers.sr, X | Z);
    // Only the 4 pointer-read bytes for ([16.L,A1],3.L) are reads; every Scc write is 1 byte with no dummy read.
    assert_eq!(cycles.iter().filter(|cycle| !cycle.1).count(), 4);
    assert_eq!(cycles.iter().filter(|cycle| cycle.1).count(), 11);
    assert!(cycles.iter().all(|cycle| cycle.3 == FC_USER_DATA));
}

#[test]
fn jmp_covers_all_control_addressing_modes_including_memory_indirect() {
    // Non-indirect control modes for JMP issue zero data cycles.
    let jmp_cases: [(&[u16], u32); 6] = [
        (&[0x4ed0], 0x1200),                   // JMP (A0)
        (&[0x4ee8, 0x0010], 0x1210),           // JMP (16,A0)
        (&[0x4ef0, 0x1204], 0x120a),           // JMP (4,A0,D1.W*2)
        (&[0x4ef8, 0x8000], 0xffff_8000),      // JMP ($8000).W sign-extended
        (&[0x4ef9, 0x0002, 0x1234], 0x2_1234), // JMP ($00021234).L
        (&[0x4efb, 0x1204], 0x100c),           // JMP (4,PC,D1.W*2), ext at $1002
    ];
    for (code, target) in jmp_cases {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x1200;
        cpu.registers.d[1] = 3;
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Word, Some(target), None);
        assert!(cycles.is_empty());
        assert_eq!(cpu.bus.pipe, Pipe::empty(target));
    }

    // Preindexed and postindexed memory-indirect JMP read pointers in DATA space.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    cpu.registers.d[1] = 2; // *4 = 8
    memory.write_long(0x218, 0x1400); // preindexed ptr at $200 + 16 + 8
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x4ef0, 0x1d22, 16, 8],
        Port::Long,
        Some(0x1408),
        None,
    );
    assert_eq!(cycles, [(0x218, false, 4, DATA)]);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    cpu.registers.d[1] = 2; // *4 = 8
    memory.write_long(0x210, 0x1400); // postindexed ptr at $200 + 16 -> +8 +4 = $140c
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x4ef0, 0x1d26, 16, 4],
        Port::Long,
        Some(0x140c),
        None,
    );
    assert_eq!(cycles, [(0x210, false, 4, DATA)]);
}

#[test]
fn jsr_covers_pc_indirect_and_evaluates_a7_before_push() {
    // PC memory-indirect JSR reads the pointer in PROGRAM / FC_USER_PROGRAM space.
    for (initial_sr, expected_ptr_fc, expected_stack_fc) in [
        (SR_S, PROGRAM, DATA),
        (0_u16, FC_USER_PROGRAM, FC_USER_DATA),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.usp = 0x800;
        cpu.registers.set_sr(initial_sr);
        memory.write_long(0x1012, 0x1500); // ext at $1002 + 16 = $1012
        let cycles = run_to(
            &mut cpu,
            &mut memory,
            &[0x4ebb, 0x0162, 16, 4], // JSR ([16.W,PC],4.W)
            Port::Long,
            Some(0x1504),
            None,
        );
        let mut expected = split_cycles(0x1012, 4, false, Port::Long, expected_ptr_fc);
        expected.push((0x7fc, true, 4, expected_stack_fc));
        assert_eq!(cycles, expected);
        assert_eq!(memory.read_long(0x7fc), 0x1008);
    }

    // JSR (A7) and JSR ([A7]) evaluate EA from original A7 before pushing return PC.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x1300;
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x4e97],
        Port::Long,
        Some(0x1300),
        None,
    );
    assert_eq!(cycles, [(0x12fc, true, 4, DATA)]);
    assert_eq!(cpu.registers.a[7], 0x12fc);
    assert_eq!(memory.read_long(0x12fc), 0x1002);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    memory.write_long(0x800, 0x1600);
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x4eb7, 0x0151], // JSR ([A7])
        Port::Long,
        Some(0x1600),
        None,
    );
    assert_eq!(cycles, [(0x800, false, 4, DATA), (0x7fc, true, 4, DATA)]);
    assert_eq!(cpu.registers.a[7], 0x7fc);
    assert_eq!(memory.read_long(0x7fc), 0x1004);
}

#[test]
fn rtr_and_rtd_respect_ccr_mask_signed_displacements_and_user_mode() {
    // RTR in supervisor (ISP/MSP) and user mode restores only bits 4..0 of SR and never alters S/M/I/T.
    for (initial_sr, stack_word, expected_sr, expected_fc) in [
        (0x2700 | N, 0xffff_u16, 0x271f_u16, DATA),
        (0x3500 | X | C, 0xffe0, 0x3500, DATA),
        (0x0000, 0xffff, 0x001f, FC_USER_DATA), // user mode must NOT escalate to supervisor
    ] {
        for port in [Port::Byte, Port::Word, Port::Long] {
            let mut cpu = Cpu::new(0x1000);
            let mut memory = Memory::new();
            cpu.registers.a[7] = 0x801;
            cpu.registers.usp = 0x801;
            cpu.registers.msp = 0x801;
            cpu.registers.set_sr(initial_sr);
            memory.write_word(0x801, stack_word);
            memory.write_long(0x803, 0x1400);
            let cycles = run_to(&mut cpu, &mut memory, &[0x4e77], port, Some(0x1400), None);
            let mut expected = split_cycles(0x801, 2, false, port, expected_fc);
            expected.extend(split_cycles(0x803, 4, false, port, expected_fc));
            assert_eq!(cycles, expected);
            assert_eq!(cpu.registers.a[7], 0x807);
            assert_eq!(cpu.registers.sr, expected_sr);
            assert_eq!(cpu.bus.pipe, Pipe::empty(0x1400));
        }
    }

    // RTD pops PC first, then adds signed 16-bit displacement to A7 without affecting CCR.
    for (disp_word, expected_sp, initial_sr, expected_fc) in [
        (0x0000_u16, 0x0000_0804_u32, SR_S | X | V, DATA),
        (0x000c, 0x0000_0810, SR_S | Z, DATA),
        (0x7ffe, 0x0000_8802, SR_S | N, DATA),
        (0xfffc, 0x0000_0800, 0, FC_USER_DATA), // -4 leaves A7 unchanged
        (0x8000, 0xffff_8804, C | V, FC_USER_DATA), // -32768 wraps A7 cleanly
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.usp = 0x800;
        cpu.registers.set_sr(initial_sr);
        memory.write_long(0x800, 0x1500);
        let cycles = run_to(
            &mut cpu,
            &mut memory,
            &[0x4e74, disp_word],
            Port::Word,
            Some(0x1500),
            None,
        );
        assert_eq!(
            cycles,
            split_cycles(0x800, 4, false, Port::Word, expected_fc)
        );
        assert_eq!(cpu.registers.a[7], expected_sp);
        assert_eq!(cpu.registers.sr, initial_sr);
    }
}

#[test]
fn link_word_long_and_unlk_cover_extremes_ports_user_mode_and_a7_aliasing() {
    // Nested LINK.W -> LINK.L -> UNLK -> UNLK across ports and odd A7 preserving CCR.
    for port in [Port::Byte, Port::Word, Port::Long] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[5] = 0xaaaa_bbbb;
        cpu.registers.a[6] = 0x1111_2222;
        cpu.registers.a[7] = 0x801;
        cpu.registers.set_ccr(X | N | Z | V | C);
        let code = [
            0x4e56, 0xfff8, // LINK.W A6,#-8   -> A6=$7FD, A7=$7F5
            0x480d, 0xffff, 0xfff0, // LINK.L A5,#-16 -> A5=$7F1, A7=$7E1
            0x4e5d, // UNLK A5         -> A7=$7F5, A5=$AAAABBBB
            0x4e5e, // UNLK A6         -> A7=$801, A6=$11112222
        ];
        let cycles = program(&mut cpu, &mut memory, &code, port);
        let mut expected = split_cycles(0x7fd, 4, true, port, DATA);
        expected.extend(split_cycles(0x7f1, 4, true, port, DATA));
        expected.extend(split_cycles(0x7f1, 4, false, port, DATA));
        expected.extend(split_cycles(0x7fd, 4, false, port, DATA));
        assert_eq!(cycles, expected);
        assert_eq!(cpu.registers.a[5], 0xaaaa_bbbb);
        assert_eq!(cpu.registers.a[6], 0x1111_2222);
        assert_eq!(cpu.registers.a[7], 0x801);
        assert_eq!(cpu.registers.sr & 31, X | N | Z | V | C);
    }

    // Extreme LINK.W (-32768) and LINK.L (i32::MIN, positive +0x20000).
    for (code, expected_sp) in [
        (&[0x4e56, 0x8000][..], 0xffff_87fc_u32),
        (&[0x480e, 0x8000, 0x0000], 0x8000_07fc),
        (&[0x480e, 0x0002, 0x0000], 0x0002_07fc),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[6] = 0xfeed_face;
        cpu.registers.a[7] = 0x800;
        let _ = program(&mut cpu, &mut memory, code, Port::Long);
        assert_eq!(
            (cpu.registers.a[6], cpu.registers.a[7]),
            (0x7fc, expected_sp)
        );
        assert_eq!(memory.read_long(0x7fc), 0xfeed_face);
    }

    // LINK.W A7,#-8, LINK.L A7,#-256, and UNLK A7 in user mode (FC_USER_DATA).
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x900;
    cpu.registers.set_sr(Z | C);
    let cycles = program(
        &mut cpu,
        &mut memory,
        &[0x4e57, 0xfff8, 0x480f, 0xffff, 0xff00],
        Port::Long,
    );
    assert_eq!(
        cycles,
        [
            (0x8fc, true, 4, FC_USER_DATA),
            (0x8f0, true, 4, FC_USER_DATA),
        ]
    );
    assert_eq!(memory.read_long(0x8fc), 0x900);
    assert_eq!(memory.read_long(0x8f0), 0x8f4);
    assert_eq!(cpu.registers.a[7], 0x7f0);
    // UNLK A7 reads saved value from (A7) and sets A7 = saved without +4.
    // Clear the pipe so the newly written UNLK word at $100A is fetched fresh.
    cpu.registers.a[7] = 0x8fc;
    cpu.bus.pipe = Pipe::empty(cpu.registers.pc);
    let unlk_cycles = program(&mut cpu, &mut memory, &[0x4e5f], Port::Long);
    assert_eq!(unlk_cycles, [(0x8fc, false, 4, FC_USER_DATA)]);
    assert_eq!(cpu.registers.a[7], 0x900);
    assert_eq!(cpu.registers.sr, Z | C);
}

#[test]
fn odd_targets_complete_side_effects_before_address_error_in_both_modes() {
    // Taken BRA.L, DBcc (decrements Dn before fault), and JMP ($8001).W.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x60ff, 0x0000, 0x0003],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.a[7], 0x7e0);
    check_address_error_frame(&mut memory, 0x7e0, 0x2700, 0x1005);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.d[0] = 0x1234_0002;
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x51c8, 0x0003],
        Port::Word,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.d[0], 0x1234_0001);
    assert_eq!(cpu.registers.a[7], 0x7e0);
    check_address_error_frame(&mut memory, 0x7e0, 0x2700, 0x1005);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x4ef8, 0x8001],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.a[7], 0x7e0);
    check_address_error_frame(&mut memory, 0x7e0, 0x2700, 0xffff_8001);

    // User-mode JSR and RTS to odd target: side effects hit USP, format $A lands on ISP.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.usp = 0x600;
    cpu.registers.set_sr(Z);
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x4eb8, 0x1501],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.usp, 0x5fc);
    assert_eq!(memory.read_long(0x5fc), 0x1004);
    assert_eq!(cpu.registers.a[7], 0x7e0);
    check_address_error_frame(&mut memory, 0x7e0, Z, 0x1501);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.usp = 0x600;
    cpu.registers.set_sr(C);
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x600, 0x1503);
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x4e75],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.usp, 0x604);
    assert_eq!(cpu.registers.a[7], 0x7e0);
    check_address_error_frame(&mut memory, 0x7e0, C, 0x1503);
}

#[test]
fn odd_rtr_and_rtd_commit_ccr_and_stack_adjustment_before_address_error() {
    // RTR restores CCR and advances A7 by 6 before stacking format $A.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | N);
    cpu.registers.vbr = 0x2000;
    memory.write_word(0x800, 0xffe0 | X | C);
    memory.write_long(0x802, 0x1701);
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x4e77],
        Port::Word,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.a[7], 0x7e6);
    check_address_error_frame(&mut memory, 0x7e6, SR_S | X | C, 0x1701);

    // RTD pops PC and adds +12 to A7 (total +16) before stacking format $A.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.vbr = 0x2000;
    memory.write_long(0x800, 0x1705);
    memory.write_long(0x200c, 0x3000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x4e74, 0x000c],
        Port::Long,
        Some(0x3000),
        None,
    );
    assert_eq!(cpu.registers.a[7], 0x7f0);
    check_address_error_frame(&mut memory, 0x7f0, 0x2700, 0x1705);
}

#[test]
fn trace_t0_distinguishes_taken_transfers_from_fallthrough_and_frames() {
    // T0 traces taken transfers: BRA.L, BSR.W, taken DBcc (even to fall-through), JMP, JSR, RTS, RTR, RTD.
    let taken_cases: [(&[u16], u32, u32); 8] = [
        (&[0x60ff, 0x0000, 0x0020], 0x1022, 0x7f4), // BRA.L
        (&[0x6100, 0x0010], 0x1012, 0x7f0),         // BSR.W (pushes 4, trace frame 12)
        (&[0x51c8, 0x0002], 0x1004, 0x7f4),         // DBF D0,+2 (taken to fall-through)
        (&[0x4ef8, 0x1200], 0x1200, 0x7f4),         // JMP ($1200).W
        (&[0x4eb8, 0x1200], 0x1200, 0x7f0),         // JSR ($1200).W
        (&[0x4e75], 0x1300, 0x7f8),                 // RTS (pops 4, trace frame 12)
        (&[0x4e77], 0x1300, 0x7fa),                 // RTR (pops 6, trace frame 12)
        (&[0x4e74, 0x0004], 0x1300, 0x7fc),         // RTD #+4 (pops 8, trace frame 12)
    ];
    for (code, target_pc, expected_sp) in taken_cases {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.d[0] = 2;
        cpu.registers.a[7] = 0x800;
        cpu.registers.set_sr(SR_S | SR_T0);
        memory.write_long(36, 0x2000); // Vector 9 (TRACE)
        if code[0] == 0x4e77 {
            memory.write_word(0x800, X | Z);
            memory.write_long(0x802, target_pc);
        } else {
            memory.write_long(0x800, target_pc);
        }
        run_to(&mut cpu, &mut memory, code, Port::Word, Some(0x2000), None);
        assert_eq!(cpu.registers.a[7], expected_sp);
        assert_eq!(memory.read_long(expected_sp + 2), target_pc);
        assert_eq!(memory.read_word(expected_sp + 6), 0x2024);
        assert_eq!(memory.read_long(expected_sp + 8), 0x1000);
    }

    // T0 does NOT trace Scc, LINK.W, LINK.L, UNLK, untaken Bcc.L, or expired/cc-true DBcc.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.d[0] = 0;
    cpu.registers.set_sr(SR_S | SR_T0 | Z);
    memory.write_long(36, 0x2000);
    let nontrace = [
        0x57c1, // SEQ D1
        0x4e56, 0xfffc, // LINK.W A6,#-4
        0x480d, 0xffff, 0xfffc, // LINK.L A5,#-4
        0x4e5d, // UNLK A5
        0x4e5e, // UNLK A6
        0x66ff, 0x0000, 0x0010, // BNE.L (not taken)
        0x57c8, 0x0008, // DBEQ D0,+8 (cc true)
        0x51c8, 0x0008, // DBF D0,+8 (expires 0 -> $FFFF)
    ];
    let _ = program(&mut cpu, &mut memory, &nontrace, Port::Word);
    assert_eq!(cpu.registers.pc, 0x101e);
    assert_eq!(cpu.registers.a[7], 0x800);
}

#[test]
fn trace_t1_covers_link_and_odd_rtr_suppresses_trace() {
    // T1 traces LINK.L after its long push completes.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[6] = 0x1234_5678;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1);
    memory.write_long(36, 0x2000);
    run_to(
        &mut cpu,
        &mut memory,
        &[0x480e, 0xffff, 0xfff0],
        Port::Byte,
        Some(0x2000),
        None,
    );
    assert_eq!(memory.read_long(0x7fc), 0x1234_5678);
    assert_eq!(cpu.registers.a[6], 0x7fc);
    assert_eq!(cpu.registers.a[7], 0x7e0); // $7EC - 12 (format $2)
    assert_eq!(memory.read_long(0x7e2), 0x1006);
    assert_eq!(memory.read_word(0x7e6), 0x2024);
    assert_eq!(memory.read_long(0x7e8), 0x1000);

    // Odd RTR under T1 or T0 takes address error (vector 3) without queuing a trace exception.
    for trace_mode in [SR_T1, SR_T0] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.set_sr(SR_S | trace_mode | N);
        memory.write_word(0x800, 0xffe0 | X | C);
        memory.write_long(0x802, 0x1701);
        memory.write_long(12, 0x3000); // Vector 3 (ADDRESS_ERROR)
        memory.write_long(36, 0x2000); // Vector 9 (TRACE)
        run_to(
            &mut cpu,
            &mut memory,
            &[0x4e77],
            Port::Word,
            Some(0x3000),
            None,
        );
        assert_eq!(cpu.registers.a[7], 0x7e6);
        assert!(!cpu.pending.trace_pending);
        check_address_error_frame(&mut memory, 0x7e6, SR_S | trace_mode | X | C, 0x1701);
    }
}
