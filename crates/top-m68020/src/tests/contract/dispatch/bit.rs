// SPDX-License-Identifier: MPL-2.0
//! Single-bit and bit-field instructions through the instruction pipe, with
//! delayed grants and save/restore at every clock in the shared dispatch
//! harness.

use super::{C, Cpu, DATA, FC_USER_DATA, Memory, N, PROGRAM, Port, V, Vec, X, Z, program, run_to};
use crate::bus::FC_USER_PROGRAM;
use crate::state::{SR_S, SR_T1};

const fn bf_word(reg: u16, off_reg: bool, off: u16, wid_reg: bool, wid: u16) -> u16 {
    ((reg & 7) << 12)
        | if off_reg {
            0x0800 | ((off & 7) << 6)
        } else {
            (off & 0x1f) << 6
        }
        | if wid_reg {
            0x0020 | (wid & 7)
        } else {
            wid & 0x1f
        }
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
fn single_bit_register_forms_wrap_modulo_32_and_update_only_z() {
    for preserved in [0, X | N | V | C] {
        // Dynamic BTST, BCLR, BSET, BCHG on D2 using bit numbers >= 32 and u32::MAX.
        let mut cpu = Cpu::new(0x1002);
        cpu.registers.d[1] = 35; // 35 mod 32 = 3
        cpu.registers.d[2] = 0x0000_0008;
        cpu.registers.d[4] = u32::MAX; // mod 32 = 31
        cpu.registers.set_ccr(preserved | Z);
        let code = [
            0x0302, // BTST D1,D2 (bit 3 is 1 -> Z=0)
            0x0382, // BCLR D1,D2 (bit 3 was 1 -> Z=0, D2=0)
            0x09c2, // BSET D4,D2 (bit 31 was 0 -> Z=1, D2=$80000000)
            0x0942, // BCHG D4,D2 (bit 31 was 1 -> Z=0, D2=0)
        ];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[2], 0);
        assert_eq!(cpu.registers.sr, 0x2700 | preserved);

        // Static forms ignore upper byte of extension word (U-4965) and wrap mod 32.
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = 0;
        cpu.registers.set_ccr(preserved);
        let code = [
            0x08c2, 0xff23, // BSET #$23,D2 (bit 3 was 0 -> Z=1, D2=8)
            0x0842, 0xaa20, // BCHG #$20,D2 (bit 0 was 0 -> Z=1, D2=9)
            0x0882, 0xff03, // BCLR #$03,D2 (bit 3 was 1 -> Z=0, D2=1)
            0x0802, 0x0000, // BTST #0,D2   (bit 0 is 1 -> Z=0, D2=1)
        ];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
        assert_eq!(cpu.registers.d[2], 1);
        assert_eq!(cpu.registers.sr, 0x2700 | preserved);
    }

    // Aliased dynamic forms sample the bit number from Dn before modifying Dn.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 3;
    cpu.registers.set_ccr(X | N | V | C);
    let code = [
        0x05c2, // BSET D2,D2 (bit 3 was 0 -> D2=$00B, Z=1)
        0x0542, // BCHG D2,D2 (bit 11 was 0 -> D2=$80B, Z=1)
        0x0582, // BCLR D2,D2 ($80B mod 32 = 11 was 1 -> D2=$00B, Z=0)
        0x0502, // BTST D2,D2 (bit 11 is 0 -> D2=$00B, Z=1)
    ];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Byte).is_empty());
    assert_eq!(cpu.registers.d[2], 0x0000_000b);
    assert_eq!(cpu.registers.sr & 31, X | N | Z | V | C);
}

