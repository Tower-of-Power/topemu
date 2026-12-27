// SPDX-License-Identifier: MPL-2.0
//! Word and long multiply and divide through the instruction pipe, with
//! delayed grants and save/restore at every clock in the shared dispatch
//! harness.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, X, Z, program, run_to};
use crate::state::{SR_S, SR_T0};

const fn long_word(low: u16, high: u16, signed: bool, wide: bool) -> u16 {
    ((low & 7) << 12) | if signed { 0x0800 } else { 0 } | if wide { 0x0400 } else { 0 } | (high & 7)
}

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

const fn imm32(value: u32) -> (u16, u16) {
    let [b3, b2, b1, b0] = value.to_be_bytes();
    (u16::from_be_bytes([b3, b2]), u16::from_be_bytes([b1, b0]))
}

#[test]
fn long_narrow_products_set_v_on_truncation_and_leave_dh_untouched() {
    // MULU.L / MULS.L D1,D3 with Dh field naming D4 (ignored when wide = false).
    for (signed, source, before, result, flags) in [
        (false, 0xffff_ffff, 1, 0xffff_ffff, N),
        (false, 0, 0xffff_ffff, 0, Z),
        (false, 0xffff_ffff, 0xffff_ffff, 1, V),
        (false, 0x8000_0000, 2, 0, Z | V),
        (true, 0x7fff_ffff, 1, 0x7fff_ffff, 0),
        (true, 0x8000_0000, 1, 0x8000_0000, N),
        (true, 0, 0xffff_fffb, 0, Z),
        (true, 0x8000_0000, 0xffff_ffff, 0x8000_0000, N | V),
        (true, 0x8000_0000, 2, 0, Z | V),
        (true, 0x4000_0000, 2, 0x8000_0000, N | V),
    ] {
        for extend in [0, X] {
            let mut cpu = Cpu::new(0x1002);
            cpu.registers.d[1] = source;
            cpu.registers.d[3] = before;
            cpu.registers.d[4] = 0xdead_beef;
            cpu.registers.set_ccr(extend | N | Z | V | C);
            let code = [0x4c01, long_word(3, 4, signed, false)];
            assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Word).is_empty());
            assert_eq!(cpu.registers.d[1], source);
            assert_eq!(cpu.registers.d[3], result);
            assert_eq!(cpu.registers.d[4], 0xdead_beef);
            assert_eq!(cpu.registers.sr, 0x2700 | extend | flags);
        }
    }
}

#[test]
fn long_wide_products_write_both_halves_and_test_all_64_bits() {
    // MULU.L / MULS.L #imm32,D4:D3
    for (signed, source, before, high, low, flags) in [
        (false, 0xffff_ffff, 0xffff_ffff, 0xffff_fffe, 1, N),
        (false, 0x8000_0000, 2, 1, 0, 0),
        (false, 0, 0xffff_ffff, 0, 0, Z),
        (true, 0x8000_0000, 2, 0xffff_ffff, 0, N),
        (true, 0x8000_0000, 0xffff_ffff, 0, 0x8000_0000, 0),
        (true, 0x8000_0000, 0x8000_0000, 0x4000_0000, 0, 0),
        (true, 0, 0x8000_0000, 0, 0, Z),
    ] {
        for extend in [0, X] {
            let mut cpu = Cpu::new(0x1000);
            cpu.registers.d[3] = before;
            cpu.registers.d[4] = 0xdead_beef;
            cpu.registers.set_ccr(extend | N | Z | V | C);
            let (hi_imm, lo_imm) = imm32(source);
            let code = [0x4c3c, long_word(3, 4, signed, true), hi_imm, lo_imm];
            assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
            assert_eq!(cpu.registers.d[4], high);
            assert_eq!(cpu.registers.d[3], low);
            assert_eq!(cpu.registers.sr, 0x2700 | extend | flags);
        }
    }
}

