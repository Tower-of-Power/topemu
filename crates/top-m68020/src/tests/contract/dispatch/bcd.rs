// SPDX-License-Identifier: MPL-2.0
//! Packed decimal instructions (`ABCD`, `SBCD`, `NBCD`, `PACK`, `UNPK`)
//! through the instruction pipe, with delayed grants and save/restore at
//! every clock in the shared dispatch harness.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, Port, V, Vec, X, Z, program, run_to};
use crate::state::{SR_M, SR_S, SR_T1};

const fn abcd_reg(src: u16, dst: u16) -> u16 {
    0xc100 | ((dst & 7) << 9) | (src & 7)
}

const fn abcd_mem(src: u16, dst: u16) -> u16 {
    0xc108 | ((dst & 7) << 9) | (src & 7)
}

const fn sbcd_reg(src: u16, dst: u16) -> u16 {
    0x8100 | ((dst & 7) << 9) | (src & 7)
}

const fn sbcd_mem(src: u16, dst: u16) -> u16 {
    0x8108 | ((dst & 7) << 9) | (src & 7)
}

const fn pack_reg(src: u16, dst: u16) -> u16 {
    0x8140 | ((dst & 7) << 9) | (src & 7)
}

const fn pack_mem(src: u16, dst: u16) -> u16 {
    0x8148 | ((dst & 7) << 9) | (src & 7)
}

const fn unpk_reg(src: u16, dst: u16) -> u16 {
    0x8180 | ((dst & 7) << 9) | (src & 7)
}

const fn unpk_mem(src: u16, dst: u16) -> u16 {
    0x8188 | ((dst & 7) << 9) | (src & 7)
}

const fn nbcd_ea(ea: u16) -> u16 {
    0x4800 | (ea & 0x3f)
}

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