#[test]
fn single_bit_memory_immediate_and_pc_relative_forms_follow_byte_rules() {
    // Dynamic BTST Dn,#imm uses low byte mod 8 and issues zero data cycles.
    for (imm_word, expected_z) in [(0xaa80_u16, 0_u16), (0xff7f, Z)] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[1] = 15; // 15 mod 8 = 7
        cpu.registers.set_ccr(X | N | V | C | (Z ^ expected_z));
        assert!(
            program(
                &mut cpu,
                &mut Memory::new(),
                &[0x033c, imm_word],
                Port::Word
            )
            .is_empty()
        );
        assert_eq!(cpu.registers.sr & 31, X | N | V | C | expected_z);
    }

    // Dynamic BTST on PC-relative in supervisor mode reads PROGRAM; static BTST in user mode reads FC_USER_PROGRAM.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_ccr(X | N | Z | V | C);
    cpu.registers.d[1] = 15; // mod 8 = 7
    memory.bytes[0x1022] = 0x80; // target of dynamic BTST (32,PC), ext at $1002
    let cycles = program(&mut cpu, &mut memory, &[0x033a, 32], Port::Long);
    assert_eq!(cycles, [(0x1022, false, 1, PROGRAM)]);
    assert_eq!(cpu.registers.sr & 31, X | N | V | C);

    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_sr(X | N | V | C); // User mode -> FC_USER_PROGRAM
    memory.bytes[0x1024] = 0x7f; // target of static BTST (32,PC), ext at $1004
    let cycles = program(&mut cpu, &mut memory, &[0x083a, 0xff0f, 32], Port::Long);
    assert_eq!(cycles, [(0x1024, false, 1, FC_USER_PROGRAM)]);
    assert_eq!(cpu.registers.sr, X | N | Z | V | C);

    // Stepping modes: A0 steps by 1, A7 (USP) steps by 2; full memory-indirect works across cuts.
    let mut cpu = Cpu::new(0x1002);
    let mut memory = Memory::new();
    cpu.registers.usp = 0x202;
    cpu.registers.set_sr(X | V | C);
    cpu.registers.a[0] = 0x300;
    cpu.registers.a[1] = 0x220;
    cpu.registers.d[1] = 9; // mod 8 = 1
    memory.bytes[0x300] = 0x00;
    memory.bytes[0x200] = 0x00;
    memory.write_long(0x230, 0x340);
    memory.bytes[0x343] = 0x80;
    let code = [
        0x08d8, 9,      // BSET #9,(A0)+ -> bit 1 set, A0=$301
        0x0360, // BCHG D1,-(A0) -> bit 1 cleared, A0=$300
        0x08e7, 8, // BSET #8,-(A7) -> USP=$200, bit 0 set
        0x089f, 8, // BCLR #8,(A7)+ -> USP=$202, bit 0 cleared
        0x08b1, 7, 0x0173, 0, 16, 0, 3, // BCLR #7,([16.L,A1],3.L) -> $343 cleared
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Byte);
    assert_eq!(
        cycles,
        [
            (0x300, false, 1, FC_USER_DATA),
            (0x300, true, 1, FC_USER_DATA),
            (0x300, false, 1, FC_USER_DATA),
            (0x300, true, 1, FC_USER_DATA),
            (0x200, false, 1, FC_USER_DATA),
            (0x200, true, 1, FC_USER_DATA),
            (0x200, false, 1, FC_USER_DATA),
            (0x200, true, 1, FC_USER_DATA),
            (0x230, false, 1, FC_USER_DATA),
            (0x231, false, 1, FC_USER_DATA),
            (0x232, false, 1, FC_USER_DATA),
            (0x233, false, 1, FC_USER_DATA),
            (0x343, false, 1, FC_USER_DATA),
            (0x343, true, 1, FC_USER_DATA),
        ]
    );
    assert_eq!(cpu.registers.a[0], 0x300);
    assert_eq!(cpu.registers.a[7], 0x202);
    assert_eq!(memory.bytes[0x300], 0);
    assert_eq!(memory.bytes[0x200], 0);
    assert_eq!(memory.bytes[0x343], 0);
    assert_eq!(cpu.registers.sr, X | V | C);
}