#[test]
fn long_multiply_aliasing_writes_high_half_last_and_samples_source_first() {
    // MULU.L D1,D3:D3 -> high half wins when Dh == Dl (U-4913).
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[1] = 0x8000_0000;
    cpu.registers.d[3] = 3;
    let code = [0x4c01, long_word(3, 3, false, true)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[3], 1);
    assert_eq!(cpu.registers.sr, 0x2700);

    // MULS.L D3,D3:D2 -> source D3 sampled before writeback.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0x8000_0000;
    cpu.registers.d[3] = 0xffff_fffe;
    let code = [0x4c03, long_word(2, 3, true, true)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[3], 1);
    assert_eq!(cpu.registers.d[2], 0);
    assert_eq!(cpu.registers.sr, 0x2700);

    // MULU.L D2,D2 and MULS.L D2,D2:D2 -> aliased source and destination.
    for (wide, signed, before, after, flags) in [
        (false, false, 0x0001_0001, 0x0002_0001, V),
        (true, true, 0x8000_0000, 0x4000_0000, 0),
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = before;
        let code = [0x4c02, long_word(2, 2, signed, wide)];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
        assert_eq!(cpu.registers.d[2], after);
        assert_eq!(cpu.registers.sr, 0x2700 | flags);
    }
}

fn check_long_div(spec: u16, dividend: (u32, u32), divisor: u32, expected: (u32, u32), flags: u16) {
    for extend in [0, X] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[4] = dividend.0;
        cpu.registers.d[3] = dividend.1;
        cpu.registers.set_ccr(extend | N | Z | V | C);
        let (hi_imm, lo_imm) = imm32(divisor);
        let code = [0x4c7c, spec, hi_imm, lo_imm];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Word).is_empty());
        assert_eq!((cpu.registers.d[4], cpu.registers.d[3]), expected);
        assert_eq!(cpu.registers.sr, 0x2700 | extend | flags);
    }
}

#[test]
fn long_narrow_and_remainder_divisions_follow_32_bit_rules() {
    // DIVU.L/DIVS.L #divisor,D3 (Dr == Dq) and DIVUL.L/DIVSL.L #divisor,D4:D3 (Dr != Dq).
    let g = 0xdead_beef;
    for (signed, high_reg, lo_in, divisor, hi_out, lo_out, flags) in [
        (false, 3, 7, 3, g, 2, 0),
        (true, 3, 0x8000_0000, 1, g, 0x8000_0000, N),
        (false, 4, 7, 3, 1, 2, 0),
        (true, 4, 7, 0xffff_fffd, 1, 0xffff_fffe, N),
        (true, 4, 0xffff_fff9, 3, 0xffff_ffff, 0xffff_fffe, N),
        (true, 4, 0xffff_fff9, 0xffff_fffd, 0xffff_ffff, 2, 0),
        (true, 4, 0xffff_ffff, 2, 0xffff_ffff, 0, Z),
    ] {
        let spec = long_word(3, high_reg, signed, false);
        check_long_div(spec, (g, lo_in), divisor, (hi_out, lo_out), flags);
    }
}

#[test]
fn long_wide_divisions_consume_64_bit_dividends() {
    // Wide DIVU.L/DIVS.L #divisor,D4:D3 (64/32 -> 32r:32q).
    for (signed, hi_in, lo_in, divisor, hi_out, lo_out, flags) in [
        (false, 1, 1, 2, 1, 0x8000_0000, N),
        (
            false,
            0xffff_fffe,
            0xffff_ffff,
            0xffff_ffff,
            0xffff_fffe,
            0xffff_ffff,
            N,
        ),
        (
            true,
            0xffff_ffff,
            0xffff_fffb,
            2,
            0xffff_ffff,
            0xffff_fffe,
            N,
        ),
        (true, 0, 2, 3, 2, 0, Z),
        (true, 0xffff_ffff, 0x8000_0000, 1, 0, 0x8000_0000, N),
    ] {
        let spec = long_word(3, 4, signed, true);
        check_long_div(spec, (hi_in, lo_in), divisor, (hi_out, lo_out), flags);
    }
}