#[test]
fn abcd_register_carry_sticky_zero_aliasing_and_invalid_digits() {
    let cases: [(u8, u8, u16, u8, u16); 9] = [
        (0x00, 0x00, Z | V | C, 0x00, Z),
        (0x00, 0x00, N | V | C, 0x00, 0),
        (0x19, 0x28, Z | V, 0x47, 0),
        (0x49, 0x31, Z | V, 0x80, N),
        (0x99, 0x00, X | Z | V, 0x00, X | Z | C),
        (0x99, 0x00, X | V, 0x00, X | C),
        (0x99, 0x99, X | Z | V, 0x99, X | N | C),
        (0x0f, 0x10, Z | V, 0x25, 0),
        (0xff, 0x00, X | Z | V, 0x66, X | C),
    ];
    for (source, dest, initial_ccr, expected_byte, expected_ccr) in cases {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[0] = 0x1234_5600 | u32::from(source);
        cpu.registers.d[1] = 0xabcd_ef00 | u32::from(dest);
        cpu.registers.set_ccr(initial_ccr);
        assert!(program(&mut cpu, &mut Memory::new(), &[abcd_reg(0, 1)], Port::Word).is_empty());
        assert_eq!(cpu.registers.d[1], 0xabcd_ef00 | u32::from(expected_byte));
        assert_eq!(cpu.registers.sr, 0x2700 | expected_ccr);
    }

    // Aliased ABCD D2,D2 reads D2 as both source and destination.
    let mut cpu = Cpu::new(0x1002);
    cpu.registers.d[2] = 0xdead_be50;
    cpu.registers.set_ccr(Z | V);
    assert!(program(&mut cpu, &mut Memory::new(), &[abcd_reg(2, 2)], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0xdead_be00);
    assert_eq!(cpu.registers.sr, 0x2700 | X | Z | C);

    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0xdead_be45;
    cpu.registers.set_ccr(Z | V);
    assert!(program(&mut cpu, &mut Memory::new(), &[abcd_reg(2, 2)], Port::Byte).is_empty());
    assert_eq!(cpu.registers.d[2], 0xdead_be90);
    assert_eq!(cpu.registers.sr, 0x2700 | N);
}

#[test]
fn sbcd_register_borrow_sticky_zero_aliasing_and_invalid_digits() {
    let cases: [(u8, u8, u16, u8, u16); 9] = [
        (0x00, 0x00, Z | N | V | C, 0x00, Z),
        (0x00, 0x00, N | V | C, 0x00, 0),
        (0x00, 0x00, X | Z | V, 0x99, X | N | C),
        (0x20, 0x21, X | Z | V, 0x00, Z),
        (0x01, 0x10, Z | V, 0x09, 0),
        (0x01, 0x00, Z | V, 0x99, X | N | C),
        (0x0f, 0x10, Z | V, 0xfb, X | N | C),
        (0xa0, 0x00, Z | N | V, 0x00, X | Z | C),
        (0xff, 0x00, X | Z | V, 0x9a, X | N | C),
    ];
    for (source, dest, initial_ccr, expected_byte, expected_ccr) in cases {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[3] = 0x55aa_0000 | u32::from(source);
        cpu.registers.d[4] = 0xbeef_1200 | u32::from(dest);
        cpu.registers.set_ccr(initial_ccr);
        assert!(program(&mut cpu, &mut Memory::new(), &[sbcd_reg(3, 4)], Port::Word).is_empty());
        assert_eq!(cpu.registers.d[4], 0xbeef_1200 | u32::from(expected_byte));
        assert_eq!(cpu.registers.sr, 0x2700 | expected_ccr);
    }

    // Aliased SBCD D5,D5: D5 - D5 - 0 = 0 (preserves Z), D5 - D5 - 1 = 0x99 (borrow).
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[5] = 0xface_0047;
    cpu.registers.set_ccr(Z | V);
    assert!(program(&mut cpu, &mut Memory::new(), &[sbcd_reg(5, 5)], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[5], 0xface_0000);
    assert_eq!(cpu.registers.sr, 0x2700 | Z);

    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[5] = 0xface_0047;
    cpu.registers.set_ccr(X | Z | V);
    assert!(program(&mut cpu, &mut Memory::new(), &[sbcd_reg(5, 5)], Port::Byte).is_empty());
    assert_eq!(cpu.registers.d[5], 0xface_0099);
    assert_eq!(cpu.registers.sr, 0x2700 | X | N | C);
}

#[test]
fn abcd_and_sbcd_multiprecision_memory_predecrement_propagates_sticky_z() {
    // 19_99_01 + 80_00_99 = 00_00_00 with carry; sticky Z survives all three zero bytes.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x203;
    cpu.registers.a[1] = 0x303;
    cpu.registers.set_ccr(Z | V);
    memory.bytes[0x200..0x203].copy_from_slice(&[0x19, 0x99, 0x01]);
    memory.bytes[0x300..0x303].copy_from_slice(&[0x80, 0x00, 0x99]);
    let code = [abcd_mem(0, 1), abcd_mem(0, 1), abcd_mem(0, 1)];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(
        cycles,
        [
            (0x202, false, 1, DATA),
            (0x302, false, 1, DATA),
            (0x302, true, 1, DATA),
            (0x201, false, 1, DATA),
            (0x301, false, 1, DATA),
            (0x301, true, 1, DATA),
            (0x200, false, 1, DATA),
            (0x300, false, 1, DATA),
            (0x300, true, 1, DATA),
        ]
    );
    assert_eq!((cpu.registers.a[0], cpu.registers.a[1]), (0x200, 0x300));
    assert_eq!(&memory.bytes[0x300..0x303], &[0x00, 0x00, 0x00]);
    assert_eq!(cpu.registers.sr & 31, X | Z | C);

    // 19_99_01 + 80_01_99 = 00_01_00: middle nonzero byte clears sticky Z even though MSD is 0.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x203;
    cpu.registers.a[1] = 0x303;
    cpu.registers.set_ccr(Z);
    memory.bytes[0x200..0x203].copy_from_slice(&[0x19, 0x99, 0x01]);
    memory.bytes[0x300..0x303].copy_from_slice(&[0x80, 0x01, 0x99]);
    let _ = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!(&memory.bytes[0x300..0x303], &[0x00, 0x01, 0x00]);
    assert_eq!(cpu.registers.sr & 31, X | C);

    // Multi-byte SBCD: 00_00_00 - 00_00_01 = 99_99_99 with borrow, then 21_00 - 21_00 preserves Z.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x203;
    cpu.registers.a[1] = 0x303;
    cpu.registers.set_ccr(Z);
    memory.bytes[0x200..0x203].copy_from_slice(&[0x00, 0x00, 0x01]);
    memory.bytes[0x300..0x303].copy_from_slice(&[0x00, 0x00, 0x00]);
    let sub_code = [sbcd_mem(0, 1), sbcd_mem(0, 1), sbcd_mem(0, 1)];
    let _ = program(&mut cpu, &mut memory, &sub_code, Port::Long);
    assert_eq!(&memory.bytes[0x300..0x303], &[0x99, 0x99, 0x99]);
    assert_eq!(cpu.registers.sr & 31, X | N | C);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x202;
    cpu.registers.a[1] = 0x302;
    cpu.registers.set_ccr(Z | V);
    memory.bytes[0x200..0x202].copy_from_slice(&[0x21, 0x00]);
    memory.bytes[0x300..0x302].copy_from_slice(&[0x21, 0x00]);
    let _ = program(
        &mut cpu,
        &mut memory,
        &[sbcd_mem(0, 1), sbcd_mem(0, 1)],
        Port::Word,
    );
    assert_eq!(&memory.bytes[0x300..0x302], &[0x00, 0x00]);
    assert_eq!(cpu.registers.sr & 31, Z);
}

#[test]
fn abcd_and_sbcd_aliased_address_and_stack_stepping_follow_mode_and_alignment() {
    // Non-A7 aliased -(A2),-(A2) steps by 1 twice: source at $209, dest at $208.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[2] = 0x20a;
    cpu.registers.set_ccr(Z);
    memory.bytes[0x209] = 0x17;
    memory.bytes[0x208] = 0x28;
    let cycles = program(&mut cpu, &mut memory, &[abcd_mem(2, 2)], Port::Long);
    assert_eq!(
        cycles,
        [
            (0x209, false, 1, DATA),
            (0x208, false, 1, DATA),
            (0x208, true, 1, DATA),
        ]
    );
    assert_eq!(cpu.registers.a[2], 0x208);
    assert_eq!(memory.bytes[0x208], 0x45);
    assert_eq!(cpu.registers.sr & 31, 0);

    // Master stack (SR_S | SR_M) and User stack both step A7 by 2 per byte pre-decrement.
    for (initial_sr, expected_fc) in [(SR_S | SR_M | Z, DATA), (Z, FC_USER_DATA)] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.msp = 0x240;
        cpu.registers.usp = 0x240;
        cpu.registers.set_sr(initial_sr);
        memory.bytes[0x23e] = 0x25;
        memory.bytes[0x23c] = 0x25;
        let cycles = program(&mut cpu, &mut memory, &[sbcd_mem(7, 7)], Port::Byte);
        assert_eq!(
            cycles,
            [
                (0x23e, false, 1, expected_fc),
                (0x23c, false, 1, expected_fc),
                (0x23c, true, 1, expected_fc),
            ]
        );
        assert_eq!(cpu.registers.a[7], 0x23c);
        assert_eq!(memory.bytes[0x23c], 0x00);
        assert_eq!(cpu.registers.sr, initial_sr);
    }
}

#[test]
fn nbcd_covers_register_and_all_data_alterable_memory_modes() {
    // Register cases: 0x00 with X=0 preserves Z, 0x00 with X=1 -> 0x99, 0x99 with X=1 -> 0x00 + Z|X|C.
    for (input, initial_ccr, expected_byte, expected_ccr) in [
        (0x00_u8, Z | N | V | C, 0x00_u8, Z),
        (0x00, N | V | C, 0x00, 0),
        (0x00, X | Z | V, 0x99, X | N | C),
        (0x01, Z | V, 0x99, X | N | C),
        (0x99, Z | V, 0x01, X | C),
        (0x99, X | Z | V, 0x00, X | Z | C),
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = 0xcafe_ba00 | u32::from(input);
        cpu.registers.set_ccr(initial_ccr);
        assert!(program(&mut cpu, &mut Memory::new(), &[nbcd_ea(2)], Port::Word).is_empty());
        assert_eq!(cpu.registers.d[2], 0xcafe_ba00 | u32::from(expected_byte));
        assert_eq!(cpu.registers.sr, 0x2700 | expected_ccr);
    }

    // Memory modes in user mode: (A0), (A0)+, -(A0), (A7)+, -(A7), (d16,A0), brief indexed,
    // full memory-indirect, (xxx).W, and (xxx).L.
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x202;
    cpu.registers.set_sr(Z);
    cpu.registers.a[0] = 0x300;
    cpu.registers.a[1] = 0x220;
    cpu.registers.d[1] = 3;
    memory.bytes[0x300] = 0x01; // (A0) -> 0x99 (X=1), (A0)+ -> 0x00 (X=1), -(A0) -> 0x99 (X=1)
    memory.bytes[0x200] = 0x00; // -(A7) -> 0x99 (X=1)
    memory.bytes[0x202] = 0x05; // (A7)+ -> 0x94 (X=1)
    memory.bytes[0x304] = 0x10; // (4,A0) -> 0x89 (X=1)
    memory.bytes[0x30a] = 0x00; // (4,A0,D1.W*2) = $300 + 6 + 4 -> 0x99 (X=1)
    memory.write_long(0x230, 0x340);
    memory.bytes[0x343] = 0x99; // ([16.L,A1],3.L) -> 0x00 (X=1)
    memory.bytes[0x350] = 0x20; // ($0350).W -> 0x79 (X=1)
    memory.bytes[0x351] = 0x45; // ($00000351).L -> 0x54 (X=1)
    let code = [
        nbcd_ea(0x10), // NBCD (A0)   -> $300 = 0x99, A0=$300, X=1
        nbcd_ea(0x18), // NBCD (A0)+  -> $300 = 0x00, A0=$301, X=1
        nbcd_ea(0x20), // NBCD -(A0)  -> $300 = 0x99, A0=$300, X=1
        nbcd_ea(0x27), // NBCD -(A7)  -> $200 = 0x99, A7=$200, X=1
        nbcd_ea(0x1f), // NBCD (A7)+  -> $200 = 0x00, A7=$202, X=1
        nbcd_ea(0x1f), // NBCD (A7)+  -> $202 = 0x94, A7=$204, X=1
        nbcd_ea(0x28),
        4, // NBCD (4,A0) -> $304 = 0x89, X=1
        nbcd_ea(0x30),
        0x1204, // NBCD (4,A0,D1.W*2) -> $30A = 0x99, X=1
        nbcd_ea(0x31),
        0x0173,
        0,
        16,
        0,
        3, // NBCD ([16.L,A1],3.L) -> $343 = 0x00, X=1
        nbcd_ea(0x38),
        0x0350, // NBCD ($0350).W -> $350 = 0x79, X=1
        nbcd_ea(0x39),
        0,
        0x0351, // NBCD ($00000351).L -> $351 = 0x54, X=1
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!(cpu.registers.a[0], 0x300);
    assert_eq!(cpu.registers.a[7], 0x204);
    assert_eq!(memory.bytes[0x300], 0x99);
    assert_eq!(memory.bytes[0x200], 0x00);
    assert_eq!(memory.bytes[0x202], 0x94);
    assert_eq!(memory.bytes[0x304], 0x89);
    assert_eq!(memory.bytes[0x30a], 0x99);
    assert_eq!(memory.bytes[0x343], 0x00);
    assert_eq!(memory.bytes[0x350], 0x79);
    assert_eq!(memory.bytes[0x351], 0x54);
    assert_eq!(cpu.registers.sr, X | C);
    assert!(cycles.iter().all(|&(_, _, _, fc)| fc == FC_USER_DATA));
}

#[test]
fn pack_and_unpk_register_wrap_aliasing_and_ccr_invariance() {
    for preserved in [0, Z, N | C, X | N | Z | V | C] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[0] = 0x1111_000f;
        cpu.registers.d[1] = 0x2222_ffff;
        cpu.registers.d[2] = 0xaaaa_bb35;
        cpu.registers.d[3] = 0xcccc_dddd;
        cpu.registers.set_ccr(preserved);
        // PACK D0,D3,#$00F1 -> 0x000F + 0x00F1 = 0x0100 -> low byte 0x10
        // PACK D1,D1,#$0001 -> aliased wrap 0xFFFF + 0x0001 = 0x0000 -> low byte 0x00
        // UNPK D2,D2,#$3030 -> aliased D2[7:0]=0x35 -> 0x3335, upper word preserved
        // UNPK D1,D4,#$FFFF -> 0x0000 + 0xFFFF = 0xFFFF
        let code = [
            pack_reg(0, 3),
            0x00f1,
            pack_reg(1, 1),
            0x0001,
            unpk_reg(2, 2),
            0x3030,
            unpk_reg(1, 4),
            0xffff,
        ];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[3], 0xcccc_dd10);
        assert_eq!(cpu.registers.d[1], 0x2222_ff00);
        assert_eq!(cpu.registers.d[2], 0xaaaa_3335);
        assert_eq!(cpu.registers.d[4], 0x0000_ffff);
        assert_eq!(cpu.registers.sr, 0x2700 | preserved);
    }

    // EBCDIC unpack and 16-bit wraparound on UNPK (0xFF -> 0x0F0F + 0xF0F1 = 0x0000) and PACK (0x1234 + 0xFFFF = 0x1233 -> 0x23).
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[0] = 0x5555_0059;
    cpu.registers.d[1] = 0x6666_00ff;
    cpu.registers.d[2] = 0x7777_1234;
    cpu.registers.d[5] = 0x8888_9999;
    cpu.registers.set_ccr(X | Z);
    let code = [
        unpk_reg(0, 5),
        0xf0f0,
        unpk_reg(1, 6),
        0xf0f1,
        pack_reg(2, 7),
        0xffff,
    ];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[5], 0x8888_f5f9);
    assert_eq!(cpu.registers.d[6], 0x0000_0000);
    assert_eq!(cpu.registers.d[7], 0x0000_0023);
    assert_eq!(cpu.registers.sr, 0x2700 | X | Z);
}

