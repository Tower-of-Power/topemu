// SPDX-License-Identifier: MPL-2.0
//! Fetched 68EC020 arithmetic. The shared harness delays each bus grant
//! and saves and restores the continuation at every clock.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, X, Z, program, run_to};
use crate::state::{SR_S, SR_T1};

#[test]
fn arithmetic_register_results_preserve_unused_bits_and_replace_the_flags() {
    // D0 is one. Start with X and Z set to distinguish ordinary arithmetic
    // from operations that consume the previous carry or cumulative zero.
    for (code, before, result, flags) in [
        (&[0xd400][..], 0xabcd_007f, 0xabcd_0080, N | V), // ADD.B D0,D2
        (&[0x9440][..], 0xabcd_8000, 0xabcd_7fff, V),     // SUB.W D0,D2
        (&[0xd482][..], 0x8000_0000, 0, X | Z | V | C),   // ADD.L D2,D2
        (&[0x0602, 0xab01][..], 0x1234_56ff, 0x1234_5600, X | Z | C),
        (&[0x0442, 2][..], 0x1234_0001, 0x1234_ffff, X | N | C),
        (&[0x0682, 0x1234, 0x5678][..], 1, 0x1234_5679, 0),
        (&[0x5002][..], 0xaaaa_00f8, 0xaaaa_0000, X | Z | C), // ADDQ.B #8,D2
        (&[0x5782][..], 0, 0xffff_fffd, X | N | C),           // SUBQ.L #3,D2
        (&[0xd500][..], 0xaaaa_00fe, 0xaaaa_0000, X | Z | C), // ADDX.B D0,D2
        (&[0x9540][..], 0xaaaa_0002, 0xaaaa_0000, Z),         // SUBX.W D0,D2
        (&[0x4442][..], 0xabcd_8000, 0xabcd_8000, X | N | V | C), // NEG.W D2
        (&[0x4082][..], u32::MAX, 0, X | Z | C),              // NEGX.L D2
        (&[0xb400][..], 0xaaaa_0080, 0xaaaa_0080, X | V),     // CMP.B D0,D2
        (&[0x0c42, 0xffff][..], 0x1234_0000, 0x1234_0000, X | C),
    ] {
        let mut cpu = Cpu::new(0x1002);
        cpu.registers.d[0] = 1;
        cpu.registers.d[2] = before;
        cpu.registers.set_ccr(X | Z | N | V | C);
        assert!(program(&mut cpu, &mut Memory::new(), code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[0], 1);
        assert_eq!(cpu.registers.d[2], result, "{code:x?}");
        assert_eq!(cpu.registers.sr, 0x2700 | flags, "{code:x?}");
    }
}

#[test]
fn source_eas_include_immediates_and_address_registers() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[3] = 0xface_0080;
    let code = [
        0xd23c, 0xabff, // ADD.B #$ff,D1
        0x924b, // SUB.W A3,D1
        0xd2bc, 0x1234, 0x5600, // ADD.L #$12345600,D1
        0xb2bc, 0x1234, 0x567f, // CMP.L #$1234567f,D1
    ];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
    assert_eq!(cpu.registers.d[1], 0x1234_567f);
    assert_eq!(cpu.registers.a[3], 0xface_0080);
    assert_eq!(cpu.registers.sr & 31, Z);
}

#[test]
fn address_arithmetic_uses_all_bits_and_does_not_change_the_ccr() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | N | V | C);
    cpu.registers.a[1] = 0x300;
    cpu.registers.a[2] = 0x0001_0000;
    cpu.registers.a[3] = 0xffff_fffc;
    memory.write_word(0x300, 0xfffc);
    let code = [
        0xd2d9, // ADDA.W (A1)+,A1, add -4 to the updated $302
        0x94fc, 0xffff, // SUBA.W #-1,A2
        0x504b, // ADDQ.W #8,A3
        0x574a, // SUBQ.W #3,A2
        0xd9fc, 0x0123, 0x4567, // ADDA.L #$01234567,A4
        0x99ca, // SUBA.L A2,A4
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(cycles, [(0x300, false, 2, DATA)]);
    assert_eq!(cpu.registers.a[1..5], [0x2fe, 0xfffe, 4, 0x0122_4569]);
    assert_eq!(cpu.registers.sr, 0x2700 | X | N | V | C);
}

#[test]
fn cmpa_extends_only_a_word_source_and_keeps_x_independent_of_borrow() {
    for (code, before, flags) in [
        (&[0xb6fc, 0x8000][..], X, X | Z),
        (&[0xb7fc, 0, 0x8000][..], 0, N),
        (&[0xb7fc, 0xffff, 0x8001][..], 0, N | C),
    ] {
        let mut cpu = Cpu::new(0x1002);
        cpu.registers.a[3] = 0xffff_8000;
        cpu.registers.set_ccr(before);
        assert!(program(&mut cpu, &mut Memory::new(), code, Port::Long).is_empty());
        assert_eq!(cpu.registers.a[3], 0xffff_8000);
        assert_eq!(cpu.registers.sr & 31, flags);
    }
}

