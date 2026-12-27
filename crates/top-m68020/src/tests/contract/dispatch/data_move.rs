// SPDX-License-Identifier: MPL-2.0
//! Fetched 68EC020 data movement. The shared harness restores the CPU
//! after every clock and holds each grant before completing it.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, Vec, X, Z, program, run_to};
use crate::state::{SR_S, SR_T1};

#[test]
fn move_to_data_registers_and_unary_results_use_the_selected_width() {
    for (code, result, flags) in [
        (&[0x163c, 0x0080][..], 0xabcd_8080, X | N), // MOVE.B #$80,D3
        (&[0x363c, 0][..], 0xabcd_0000, X | Z),      // MOVE.W #0,D3
        (&[0x263c, 0x1234, 0x5678][..], 0x1234_5678, X),
        (&[0x7680][..], 0xffff_ff80, X | N), // MOVEQ #-128,D3
        (&[0x7600][..], 0, X | Z),
        (&[0x4843][..], 0x80fe_abcd, X | N), // SWAP D3
        (&[0x4883][..], 0xabcd_fffe, X | N), // EXT.W D3
        (&[0x48c3][..], 0xffff_80fe, X | N), // EXT.L D3
        (&[0x49c3][..], 0xffff_fffe, X | N), // EXTB.L D3
        (&[0x4203][..], 0xabcd_8000, X | Z), // CLR.B D3
        (&[0x4243][..], 0xabcd_0000, X | Z), // CLR.W D3
        (&[0x4283][..], 0, X | Z),           // CLR.L D3
    ] {
        let mut cpu = Cpu::new(0x1002);
        cpu.registers.d[3] = 0xabcd_80fe;
        cpu.registers.set_ccr(X | Z | V | C);
        assert!(program(&mut cpu, &mut Memory::new(), code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[3], result, "{code:x?}");
        assert_eq!(cpu.registers.sr, 0x2700 | flags, "{code:x?}");
    }
}

#[test]
fn movea_sign_extends_and_a_load_can_replace_its_own_incremented_base() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | V | C);
    memory.write_long(0x300, 0xfedc_ba98);
    let code = [
        0x347c, 0x8001, // MOVEA.W #$8001,A2
        0x264a, // MOVEA.L A2,A3
        0x207c, 0, 0x300,  // MOVEA.L #$300,A0
        0x2058, // MOVEA.L (A0)+,A0
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(cycles, [(0x300, false, 4, DATA)]);
    assert_eq!(
        cpu.registers.a[..4],
        [0xfedc_ba98, 0, 0xffff_8001, 0xffff_8001]
    );
    assert_eq!(cpu.registers.sr & 31, X | V | C);
}

#[test]
fn move_resolves_each_full_extension_and_reads_each_pointer_once() {
    for port in [Port::Byte, Port::Word, Port::Long] {
        let mut cpu = Cpu::new(0x1002);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x200;
        cpu.registers.a[1] = 0x400;
        cpu.registers.set_ccr(X | Z | V | C);
        memory.write_long(0x210, 0x300);
        memory.write_long(0x303, 0x89ab_cdef);
        memory.write_long(0x420, 0x500);
        // MOVE.L ([16.L,A0],3.L),([32.L,A1],1.L)
        let code = [0x23b0, 0x0173, 0, 16, 0, 3, 0x0173, 0, 32, 0, 1];
        let cycles = program(&mut cpu, &mut memory, &code, port);
        let mut expected = Vec::new();
        for (start, write) in [
            (0x210, false),
            (0x303, false),
            (0x420, false),
            (0x501, true),
        ] {
            let width = u32::from(port.bytes());
            let mut addr = start;
            while addr < start + 4 {
                let count = (width - addr % width).min(start + 4 - addr);
                expected.push((addr, write, u8::try_from(count).unwrap(), DATA));
                addr += count;
            }
        }
        assert_eq!(cycles, expected);
        assert_eq!(memory.read_long(0x501), 0x89ab_cdef);
        assert_eq!(cpu.registers.sr & 31, X | N);
    }
}

#[test]
fn move_samples_the_source_before_destination_updates_even_on_the_same_register() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x200;
    cpu.registers.set_sr(V | C);
    cpu.registers.a[1] = 0x308;
    memory.bytes[0x200] = 0x80;
    let code = [
        0x1edf, // MOVE.B (A7)+,(A7)+
        0x2309, // MOVE.L A1,-(A1)
        0x3319, // MOVE.W (A1)+,-(A1)
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x200, false, 1, FC_USER_DATA),
            (0x202, true, 1, FC_USER_DATA),
            (0x304, true, 4, FC_USER_DATA),
            (0x304, false, 2, FC_USER_DATA),
            (0x304, true, 2, FC_USER_DATA),
        ]
    );
    assert_eq!(cpu.registers.a[7], 0x204);
    assert_eq!(cpu.registers.a[1], 0x304);
    assert_eq!(memory.bytes[0x202], 0x80);
    assert_eq!(memory.read_long(0x304), 0x308);
    assert_eq!(cpu.registers.sr, Z);
}