#[test]
fn pack_and_unpk_memory_split_across_ports_and_alignments() {
    for port in [Port::Byte, Port::Word, Port::Long] {
        for align in 0..4_u32 {
            let src_end = 0x202 + align;
            let mid_end = 0x301 + align;
            let dst_end = 0x402 + align;
            let mut cpu = Cpu::new(0x1000);
            let mut memory = Memory::new();
            cpu.registers.a[0] = src_end;
            cpu.registers.a[1] = mid_end;
            cpu.registers.a[2] = dst_end;
            cpu.registers.set_ccr(X | N | Z | V | C);
            memory.write_word(src_end - 2, 0x3539);
            // PACK -(A0),-(A1),#$CFC7 -> 0x3539 + 0xCFC7 = 0x0500 -> writes 0x50 to mid_end - 1.
            // UNPK -(A3),-(A2),#$3030 -> reads 0x50 from mid_end - 1 and writes 0x3530 to dst_end - 2.
            cpu.registers.a[3] = mid_end;
            let code = [pack_mem(0, 1), 0xcfc7, unpk_mem(3, 2), 0x3030];
            let cycles = program(&mut cpu, &mut memory, &code, port);
            let mut expected = split_cycles(src_end - 2, 2, false, port, DATA);
            expected.push((mid_end - 1, true, 1, DATA));
            expected.push((mid_end - 1, false, 1, DATA));
            expected.extend(split_cycles(dst_end - 2, 2, true, port, DATA));
            assert_eq!(cycles, expected, "port={port:?} align={align}");
            assert_eq!(cpu.registers.a[0], src_end - 2);
            assert_eq!(cpu.registers.a[1], mid_end - 1);
            assert_eq!(cpu.registers.a[3], mid_end - 1);
            assert_eq!(cpu.registers.a[2], dst_end - 2);
            assert_eq!(memory.bytes[usize::try_from(mid_end - 1).unwrap()], 0x50);
            assert_eq!(memory.read_word(dst_end - 2), 0x3530);
            assert_eq!(cpu.registers.sr & 31, X | N | Z | V | C);
        }
    }
}