#[test]
fn bitfield_register_all_eight_ops_cover_wrap_flags_and_bfffo_zero() {
    let cases: [(u16, u16, u32, u32, u32, u32, u16); 8] = [
        // (opcode, ext, d2_in, d4_in, d2_out, d3_out, flags)
        // BFEXTU D2{28:8},D3 -> 0xaf with N=1 even though bit 31 of D3 is 0
        (
            0xe9c2,
            bf_word(3, false, 28, false, 8),
            0xf000_000a,
            0,
            0xf000_000a,
            0x0000_00af,
            N,
        ),
        // BFEXTS D2{28:8},D3 -> sign-extended 0xffffffaf, N=1
        (
            0xebc2,
            bf_word(3, false, 28, false, 8),
            0xf000_000a,
            0,
            0xf000_000a,
            0xffff_ffaf,
            N,
        ),
        // BFTST D2{28:8} -> leaves D2 intact, N=1
        (
            0xe8c2,
            bf_word(0, false, 28, false, 8),
            0xf000_000a,
            0,
            0xf000_000a,
            0,
            N,
        ),
        // BFCHG D2{28:8} -> tests old 0xaf (N=1), flips to 0x50 -> D2 = 0x0000_0005
        (
            0xeac2,
            bf_word(0, false, 28, false, 8),
            0xf000_000a,
            0,
            0x0000_0005,
            0,
            N,
        ),
        // BFCLR D2{28:8} -> tests old 0x50 (N=0,Z=0), clears -> D2 = 0
        (
            0xecc2,
            bf_word(0, false, 28, false, 8),
            0x0000_0005,
            0,
            0,
            0,
            0,
        ),
        // BFSET D2{28:8} -> tests old 0 (Z=1), sets -> D2 = 0xf000_000f
        (
            0xeec2,
            bf_word(0, false, 28, false, 8),
            0,
            0,
            0xf000_000f,
            0,
            Z,
        ),
        // BFINS D4,D2{28:8} with D4 = 0xffff_ff00 -> inserted 8 bits are 0 -> Z=1
        (
            0xefc2,
            bf_word(4, false, 28, false, 8),
            0xf000_000f,
            0xffff_ff00,
            0,
            0,
            Z,
        ),
        // BFINS D4,D2{28:8} with D4 = 0x0000_0081 -> inserted 8 bits have MSB=1 -> N=1
        (
            0xefc2,
            bf_word(4, false, 28, false, 8),
            0,
            0x0000_0081,
            0x1000_0008,
            0,
            N,
        ),
    ];
    for extend in [0, X] {
        for (op, ext, d2_in, d4_in, d2_out, d3_out, flags) in cases {
            let mut cpu = Cpu::new(0x1000);
            cpu.registers.d[2] = d2_in;
            cpu.registers.d[4] = d4_in;
            cpu.registers.set_ccr(extend | N | Z | V | C);
            assert!(program(&mut cpu, &mut Memory::new(), &[op, ext], Port::Long).is_empty());
            assert_eq!(cpu.registers.d[2], d2_out, "{op:#06x}");
            assert_eq!(cpu.registers.d[3], d3_out, "{op:#06x}");
            assert_eq!(cpu.registers.sr, 0x2700 | extend | flags, "{op:#06x}");
        }
    }

    // BFFFO on Dn: all-zero scan returns offset + width; unmasked 32-bit register offsets
    // (negative and wrapping u32::MAX) and width register 0 / 0xffff_ffe0 -> 32.
    for (value, offset, width_reg, expected, flags) in [
        (0x1000_0008_u32, 4_u32, 24_u32, 28_u32, Z),
        (0x1000_0008, 0xffff_fffc, 8, 0xffff_fffc, N),
        (0x0000_0001, 0xffff_fff0, 0xffff_ffe0, 0xffff_ffff, 0),
        (0, 0xffff_fff0, 0, 0x0000_0010, Z),
        (0x8000_0000, 0xffff_ffff, 1, 0, Z),
        (0x0000_0001, 0xffff_ffff, 1, 0xffff_ffff, N),
    ] {
        let mut cpu = Cpu::new(0x1000);
        cpu.registers.d[2] = value;
        cpu.registers.d[5] = offset;
        cpu.registers.d[6] = width_reg;
        cpu.registers.set_ccr(X | V | C);
        // BFFFO D2{D5:D6},D3
        let code = [0xedc2, bf_word(3, true, 5, true, 6)];
        assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Word).is_empty());
        assert_eq!(cpu.registers.d[3], expected);
        assert_eq!(cpu.registers.sr, 0x2700 | X | flags);
    }
}

