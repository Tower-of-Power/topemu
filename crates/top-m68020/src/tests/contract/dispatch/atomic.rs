// SPDX-License-Identifier: MPL-2.0
//! Locked bus sequences, compare failures and vector 6 frames.

use super::{C, Cpu, DATA, Memory, N, PROGRAM, Port, X, Z, program, run_to};

#[test]
fn tas_locks_only_the_memory_form_and_advances_a7_once() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[3] = 0x1234_567f;
    cpu.registers.set_ccr(X | C);
    cpu.registers.a[7] = 0x220;
    memory.write_word(0x1002, 0x4adf);
    assert!(program(&mut cpu, &mut memory, &[0x4ac3], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[3], 0x1234_56ff);
    assert_eq!(cpu.registers.sr & 31, X);
    let cycles = run_to(&mut cpu, &mut memory, &[0x4adf], Port::Long, None, Some(1));
    assert_eq!(cycles, [(0x220, false, 1, DATA), (0x220, true, 1, DATA)]);
    assert_eq!(memory.bytes[0x220], 0x80);
    assert_eq!(cpu.registers.a[7], 0x222);
    assert_eq!(cpu.registers.sr & 31, X | Z);
}

#[test]
fn cas_postincrement_uses_the_operand_width_and_never_writes_on_failure() {
    for (op, bytes) in [(0x0ad8, 1), (0x0cd8, 2), (0x0ed8, 4)] {
        for success in [true, false] {
            let mut cpu = Cpu::new(0x1000);
            let mut memory = Memory::new();
            let mask = u32::MAX >> (32 - 8 * bytes);
            cpu.registers.a[0] = 0x201;
            cpu.registers.d[0] = (0xaaaa_aaaa & !mask) | u32::from(!success);
            cpu.registers.d[1] = 0x1234_5678;
            cpu.registers.set_ccr(X);
            let cycles = run_to(
                &mut cpu,
                &mut memory,
                &[op, 0x0040], // CAS D0,D1,(A0)+
                Port::Byte,
                None,
                Some(u8::from(success)),
            );
            assert_eq!(cpu.registers.a[0], 0x201 + bytes);
            assert_eq!(cpu.registers.d[0], 0xaaaa_aaaa & !mask);
            assert_eq!(cpu.registers.sr & 31, X | if success { Z } else { N | C });
            let count = usize::try_from(bytes).unwrap();
            assert_eq!(cycles.len(), if success { 2 * count } else { count });
            for (index, cycle) in cycles.iter().enumerate() {
                let address = 0x201 + u32::try_from(index % count).unwrap();
                assert_eq!(*cycle, (address, index >= count, 1, DATA));
            }
            let value = if success { 0x1234_5678_u32 } else { 0 };
            assert_eq!(
                &memory.bytes[0x201..0x201 + count],
                &value.to_be_bytes()[4 - count..]
            );
        }
    }
}

#[test]
fn cas2_reads_both_then_writes_both_or_uses_the_first_failing_flags() {
    for (first, second, flags) in [(5, 6, Z), (7, 4, N | C), (5, 4, 0)] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x200;
        cpu.registers.d[..5].copy_from_slice(&[first, second, 11, 12, 0x300]);
        cpu.registers.set_ccr(X);
        memory.write_long(0x200, 5);
        memory.write_long(0x300, 6);
        // CAS2.L D0:D1,D2:D3,(A0):(D4)
        let code = [0x0efc, 0x8080, 0x40c1];
        let success = flags == Z;
        let cycles = run_to(
            &mut cpu,
            &mut memory,
            &code,
            Port::Word,
            None,
            Some(if success { 2 } else { 0 }),
        );
        assert_eq!(cycles.len(), if success { 8 } else { 4 });
        for (i, cycle) in cycles.iter().enumerate() {
            let address = [0x200, 0x202, 0x300, 0x302][i % 4];
            assert_eq!(*cycle, (address, i >= 4, 2, DATA));
        }
        assert_eq!(cpu.registers.sr & 31, X | flags);
        assert_eq!(&cpu.registers.d[..2], &[5, 6]);
        assert_eq!(memory.read_long(0x200), if success { 11 } else { 5 });
        assert_eq!(memory.read_long(0x300), if success { 12 } else { 6 });
    }
}