#[test]
fn pack_and_unpk_memory_aliasing_and_a7_alignment() {
    // Self-aliased non-A7: PACK -(A0),-(A0),#0 reads word at $202, writes byte at $201.
    // UNPK -(A1),-(A1),#$3030 reads byte at $303, writes word at $301.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x204;
    cpu.registers.a[1] = 0x304;
    cpu.registers.set_ccr(Z | C);
    memory.write_word(0x202, 0x3738);
    memory.bytes[0x303] = 0x42;
    let code = [pack_mem(0, 0), 0x0000, unpk_mem(1, 1), 0x3030];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
    assert_eq!(
        cycles,
        [
            (0x202, false, 2, DATA),
            (0x201, true, 1, DATA),
            (0x303, false, 1, DATA),
            (0x301, true, 1, DATA),
            (0x302, true, 1, DATA),
        ]
    );
    assert_eq!((cpu.registers.a[0], cpu.registers.a[1]), (0x201, 0x301));
    assert_eq!(memory.bytes[0x201], 0x78);
    assert_eq!(memory.read_word(0x301), 0x3432);
    assert_eq!(cpu.registers.sr & 31, Z | C);

    // Self-aliased A7 and mixed A7/A0 in user mode: byte pre-decrement on A7 always steps by 2.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x210;
    cpu.registers.set_sr(X | N);
    cpu.registers.a[0] = 0x304;
    memory.write_word(0x20e, 0x3132);
    memory.bytes[0x20a] = 0x89;
    memory.write_word(0x302, 0x3637);
    let code = [
        pack_mem(7, 7),
        0x0000, // reads word at $20E, writes byte at $20C (A7=$20C)
        unpk_mem(7, 7),
        0x3030, // reads byte at $20A, writes word at $208 (A7=$208)
        pack_mem(0, 7),
        0x0000, // reads word at $302 (A0=$302), writes byte at $206 (A7=$206)
        unpk_mem(7, 0),
        0x3030, // reads byte at $204 (A7=$204), writes word at $300 (A0=$300)
    ];
    memory.bytes[0x204] = 0x23;
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x20e, false, 2, FC_USER_DATA),
            (0x20c, true, 1, FC_USER_DATA),
            (0x20a, false, 1, FC_USER_DATA),
            (0x208, true, 2, FC_USER_DATA),
            (0x302, false, 2, FC_USER_DATA),
            (0x206, true, 1, FC_USER_DATA),
            (0x204, false, 1, FC_USER_DATA),
            (0x300, true, 2, FC_USER_DATA),
        ]
    );
    assert_eq!((cpu.registers.a[7], cpu.registers.a[0]), (0x204, 0x300));
    assert_eq!(memory.bytes[0x20c], 0x12);
    assert_eq!(memory.read_word(0x208), 0x3839);
    assert_eq!(memory.bytes[0x206], 0x67);
    assert_eq!(memory.read_word(0x300), 0x3233);
    assert_eq!(cpu.registers.sr, X | N);
}