#[test]
fn move_pc_relative_reads_program_space_and_writes_only_the_destination_width() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[3] = 0x400;
    memory.write_word(0x1022, 0x8001);
    memory.write_long(0x400, u32::MAX);
    // MOVE.W (32,PC),(1,A3)
    let cycles = program(&mut cpu, &mut memory, &[0x377a, 32, 1], Port::Long);
    assert_eq!(
        cycles,
        [(0x1022, false, 2, PROGRAM), (0x401, true, 2, DATA)]
    );
    assert_eq!(memory.read_long(0x400), 0xff80_01ff);
    assert_eq!(cpu.registers.sr & 31, N);
}

#[test]
fn clear_memory_writes_without_an_operand_read_or_lock() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | N | V | C);
    cpu.registers.a[0] = 0x201;
    memory.bytes[0x200..0x209].fill(0xff);
    // CLR.B, CLR.W and CLR.L through (A0)+.
    let cycles = program(&mut cpu, &mut memory, &[0x4218, 0x4258, 0x4298], Port::Long);
    assert_eq!(
        cycles,
        [
            (0x201, true, 1, DATA),
            (0x202, true, 2, DATA),
            (0x204, true, 4, DATA)
        ]
    );
    assert_eq!(cpu.registers.a[0], 0x208);
    assert_eq!(
        &memory.bytes[0x200..0x209],
        &[255, 0, 0, 0, 0, 0, 0, 0, 255]
    );
    assert_eq!(cpu.registers.sr & 31, X | Z);
}

#[test]
fn lea_and_pea_use_the_address_and_all_exchanges_preserve_flags() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | N | V | C);
    cpu.registers.d[0] = 0x1234_5678;
    cpu.registers.d[1] = 2;
    cpu.registers.a[2] = 0x7654_3210;
    cpu.registers.a[7] = 0x304;
    let code = [
        0x43fa, 0xfffc, // LEA (-4,PC),A1
        0x486f, 4,      // PEA (4,A7)
        0xc141, // EXG D0,D1
        0xc34a, // EXG A1,A2
        0xc389, // EXG D1,A1
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(cycles, [(0x300, true, 2, DATA), (0x302, true, 2, DATA)]);
    assert_eq!(memory.read_long(0x300), 0x308);
    assert_eq!(cpu.registers.a[7], 0x300);
    assert_eq!(cpu.registers.a[1..3], [0x1234_5678, 0xffe]);
    assert_eq!(cpu.registers.d[..2], [2, 0x7654_3210]);
    assert_eq!(cpu.registers.sr & 31, X | N | V | C);
}

#[test]
fn movem_reverses_the_predecrement_mask_and_stores_the_first_decrement_for_the_base() {
    for (opcode, width) in [(0x48a2, 2_u8), (0x48e2, 4)] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.d[0] = 0x1111_2222;
        cpu.registers.a[2] = 0x400;
        cpu.registers.a[3] = 0x3333_4444;
        cpu.registers.set_ccr(X | Z | V | C);
        // MOVEM D0/A2-A3,-(A2). The base is the second register stored.
        let cycles = program(&mut cpu, &mut memory, &[opcode, 0x8030], Port::Long);
        let bytes = u32::from(width);
        let addresses = [0x400 - bytes, 0x400 - 2 * bytes, 0x400 - 3 * bytes];
        assert_eq!(cycles, addresses.map(|addr| (addr, true, width, DATA)));
        let values = [0x3333_4444, 0x400 - bytes, 0x1111_2222];
        for (addr, value) in addresses.into_iter().zip(values) {
            if width == 2 {
                assert_eq!(u32::from(memory.read_word(addr)), value & 0xffff);
            } else {
                assert_eq!(memory.read_long(addr), value);
            }
        }
        assert_eq!(cpu.registers.a[2], addresses[2]);
        assert_eq!(cpu.registers.sr & 31, X | Z | V | C);
    }
}