#[test]
fn bitfield_register_aliasing_and_reserved_bits_behave_consistently() {
    // BFINS D2,D2{D2:D2}: D2 = 10 -> offset 10, width 10, insert 10 (0b00_0000_1010) at bits 10..19.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 10;
    let code = [0xefc2, bf_word(2, true, 2, true, 2)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0x0000_a00a);
    assert_eq!(cpu.registers.sr & 31, 0);

    // BFEXTU D2{D2:D2},D2, BFEXTS D2{D2:D2},D2, BFFFO D2{D2:D2},D2.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0x8000_0004; // offset 4 (bits 4..7 = 0), width 4 -> zero
    let code = [0xe9c2, bf_word(2, true, 2, true, 2)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0);
    assert_eq!(cpu.registers.sr & 31, Z);

    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0x0800_0004; // offset 4 (bits 4..7 = 0b1000), width 4 -> -8
    let code = [0xebc2, bf_word(2, true, 2, true, 2)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0xffff_fff8);
    assert_eq!(cpu.registers.sr & 31, N);

    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[2] = 0x0400_0004; // offset 4 (bits 4..7 = 0b0100), width 4 -> 0x0400_0004 + 1
    let code = [0xedc2, bf_word(2, true, 2, true, 2)];
    assert!(program(&mut cpu, &mut Memory::new(), &code, Port::Long).is_empty());
    assert_eq!(cpu.registers.d[2], 0x0400_0005);
    assert_eq!(cpu.registers.sr & 31, 0);

    // Reserved bits in bit-field second word are ignored (U-4965):
    // BFTST D2{D1:D0} with bit 15, bits 14..12 (D7), bits 10..9, and bits 4..3 all set = 0xfe78.
    let mut cpu = Cpu::new(0x1000);
    cpu.registers.d[0] = 4;
    cpu.registers.d[1] = 28;
    cpu.registers.d[2] = 0x0000_0008;
    cpu.registers.d[7] = 0xdead_beef;
    assert!(program(&mut cpu, &mut Memory::new(), &[0xe8c2, 0xfe78], Port::Long).is_empty());
    assert_eq!(cpu.registers.d[7], 0xdead_beef);
    assert_eq!(cpu.registers.sr & 31, N);
}

#[test]
fn bitfield_memory_spans_one_to_five_bytes_across_ports_and_alignments() {
    let cases: [(u16, u16, u32); 5] = [
        (0, 5, 1),  // 1-byte span
        (5, 6, 2),  // 2-byte span
        (3, 18, 3), // 3-byte SIZ transfer
        (2, 28, 4), // 4-byte transfer
        (5, 0, 5),  // 5-byte span (width 32: 4-byte transfer + 1-byte transfer)
    ];
    for port in [Port::Byte, Port::Word, Port::Long] {
        for align in 0..4_u32 {
            let base = 0x300 + align;
            for (start_bit, enc_width, span) in cases {
                let width = if enc_width == 0 { 32 } else { enc_width };
                let mask = u32::MAX >> (32 - width);
                let inserted = 0xa53c_96f1_u32 & mask;
                let mut cpu = Cpu::new(0x1000);
                let mut memory = Memory::new();
                cpu.registers.a[0] = base;
                cpu.registers.d[1] = 0xa53c_96f1;
                cpu.registers.set_ccr(X | V | C);
                let before = [0x5a_u8, 0x11, 0x22, 0x33, 0x44, 0x55, 0xc3];
                let start_idx = base as usize;
                memory.bytes[start_idx - 1..start_idx + 6].copy_from_slice(&before);

                // BFINS D1,(A0){start_bit:enc_width}, BFEXTU (A0){start_bit:enc_width},D2
                let ins_word = bf_word(1, false, start_bit, false, enc_width);
                let ext_word = bf_word(2, false, start_bit, false, enc_width);
                let code = [0xefd0, ins_word, 0xe9d0, ext_word];
                let cycles = program(&mut cpu, &mut memory, &code, port);

                let mut expected = Vec::new();
                for write in [false, true, false] {
                    if span == 5 {
                        expected.extend(split_cycles(base, 4, write, port, DATA));
                        expected.push((base + 4, write, 1, DATA));
                    } else {
                        expected.extend(split_cycles(base, span, write, port, DATA));
                    }
                }
                assert_eq!(cycles, expected, "port={port:?} align={align} span={span}");
                assert_eq!(cpu.registers.d[2], inserted);
                assert_eq!(memory.bytes[start_idx - 1], 0x5a);
                assert_eq!(
                    memory.bytes[start_idx + span as usize],
                    before[1 + span as usize]
                );
                let expected_n = if inserted & (1 << (width - 1)) != 0 {
                    N
                } else {
                    0
                };
                assert_eq!(cpu.registers.sr & 31, X | expected_n);
            }
        }
    }
}