#[test]
fn long_immediate_survives_a_full_indirect_ea_and_split_writeback() {
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    memory.write_long(0x210, 0x300);
    memory.write_long(0x303, 0xedcb_a988);
    // ADDI.L #$12345678,([16.L,A0],3.L)
    let code = [0x06b0, 0x1234, 0x5678, 0x0173, 0, 16, 0, 3];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x210, false, 4, DATA),
            (0x303, false, 1, DATA),
            (0x304, false, 3, DATA),
            (0x303, true, 1, DATA),
            (0x304, true, 3, DATA),
        ]
    );
    assert_eq!(memory.read_long(0x303), 0);
    assert_eq!(cpu.registers.sr & 31, X | Z | C);
    assert_eq!(cpu.pending.cas_update, 0);
}

#[test]
fn cmpi_relative_to_pc_reads_after_the_immediate_and_never_writes() {
    // The short forms count from $1004, the long form from $1006.
    for (code, width) in [
        (&[0x0c3a, 0xab89, 32][..], 1), // CMPI.B #$89,(32,PC)
        (&[0x0c7a, 0x89ab, 32][..], 2), // CMPI.W #$89ab,(32,PC)
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.set_ccr(X);
        memory.write_word(0x1024, 0x89ab);
        let cycles = program(&mut cpu, &mut memory, code, Port::Word);
        assert_eq!(cycles, [(0x1024, false, width, PROGRAM)]);
        assert_eq!(cpu.registers.sr & 31, X | Z);
    }

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X);
    memory.write_long(0x1026, 0x89ab_cdef);
    // CMPI.L #$89abcdef,(32,PC). The displacement is at $1006.
    let code = [0x0cba, 0x89ab, 0xcdef, 32];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(
        cycles,
        [(0x1026, false, 2, PROGRAM), (0x1028, false, 2, PROGRAM)]
    );
    assert_eq!(cpu.registers.sr & 31, X | Z);
}

#[test]
fn byte_immediates_update_the_stack_once_per_operand() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[7] = 0x200;
    memory.bytes[0x200..0x204].copy_from_slice(&[0xff, 0x55, 0, 0xaa]);
    let code = [
        0x061f, 0xab02, // ADDI.B #2,(A7)+
        0x061f, 1, // ADDI.B #1,(A7)+
        0x0427, 0xcd02, // SUBI.B #2,-(A7)
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x200, false, 1, DATA),
            (0x200, true, 1, DATA),
            (0x202, false, 1, DATA),
            (0x202, true, 1, DATA),
            (0x202, false, 1, DATA),
            (0x202, true, 1, DATA),
        ]
    );
    assert_eq!(cpu.registers.a[7], 0x202);
    assert_eq!(&memory.bytes[0x200..0x204], &[1, 0x55, 0xff, 0xaa]);
    assert_eq!(cpu.registers.sr & 31, X | N | C);
}

#[test]
fn memory_sources_step_by_width_and_only_change_the_data_register() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[2] = 0x300;
    cpu.registers.d[4] = 0x8000_0001;
    memory.write_long(0x300, 0x8000_ffff);
    memory.write_word(0x304, 0xffff);
    memory.bytes[0x306] = 1;
    // ADD.L (A2)+,D4 wraps to $00010000. SUB.W (A2)+,D4 borrows,
    // then CMP.B (A2)+,D4 sees equality without clearing X.
    let code = [0xd89a, 0x985a, 0xb81a];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x300, false, 4, DATA),
            (0x304, false, 2, DATA),
            (0x306, false, 1, DATA),
        ]
    );
    assert_eq!(cpu.registers.d[4], 0x0001_0001);
    assert_eq!(cpu.registers.a[2], 0x307);
    assert_eq!(cpu.registers.sr & 31, X | Z);
}