#[test]
fn movem_reads_the_postincrement_base_slot_and_extends_every_word() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[1] = 0x300;
    cpu.registers.set_ccr(X | N | V);
    memory.write_long(0x300, 0x8001_7777);
    memory.write_long(0x304, 0xabcd_ffff);
    // MOVEM.W (A1)+,D0/D7/A1/A7
    let cycles = program(&mut cpu, &mut memory, &[0x4c99, 0x8281], Port::Long);
    assert_eq!(
        cycles,
        [0x300, 0x302, 0x304, 0x306].map(|a| (a, false, 2, DATA))
    );
    assert_eq!(cpu.registers.d[0], 0xffff_8001);
    assert_eq!(cpu.registers.d[7], 0x7777);
    assert_eq!(cpu.registers.a[1], 0x308);
    assert_eq!(cpu.registers.a[7], u32::MAX);
    assert_eq!(cpu.registers.sr & 31, X | N | V);
}

#[test]
fn movem_control_modes_keep_the_cursor_when_a_load_changes_the_base() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x300;
    cpu.registers.d[0] = 0xaabb_ccdd;
    cpu.registers.d[7] = 0x1234_5678;
    memory.write_long(0x102c, 0x9876_5432);
    let code = [
        0x48d0, 0x0081, // MOVEM.L D0/D7,(A0)
        0x4cd0, 0x0300, // MOVEM.L (A0),A0/A1
        0x4cfa, 0x0004, 32, // MOVEM.L (32,PC),D2. Displacement at $100C.
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x300, true, 4, DATA),
            (0x304, true, 4, DATA),
            (0x300, false, 4, DATA),
            (0x304, false, 4, DATA),
            (0x102c, false, 4, PROGRAM),
        ]
    );
    assert_eq!(cpu.registers.a[..2], [0xaabb_ccdd, 0x1234_5678]);
    assert_eq!(cpu.registers.d[2], 0x9876_5432);
}

#[test]
fn movem_empty_masks_consume_the_ea_but_leave_the_base_untouched() {
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.a[7] = 0x400;
    let code = [0x48e7, 0, 0x4c9f, 0, 0x48b9, 0, 0, 0x300, 0x7401];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
    assert_eq!(cpu.registers.a[7], 0x400);
    assert_eq!(cpu.registers.d[2], 1);
}

#[test]
fn movem_finishes_all_sixteen_split_loads_before_trace_entry() {
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_sr(SR_S | SR_T1 | X);
    cpu.registers.a[0] = 0x301;
    for n in 0..15 {
        memory.write_long(0x301 + 4 * n, 0x8000_0000 + n);
    }
    memory.write_long(0x33d, 0x800);
    memory.write_long(36, 0x2000);
    // MOVEM.L (A0)+,D0-D7/A0-A7. Trace stacks on the newly loaded A7.
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x4cd8, 0xffff],
        Port::Byte,
        Some(0x2000),
        None,
    );
    for (address, &cycle) in (0x301..0x341).zip(&cycles[..64]) {
        assert_eq!(cycle, (address, false, 1, DATA));
    }
    assert_eq!(cycles[64], (0x7fe, true, 1, DATA));
    assert_eq!(cpu.registers.d[7], 0x8000_0007);
    assert_eq!(cpu.registers.a[0], 0x341);
    assert_eq!(cpu.registers.a[6], 0x8000_000e);
    assert_eq!(cpu.registers.a[7], 0x7f4);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}

#[test]
fn movep_uses_alternating_bytes_in_both_directions_with_a_signed_offset() {
    for (store, load, len, result) in [
        (0x0589, 0x0709, 2, 0xface_cdef),
        (0x05c9, 0x0749, 4, 0x89ab_cdef),
    ] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[1] = 0x205;
        cpu.registers.d[2] = 0x89ab_cdef;
        cpu.registers.d[3] = 0xface_5555;
        cpu.registers.set_ccr(X | Z | C);
        memory.bytes[0x200..0x209].fill(0x55);
        // MOVEP D2,(-4,A1) then MOVEP (-4,A1),D3
        let code = [store, 0xfffc, load, 0xfffc];
        let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
        let mut expected = Vec::new();
        for write in [true, false] {
            for index in 0..len {
                expected.push((0x201 + 2 * index, write, 1, DATA));
            }
        }
        assert_eq!(cycles, expected);
        let bytes = if len == 2 {
            [0x55, 0xcd, 0x55, 0xef, 0x55, 0x55, 0x55, 0x55, 0x55]
        } else {
            [0x55, 0x89, 0x55, 0xab, 0x55, 0xcd, 0x55, 0xef, 0x55]
        };
        assert_eq!(memory.bytes[0x200..0x209], bytes);
        assert_eq!(cpu.registers.d[3], result);
        assert_eq!(cpu.registers.a[1], 0x205);
        assert_eq!(cpu.registers.sr & 31, X | Z | C);
    }
}
