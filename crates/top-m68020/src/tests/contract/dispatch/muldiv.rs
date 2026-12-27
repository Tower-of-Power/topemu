// SPDX-License-Identifier: MPL-2.0
//! Word multiply and divide through the instruction pipe, with delayed
//! grants and save/restore at every clock in the shared dispatch harness.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, X, Z, program, run_to};
use crate::state::{SR_S, SR_T0};

#[test]
fn word_products_replace_dn_and_set_flags_from_all_32_bits() {
    // D1,D3. Both upper words are unrelated to the product.
    for (op, source, before, result, flags) in [
        (0xc6c1, 0xaaaa_ffff, 0xbbbb_ffff, 0xfffe_0001, N),
        (0xc6c1, 0xaaaa_0100, 0xbbbb_0100, 0x0001_0000, 0),
        (0xc7c1, 0xaaaa_8000, 0xbbbb_ffff, 0x0000_8000, 0),
        (0xc7c1, 0xaaaa_8000, 0xbbbb_0002, 0xffff_0000, N),
        (0xc7c1, 0xaaaa_0000, 0xbbbb_8000, 0, Z),
    ] {
        for extend in [0, X] {
            let mut cpu = Cpu::new(0x1002);
            cpu.registers.d[1] = source;
            cpu.registers.d[3] = before;
            cpu.registers.set_ccr(extend | N | Z | V | C);
            assert!(program(&mut cpu, &mut Memory::new(), &[op], Port::Word).is_empty());
            assert_eq!(cpu.registers.d[1], source);
            assert_eq!(cpu.registers.d[3], result);
            assert_eq!(cpu.registers.sr, 0x2700 | extend | flags);
        }
    }
}

#[test]
fn word_division_packs_the_remainder_but_tests_only_the_quotient() {
    // DIVU.W or DIVS.W #divisor,D5
    for (op, dividend, divisor, result, flags) in [
        (0x8afc, 0x0001_fffe, 2, 0x0000_ffff, N),
        (0x8afc, 0x0000_8000, 0xffff, 0x8000_0000, Z),
        (0x8bfc, 0xffff_8000, 1, 0x0000_8000, N),
        (0x8bfc, 0x0000_7fff, 1, 0x0000_7fff, 0),
        (0x8bfc, 7, 0xfffd, 0x0001_fffe, N),
        (0x8bfc, 0xffff_fff9, 3, 0xffff_fffe, N),
        (0x8bfc, 0xffff_fff9, 0xfffd, 0xffff_0002, 0),
        (0x8bfc, 0xffff_ffff, 2, 0xffff_0000, Z),
    ] {
        for extend in [0, X] {
            let mut cpu = Cpu::new(0x1000);
            cpu.registers.d[5] = dividend;
            cpu.registers.set_ccr(extend | N | Z | V | C);
            let code = [op, divisor];
            assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
            assert_eq!(cpu.registers.d[5], result);
            assert_eq!(cpu.registers.sr, 0x2700 | extend | flags);
        }
    }
}

#[test]
fn word_quotient_overflow_retires_with_the_dividend_intact() {
    // D1,D3. U-4913 records the provisional N and Z values.
    for (op, dividend, divisor, flags) in [
        (0x86c1, 0x0001_0000, 1, V),
        (0x86c1, 0xffff_ffff, 0xffff, N | V),
        (0x87c1, 0x0000_8000, 1, Z | V),
        (0x87c1, 0xffff_7fff, 1, V),
        (0x87c1, 0x8000_0000, 0xffff, V),
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[1] = 0x1234_0000 | divisor;
        cpu.registers.d[3] = dividend;
        cpu.registers.set_ccr(X | N | Z | C);
        let before = cpu.registers.d;
        assert!(program(&mut cpu, &mut Memory::new(), &[op], Port::Long).is_empty());
        assert_eq!(cpu.registers.d, before);
        assert_eq!(cpu.registers.sr, 0x2700 | X | flags);
    }
}

#[test]
fn aliased_word_operands_use_the_original_register() {
    for (op, before, after) in [
        (0xc5c2, 0xabcd_8000, 0x4000_0000), // MULS.W D2,D2
        (0x84c2, 0x0001_0003, 0x0001_5556), // DIVU.W D2,D2
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = before;
        assert!(program(&mut cpu, &mut Memory::new(), &[op], Port::Long).is_empty());
        assert_eq!(cpu.registers.d[2], after);
        assert_eq!(cpu.registers.sr, 0x2700);
    }
}

#[test]
fn split_multiply_and_pc_relative_divide_read_only_the_source_words() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[2] = 0x303;
    cpu.registers.d[3] = 0x1234_8000;
    cpu.registers.set_ccr(X | V | C);
    memory.write_word(0x303, 3);
    memory.write_word(0x1024, 5);
    // MULU.W (A2)+,D3 then DIVS.W (32,PC),D3. 98304 / 5 = 19660 r4.
    let code = [0xc6da, 0x87fa, 32];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x303, false, 1, DATA),
            (0x304, false, 1, DATA),
            (0x1024, false, 2, PROGRAM),
        ]
    );
    assert_eq!(cpu.registers.a[2], 0x305);
    assert_eq!(cpu.registers.d[3], 0x0004_4ccc);
    assert_eq!(cpu.registers.sr, 0x2700 | X);
}

#[test]
fn zero_divisor_finishes_the_user_read_before_stacking_vector_five() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.vbr = 0x400;
    cpu.registers.a[7] = 0x800;
    cpu.registers.usp = 0x303;
    cpu.registers.set_sr(X | Z | C);
    cpu.registers.d[5] = 0x8000_0001;
    memory.write_long(0x414, 0x2000);
    let code = [0x8adf]; // DIVU.W (A7)+,D5
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
    assert_eq!(
        cycles[..2],
        [
            (0x303, false, 1, FC_USER_DATA),
            (0x304, false, 1, FC_USER_DATA)
        ]
    );
    assert_eq!(cycles.last(), Some(&(0x414, false, 4, DATA)));
    assert_eq!(cpu.registers.d[5], 0x8000_0001);
    assert_eq!(cpu.registers.usp, 0x305);
    assert_eq!(cpu.registers.a[7], 0x7f4);
    assert_eq!(memory.read_word(0x7f4), X | N | V);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_word(0x7fa), 0x2014);
    assert_eq!(memory.read_long(0x7fc), 0x1002);
}

#[test]
fn signed_zero_divide_stacks_the_next_pc_before_flow_trace() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T0 | N | V | C);
    cpu.registers.d[3] = 0xffff_fff9;
    memory.write_long(20, 0x2000);
    memory.write_long(36, 0x2100);
    let code = [0x87fc, 0]; // DIVS.W #0,D3
    run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x2100), None);
    assert_eq!(cpu.registers.d[3], 0xffff_fff9);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T0 | Z);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_word(0x7fa), 0x2014);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
    assert_eq!(cpu.registers.a[7], 0x7e8);
    assert_eq!(memory.read_long(0x7ea), 0x2000);
    assert_eq!(memory.read_word(0x7ee), 0x2024);
    assert_eq!(memory.read_long(0x7f0), 0x1000);
}