#[test]
fn memory_arithmetic_reads_once_and_reuses_the_original_address() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    cpu.registers.d[1] = 0x1234_0002;
    memory.write_long(0x200, 0x1000_0001);
    memory.write_word(0x204, 0x8000);
    memory.bytes[0x206] = 0xf8;
    let code = [
        0xd398, // ADD.L D1,(A0)+
        0x9358, // SUB.W D1,(A0)+
        0x5018, // ADDQ.B #8,(A0)+
        0x5320, // SUBQ.B #1,-(A0)
        0x4460, // NEG.W -(A0)
        0x40a0, // NEGX.L -(A0)
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    let expected = [
        (0x200, 4),
        (0x204, 2),
        (0x206, 1),
        (0x206, 1),
        (0x204, 2),
        (0x200, 4),
    ]
    .map(|(address, size)| [(address, false, size, DATA), (address, true, size, DATA)]);
    assert_eq!(cycles, expected.as_flattened());
    assert_eq!(cpu.registers.a[0], 0x200);
    assert_eq!(cpu.registers.d[1], 0x1234_0002);
    assert_eq!(memory.read_long(0x200), 0xddcb_fffc);
    assert_eq!(memory.read_word(0x204), 0x8002);
    assert_eq!(memory.bytes[0x206], 0xff);
    assert_eq!(cpu.registers.sr & 31, X | N | C);
}

#[test]
fn extend_memory_pairs_and_cmpm_step_a_shared_user_stack_twice() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x210;
    cpu.registers.set_sr(Z);
    memory.bytes[0x20e] = 1;
    memory.bytes[0x20c] = 0xff;
    memory.bytes[0x20a] = 2;
    memory.bytes[0x208] = 3;
    // ADDX.B -(A7),-(A7) sets X, SUBX.B -(A7),-(A7) consumes it.
    // CMPM.B (A7)+,(A7)+ compares 2 against zero.
    let cycles = program(&mut cpu, &mut memory, &[0xdf0f, 0x9f0f, 0xbf0f], Port::Byte);
    assert_eq!(
        cycles,
        [
            (0x20e, false, 1, FC_USER_DATA),
            (0x20c, false, 1, FC_USER_DATA),
            (0x20c, true, 1, FC_USER_DATA),
            (0x20a, false, 1, FC_USER_DATA),
            (0x208, false, 1, FC_USER_DATA),
            (0x208, true, 1, FC_USER_DATA),
            (0x208, false, 1, FC_USER_DATA),
            (0x20a, false, 1, FC_USER_DATA),
        ]
    );
    assert_eq!(memory.bytes[0x20c], 0);
    assert_eq!(memory.bytes[0x208], 0);
    assert_eq!(cpu.registers.a[7], 0x20c);
    assert_eq!(cpu.registers.sr, 0);
}

#[test]
fn cmpm_compares_the_second_word_against_the_first_without_writeback() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x200;
    cpu.registers.a[2] = 0x300;
    cpu.registers.set_ccr(X | C);
    memory.write_word(0x200, 1);
    memory.write_word(0x300, 0x8000);
    // CMPM.W (A0)+,(A2)+
    let cycles = program(&mut cpu, &mut memory, &[0xb548], Port::Word);
    assert_eq!(cycles, [(0x200, false, 2, DATA), (0x300, false, 2, DATA)]);
    assert_eq!(cpu.registers.a[0], 0x202);
    assert_eq!(cpu.registers.a[2], 0x302);
    assert_eq!(cpu.registers.sr & 31, X | V);
}

#[test]
fn long_extend_pairs_keep_the_full_source_and_cumulative_zero() {
    for incoming in [0, Z] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x205;
        cpu.registers.a[1] = 0x309;
        cpu.registers.set_ccr(incoming);
        memory.write_long(0x201, 0x1234_5678);
        memory.write_long(0x305, 0xedcb_a988);
        // ADDX.L -(A0),-(A1)
        let cycles = program(&mut cpu, &mut memory, &[0xd388], Port::Long);
        assert_eq!(
            cycles,
            [
                (0x201, false, 3, DATA),
                (0x204, false, 1, DATA),
                (0x305, false, 3, DATA),
                (0x308, false, 1, DATA),
                (0x305, true, 3, DATA),
                (0x308, true, 1, DATA),
            ]
        );
        assert_eq!(cpu.registers.a[..2], [0x201, 0x305]);
        assert_eq!(memory.read_long(0x305), 0);
        assert_eq!(cpu.registers.sr & 31, X | incoming | C);
    }
}

#[test]
fn trace_stacks_the_updated_flags_after_the_last_arithmetic_write() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x303;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1);
    memory.write_long(36, 0x2000);
    memory.write_long(0x303, 0x1234_5677);
    // SUBI.L #$12345678,(A0)+
    let code = [0x0498, 0x1234, 0x5678];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Long, Some(0x2000), None);
    assert_eq!(
        cycles[..4],
        [
            (0x303, false, 1, DATA),
            (0x304, false, 3, DATA),
            (0x303, true, 1, DATA),
            (0x304, true, 3, DATA),
        ]
    );
    assert_eq!(memory.read_long(0x303), u32::MAX);
    assert_eq!(cpu.registers.a[0], 0x307);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X | N | C);
    assert_eq!(memory.read_long(0x7f6), 0x1006);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}