#[test]
fn bitfield_memory_signed_offsets_extremes_and_bfffo_five_byte_scan() {
    // Extreme signed 32-bit offsets: i32::MIN (-2^31) and i32::MAX (+2^31-1).
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    // base $1000_0300 + (-268_435_456) = $0000_0300, start_bit = 0.
    cpu.registers.a[0] = 0x1000_0300;
    cpu.registers.d[1] = 0x8000_0000;
    cpu.registers.d[2] = 0; // width 32
    memory.write_long(0x300, 0x8123_4567);
    // BFEXTU (A0){D1:D2},D3
    let code = [0xe9d0, bf_word(3, true, 1, true, 2)];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(cycles, [(0x300, false, 4, DATA)]);
    assert_eq!(cpu.registers.d[3], 0x8123_4567);
    assert_eq!(cpu.registers.sr & 31, N);

    // base $f000_0301 + (+268_435_455) = $0000_0300 (wraps u32), start_bit = 7, width 32 -> 5 bytes.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0xf000_0301;
    cpu.registers.d[1] = 0x7fff_ffff;
    cpu.registers.d[2] = 32; // mod 32 = 0 -> width 32
    memory.bytes[0x300..0x305].copy_from_slice(&[0xfe, 0x12, 0x34, 0x56, 0x79]);
    // Bits: byte 0 bit 0 = 0, bytes 1..3 = 0x123456, byte 4 bits 7..1 = 0x78 >> 1 = 0x3c -> 0x091a_2b3c.
    let code = [0xe9d0, bf_word(3, true, 1, true, 2)];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(cycles, [(0x300, false, 4, DATA), (0x304, false, 1, DATA)]);
    assert_eq!(cpu.registers.d[3], 0x091a_2b3c);
    assert_eq!(cpu.registers.sr & 31, 0);

    // Five-byte BFFFO with negative offset -9 (disp = -2, start_bit = 7) and width 32:
    // byte 4 bit 0 (0x01) is outside the field; byte 4 bit 1 (0x02) is step 31.
    for (last_byte, expected, flags) in [(0x01_u8, 23_u32, Z), (0x03, 22, 0)] {
        let mut cpu = Cpu::new(0x1000);
        let mut memory = Memory::new();
        cpu.registers.a[0] = 0x302;
        cpu.registers.d[1] = u32::from_be_bytes((-9_i32).to_be_bytes());
        cpu.registers.d[2] = 0; // width 32
        cpu.registers.set_ccr(X | V | C);
        memory.bytes[0x300..0x305].copy_from_slice(&[0xfe, 0x00, 0x00, 0x00, last_byte]);
        // BFFFO (A0){D1:D2},D3
        let code = [0xedd0, bf_word(3, true, 1, true, 2)];
        let cycles = program(&mut cpu, &mut memory, &code, Port::Word);
        assert_eq!(
            cycles,
            [
                (0x300, false, 2, DATA),
                (0x302, false, 2, DATA),
                (0x304, false, 1, DATA),
            ]
        );
        assert_eq!(cpu.registers.d[3], expected);
        assert_eq!(cpu.registers.sr & 31, X | flags);
    }
}