#[test]
fn long_division_aliasing_prefers_quotient_over_remainder() {
    // Wide DIVU.L D1,D3:D3: dividend is D3:D3 = $0000_0001_0000_0001, / 2 = q $8000_0000 r 1.
    // Wide DIVS.L D1,D3:D3: dividend is D3:D3 = -1, / 2 = q 0 r -1.
    for (signed, before, divisor, after, flags) in
        [(false, 1, 2, 0x8000_0000, N), (true, 0xffff_ffff, 2, 0, Z)]
    {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[1] = divisor;
        cpu.registers.d[3] = before;
        let code = [0x4c41, long_word(3, 3, signed, true)];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
        assert_eq!(cpu.registers.d[3], after);
        assert_eq!(cpu.registers.sr, 0x2700 | flags);
    }

    // DIVSL.L D3,D3:D2 -> divisor D3 sampled before receiving remainder.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 10;
    cpu.registers.d[3] = 3;
    let code = [0x4c43, long_word(2, 3, true, false)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 3);
    assert_eq!(cpu.registers.d[3], 1);
    assert_eq!(cpu.registers.sr, 0x2700);

    // DIVU.L D2,D2 -> self-division.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 7;
    let code = [0x4c42, long_word(2, 2, false, false)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 1);
    assert_eq!(cpu.registers.sr, 0x2700);
}

#[test]
fn long_division_overflow_preserves_destinations_and_models_undefined_flags() {
    // DIVU.L/DIVS.L/DIVSL.L D1,D4:D3 (or D3). U-4913 records the provisional N and Z values.
    for (signed, wide, high_reg, hi, lo, divisor, ccr_in, flags) in [
        // Unsigned wide overflow
        (false, true, 4, 1, 0, 1, X | C, X | Z | V),
        (false, true, 4, 1, 0x8000_0000, 1, X | C, X | N | V),
        (
            false,
            true,
            4,
            0xffff_ffff,
            0,
            0xffff_ffff,
            X | N | C,
            X | Z | V,
        ),
        // Signed narrow INT32_MIN / -1 (both DIVS.L and DIVSL.L)
        (
            true,
            false,
            3,
            0x1234_5678,
            0x8000_0000,
            0xffff_ffff,
            X | C,
            X | N | V,
        ),
        (
            true,
            false,
            4,
            0x1234_5678,
            0x8000_0000,
            0xffff_ffff,
            X | C,
            X | N | V,
        ),
        // Signed wide overflow: preserves incoming Z (U-4913), handles INT32_MIN/-1 and INT64_MIN/-1
        (true, true, 4, 0, 0x8000_0000, 1, X | N | Z | C, X | Z | V),
        (true, true, 4, 0, 0x8000_0000, 1, X | N | C, X | V),
        (true, true, 4, 1, 0x8000_0000, 1, X | C, X | N | V),
        (
            true,
            true,
            4,
            0xffff_ffff,
            0x8000_0000,
            0xffff_ffff,
            X | N | C,
            X | V,
        ),
        (
            true,
            true,
            4,
            0x8000_0000,
            0,
            0xffff_ffff,
            X | N | Z | C,
            X | Z | V,
        ),
        (true, true, 4, 0x8000_0000, 0, 0xffff_ffff, X | N | C, X | V),
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[1] = divisor;
        cpu.registers.d[3] = lo;
        cpu.registers.d[4] = hi;
        cpu.registers.set_ccr(ccr_in);
        let before = cpu.registers.d;
        let code = [0x4c41, long_word(3, high_reg, signed, wide)];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
        assert_eq!(cpu.registers.d, before);
        assert_eq!(cpu.registers.sr, 0x2700 | flags);
    }
}