#[test]
fn trace_observes_decimal_instructions_after_last_write() {
    // ABCD -(A0),-(A1) finishes both reads and the final write before stacking format $2 trace.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x201;
    cpu.registers.a[1] = 0x301;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1 | Z);
    memory.bytes[0x200] = 0x45;
    memory.bytes[0x300] = 0x55;
    memory.write_long(36, 0x2000);
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[abcd_mem(0, 1)],
        Port::Word,
        Some(0x2000),
        None,
    );
    assert_eq!(
        cycles[..3],
        [
            (0x200, false, 1, DATA),
            (0x300, false, 1, DATA),
            (0x300, true, 1, DATA),
        ]
    );
    assert_eq!(memory.bytes[0x300], 0x00);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X | Z | C);
    assert_eq!(memory.read_long(0x7f6), 0x1002);
    assert_eq!(memory.read_word(0x7fa), 0x2024);
    assert_eq!(memory.read_long(0x7fc), 0x1000);

    // UNPK -(A0),-(A1),#$3030 on a byte port finishes its byte read and split word write before trace.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x201;
    cpu.registers.a[1] = 0x302;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1 | V | C);
    memory.bytes[0x200] = 0x79;
    memory.write_long(36, 0x2000);
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[unpk_mem(0, 1), 0x3030],
        Port::Byte,
        Some(0x2000),
        None,
    );
    assert_eq!(
        cycles[..3],
        [
            (0x200, false, 1, DATA),
            (0x300, true, 1, DATA),
            (0x301, true, 1, DATA),
        ]
    );
    assert_eq!(memory.read_word(0x300), 0x3739);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | V | C);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_word(0x7fa), 0x2024);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}