#[test]
fn bitfield_user_mode_pc_relative_five_byte_read_and_write_modifiers() {
    // User-mode PC-relative 5-byte BFFFO reads FC_USER_PROGRAM, then user-mode 5-byte BFCHG
    // reads and writes FC_USER_DATA while preserving edge bits outside the field.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.set_sr(X | V | C); // User mode
    cpu.registers.a[0] = 0x300;
    cpu.registers.d[1] = 1; // start_bit = 1
    cpu.registers.d[2] = 0; // width = 32 -> 5 bytes
    // Target of (32,PC): displacement word at $1004 -> EA = $1024; offset +1 -> bytes $1024..$1029.
    memory.bytes[0x1024..0x1029].copy_from_slice(&[0x80, 0x00, 0x00, 0x00, 0x80]);
    memory.bytes[0x300..0x305].copy_from_slice(&[0x80, 0x00, 0x00, 0x00, 0x7f]);
    let code = [
        0xedfa,
        bf_word(3, true, 1, true, 2),
        32, // BFFFO (32,PC){D1:D2},D3 -> bit 31 (step 31) is in byte $1028 bit 7 -> 1 + 31 = 32
        0xead0,
        bf_word(0, true, 1, true, 2), // BFCHG (A0){D1:D2} -> old field = 0 (Z=1), flips middle 32 bits
    ];
    let cycles = program(&mut cpu, &mut memory, &code, Port::Long);
    assert_eq!(
        cycles,
        [
            (0x1024, false, 4, FC_USER_PROGRAM),
            (0x1028, false, 1, FC_USER_PROGRAM),
            (0x300, false, 4, FC_USER_DATA),
            (0x304, false, 1, FC_USER_DATA),
            (0x300, true, 4, FC_USER_DATA),
            (0x304, true, 1, FC_USER_DATA),
        ]
    );
    assert_eq!(cpu.registers.d[3], 32);
    assert_eq!(&memory.bytes[0x300..0x305], &[0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(cpu.registers.sr, X | Z);
}

#[test]
fn trace_observes_single_bit_and_five_byte_bitfield_after_last_write() {
    // BSET #3,(A0) with T1 enabled completes its byte write before stacking trace frame.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x300;
    cpu.registers.a[7] = 0x800;
    cpu.registers.set_sr(SR_S | SR_T1 | X);
    memory.bytes[0x300] = 0x00;
    memory.write_long(36, 0x2000);
    let cycles = run_to(
        &mut cpu,
        &mut memory,
        &[0x08d0, 3],
        Port::Word,
        Some(0x2000),
        None,
    );
    assert_eq!(
        cycles[..2],
        [(0x300, false, 1, DATA), (0x300, true, 1, DATA)]
    );
    assert_eq!(memory.bytes[0x300], 0x08);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X | Z);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_word(0x7fa), 0x2024);
    assert_eq!(memory.read_long(0x7fc), 0x1000);

    // 5-byte BFINS D3,(A0){D1:D2} on a byte port finishes all 5 reads and 5 writes before trace.
    let mut cpu = Cpu::new(0x1000);
    let mut memory = Memory::new();
    cpu.registers.a[0] = 0x300;
    cpu.registers.a[7] = 0x800;
    cpu.registers.d[1] = 1;
    cpu.registers.d[2] = 0; // width 32
    cpu.registers.d[3] = 0x8000_0001;
    cpu.registers.set_sr(SR_S | SR_T1 | X | V | C);
    memory.bytes[0x300..0x305].copy_from_slice(&[0x80, 0x00, 0x00, 0x00, 0x01]);
    memory.write_long(36, 0x2000);
    let code = [0xefd0, bf_word(3, true, 1, true, 2)];
    let cycles = run_to(&mut cpu, &mut memory, &code, Port::Byte, Some(0x2000), None);
    let mut expected_prefix = Vec::new();
    for write in [false, true] {
        for addr in 0x300..0x305 {
            expected_prefix.push((addr, write, 1, DATA));
        }
    }
    assert_eq!(cycles[..10], expected_prefix);
    assert_eq!(&memory.bytes[0x300..0x305], &[0xc0, 0x00, 0x00, 0x00, 0x81]);
    assert_eq!(memory.read_word(0x7f4), SR_S | SR_T1 | X | N);
    assert_eq!(memory.read_long(0x7f6), 0x1004);
    assert_eq!(memory.read_word(0x7fa), 0x2024);
    assert_eq!(memory.read_long(0x7fc), 0x1000);
}