#[test]
fn cas2_alias_keeps_the_first_value_even_when_only_the_second_compare_fails() {
    for first in [0x1111, 0x2222] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.d[0] = 0xaaaa_1111;
        cpu.registers.a[0] = 0x200;
        cpu.registers.a[1] = 0x302;
        memory.write_word(0x200, first);
        memory.write_word(0x302, 0x3333);
        let code = [0x0cfc, 0x8080, 0x90c0]; // CAS2.W D0:D0,D2:D3,(A0):(A1)
        let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, None, Some(0));
        assert_eq!(cycles, [(0x200, false, 2, DATA), (0x302, false, 2, DATA)]);
        assert_eq!(cpu.registers.d[0], 0xaaaa_0000 | u32::from(first));
        assert_eq!(cpu.registers.sr & 31, 0);
    }
}

#[test]
fn chk_reads_a_long_immediate_a_register_and_a_postincrement_word() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.d[0] = 0x1_0001;
    cpu.registers.d[1] = 0x1_0002;
    cpu.registers.a[0] = 0x202;
    memory.write_word(0x202, 1);
    // CHK.L #$10001,D0, CHK.L D1,D0, CHK.W (A0)+,D0
    let code = [0x413c, 1, 1, 0x4101, 0x4198];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(cycles, [(0x202, false, 2, DATA)]);
    assert_eq!(cpu.registers.a[0], 0x204);
}

#[test]
fn cmp2_handles_unsigned_byte_bounds_and_sign_extended_address_bounds() {
    // CMP2.B (A0),D1 / CMP2.B (A0),A1
    for (spec, value, bounds, flags) in [
        (0x1000, 0x1234_0080, [0x70, 0xf0], 0),
        (0x1000, 0x1234_00f0, [0x70, 0xf0], Z),
        (0x1000, 0x1234_0010, [0x70, 0xf0], C),
        (0x9000, 0xffff_ffff, [0xfe, 2], 0),
        (0x9000, 0x0000_00ff, [0xfe, 2], C),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.d[1] = value;
        cpu.registers.a[1] = value;
        cpu.registers.a[0] = 0x300;
        cpu.registers.set_ccr(X);
        memory.bytes[0x300..0x302].copy_from_slice(&bounds);
        let cycles = program(&mut cpu, &mut memory, &[0x00d0, spec], Port::Long);
        assert_eq!(cycles, [(0x300, false, 1, DATA), (0x301, false, 1, DATA)]);
        assert_eq!(cpu.registers.sr & 31, X | flags);
    }
}

#[test]
fn chk_and_pc_relative_chk2_stack_the_following_pc_and_the_instruction_address() {
    for (code, flags, next) in [
        (&[0x41bc, 0x7fff][..], N, 0x1004),   // CHK.W #$7fff,D0
        (&[0x02fa, 0x1800, 0x20], C, 0x1006), // CHK2.W (32,PC),D1
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[7] = 0x800;
        cpu.registers.d[0] = 0xffff;
        cpu.registers.d[1] = 8;
        cpu.registers.set_ccr(X);
        memory.write_long(24, 0x2000);
        memory.write_long(0x1024, 0xfffc_0004);
        let cycles = run_to(&mut cpu, &mut memory, code, Port::Long, Some(0x2000), None);
        if flags == C {
            assert_eq!(cycles[0], (0x1024, false, 2, PROGRAM));
            assert_eq!(cycles[1], (0x1026, false, 2, PROGRAM));
        }
        assert_eq!(cpu.registers.a[7], 0x7f4);
        assert_eq!(memory.read_word(0x7f4), 0x2700 | X | flags);
        assert_eq!(memory.read_long(0x7f6), next);
        assert_eq!(memory.read_word(0x7fa), 0x2018);
        assert_eq!(memory.read_long(0x7fc), 0x1000);
        assert_eq!(cycles.last(), Some(&(24, false, 4, DATA)));
    }
}