#[test]
fn long_muldiv_resolves_split_pc_relative_and_full_indexed_operands() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[2] = 0x303;
    cpu.registers.d[3] = 0x0002_0003;
    cpu.registers.set_ccr(X | V | C);
    memory.write_long(0x303, 0x0001_0000);
    memory.write_long(0x1028, 3);
    // MULU.L (A2)+,D4:D3 then DIVU.L (32,PC),D4:D3 (with reserved second-word bits set, U-4965).
    // Displacement for (32,PC) lives at $1008 -> operand at $1028.
    let code = [
        0x4c1a,
        long_word(3, 4, false, true),
        0x4c7a,
        long_word(3, 4, false, true) | 0x83f8,
        32,
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x303, false, 1, DATA),
            (0x304, false, 3, DATA),
            (0x1028, false, 4, PROGRAM),
        ]
    );
    assert_eq!(cpu.registers.a[2], 0x307);
    assert_eq!(cpu.registers.d[3], 0xaaab_aaaa);
    assert_eq!(cpu.registers.d[4], 2);
    assert_eq!(cpu.registers.sr, 0x2700 | X | N);

    // Full memory-indirect EA: MULS.L ([16.L,A0],4.L),D2:D1 across byte port with cuts.
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x220;
    cpu.registers.d[1] = 0x8000_0001;
    memory.write_long(0x230, 0x300);
    memory.write_long(0x304, 0xffff_fffe);
    let code = [0x4c30, long_word(1, 2, true, true), 0x0173, 0, 16, 0, 4];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!(
        cycles,
        [
            (0x230, false, 1, DATA),
            (0x231, false, 1, DATA),
            (0x232, false, 1, DATA),
            (0x233, false, 1, DATA),
            (0x304, false, 1, DATA),
            (0x305, false, 1, DATA),
            (0x306, false, 1, DATA),
            (0x307, false, 1, DATA),
        ]
    );
    assert_eq!(cpu.registers.d[2], 0);
    assert_eq!(cpu.registers.d[1], 0xffff_fffe);
    assert_eq!(cpu.registers.sr, 0x2700);
}

#[test]
fn long_zero_divide_finishes_read_and_stacks_vector_five_before_trace() {
    // Unsigned DIVUL.L (A7)+,D4:D3 in user mode: completes split read and stacks vector 5.
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.vbr = 0x400;
    cpu.registers.a[7] = 0x800;
    cpu.registers.usp = 0x303;
    cpu.registers.set_sr(X | Z | C);
    cpu.registers.d[3] = 0x8000_0001;
    cpu.registers.d[4] = 0x1234_5678;
    memory.write_long(0x414, 0x2000);
    let code = [0x4c5f, long_word(3, 4, false, false)];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
    assert_eq!(
        cycles[..2],
        [
            (0x303, false, 1, FC_USER_DATA),
            (0x304, false, 3, FC_USER_DATA),
        ]
    );
    assert_eq!(cycles.last(), Some(&(0x414, false, 4, DATA)));
    assert_eq!(cpu.registers.d[3], 0x8000_0001);
    assert_eq!(cpu.registers.d[4], 0x1234_5678);
    assert_eq!(cpu.registers.usp, 0x307);
    assert_eq!(cpu.registers.a[7], 0x7f4);
    assert_eq!(memory.read_word(0x7f4), X | N | V);
    assert_eq!(memory.read_long(0x7f6), 0x1006);
    assert_eq!(memory.read_word(0x7fa), 0x2014);
    assert_eq!(memory.read_long(0x7fc), 0x1002);

    // Signed DIVS.L #0,D4:D3 with T0 enabled: keeps V (U-4913) and stacks next PC ($1008) before trace.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T0 | N | V | C);
    cpu.registers.d[3] = 0xffff_fff9;
    cpu.registers.d[4] = 0xaaaa_bbbb;
    memory.write_long(20, 0x2000);
    memory.write_long(36, 0x2100);
    let code = [0x4c7c, long_word(3, 4, true, true), 0, 0];
    run_to(&mut cpu, &mut memory, &code, Port::Word, Some(0x2100), None);
    assert_eq!(cpu.registers.d[3], 0xffff_fff9);
    assert_eq!(cpu.registers.d[4], 0xaaaa_bbbb);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T0 | Z | V);
    assert_eq!(memory.read_long(0x7f6), 0x1008);
    assert_eq!(memory.read_word(0x7fa), 0x2014);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
    assert_eq!(cpu.registers.a[7], 0x7e8);
    assert_eq!(memory.read_long(0x7ea), 0x2000);
    assert_eq!(memory.read_word(0x7ee), 0x2024);
    assert_eq!(memory.read_long(0x7f0), 0x1000);

    // Signed DIVS.L #0,D3 with incoming V clear keeps V clear (U-4913).
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | N | C);
    cpu.registers.d[3] = 42;
    memory.write_long(20, 0x2000);
    let code = [0x4c7c, long_word(3, 3, true, false), 0, 0];
    run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
    assert_eq!(cpu.registers.d[3], 42);
    assert_eq!(memory.read_word(0x7f4), SR_S | Z);
    assert_eq!(memory.read_long(0x7f6), 0x1008);
    assert_eq!(memory.read_word(0x7fa), 0x2014);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}
