// SPDX-License-Identifier: MPL-2.0
//! Authored V33 test programs. Expectations follow docs/specs/m92-v33.md.
use super::*;
use alloc::{vec, vec::Vec};

struct Memory {
    bytes: Vec<u8>,
    ports: Vec<u8>,
}

impl Memory {
    fn new() -> Self {
        Self {
            bytes: vec![0; 1 << 20],
            ports: vec![0; 1 << 16],
        }
    }

    fn put(&mut self, addr: usize, data: &[u8]) {
        self.bytes[addr..addr + data.len()].copy_from_slice(data);
    }
}

impl Bus for Memory {
    fn read(&mut self, addr: u32) -> u8 {
        self.bytes[addr as usize]
    }
    fn write(&mut self, addr: u32, value: u8) {
        self.bytes[addr as usize] = value;
    }
    fn input(&mut self, port: u16) -> u8 {
        self.ports[usize::from(port)]
    }
    fn output(&mut self, port: u16, value: u8) {
        self.ports[usize::from(port)] = value;
    }
}

fn fixture(code: &[u8]) -> (Cpu, Memory) {
    let mut m = Memory::new();
    m.put(0xffff0, &[0xea, 0x00, 0x04, 0, 0]);
    m.put(0x400, code);
    let mut cpu = Cpu::new();
    assert_eq!(cpu.pc(), 0xffff0);
    assert_eq!(cpu.flags, 0xf002);
    cpu.step(&mut m).unwrap();
    assert_eq!(cpu.pc(), 0x400);
    (cpu, m)
}

fn run(cpu: &mut Cpu, m: &mut Memory) {
    for _ in 0..100 {
        assert!(cpu.step(m).unwrap() > 0);
        if cpu.halted {
            return;
        }
    }
    panic!("did not reach HLT at {:05x}", cpu.pc());
}

#[test]
fn alu_exhaustive_byte_carry_and_overflow() {
    let mut cpu = Cpu::new();
    for lhs in 0_u8..=255 {
        for rhs in 0_u8..=255 {
            for carry in [0_u16, 1] {
                for sub in [false, true] {
                    let a = i32::from(lhs);
                    let b = i32::from(rhs);
                    let signed_a = i32::from(i8::from_le_bytes([lhs]));
                    let signed_b = i32::from(i8::from_le_bytes([rhs]));
                    let factor = if sub { -1 } else { 1 };
                    let calc = |x: i32, y: i32| x + factor * (y + i32::from(carry));
                    cpu.flags = FIXED | carry;
                    let result = cpu.alu(
                        if sub { 3 } else { 2 },
                        u16::from(lhs),
                        u16::from(rhs),
                        false,
                    );
                    assert_eq!(result, u16::from(calc(a, b).to_le_bytes()[0]));
                    assert_eq!(cpu.flags & CF != 0, !(0..=255).contains(&calc(a, b)));
                    assert_eq!(
                        cpu.flags & OF != 0,
                        !(-128..=127).contains(&calc(signed_a, signed_b))
                    );
                    assert_eq!(
                        cpu.flags & AF != 0,
                        !(0..=15).contains(&calc(a & 15, b & 15))
                    );
                    assert_eq!(cpu.flags & PF != 0, result.count_ones() & 1 == 0);
                }
            }
        }
    }
}

#[test]
fn segmented_offsets_default_to_stack_for_bp_and_wrap_at_twenty_bits() {
    let (mut cpu, mut mem) = fixture(&[
        0xbd, 0x12, 0, // BP = 12h
        0x8b, 0x46, 0xfe, // AX = [SS:BP-2]
        0x3e, 0x8b, 0x5e, 0xfe, // BX = [DS:BP-2]
        0x8d, 0x4e, 0xec, // CX = BP-20
        0x26, 0xa3, 0x0f, 0, // ES:[0F] = AX
        0xf4,
    ]);
    cpu.seg[SS] = 0x100;
    cpu.seg[DS] = 0x200;
    cpu.seg[ES] = 0xffff;
    mem.put(0x1010, &[0x34, 0x12]);
    mem.put(0x2010, &[0xef, 0xcd]);
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs[AX], 0x1234);
    assert_eq!(cpu.regs[BX], 0xcdef);
    assert_eq!(cpu.regs[CX], 0xfffe);
    assert_eq!((mem.bytes[0xfffff], mem.bytes[0]), (0x34, 0x12));
}

#[test]
fn rep_movsw_resumes_after_irq_with_prefix_and_correct_count() {
    let (mut cpu, mut mem) = fixture(&[0xfb, 0x90, 0x2e, 0xf3, 0xa5, 0xf4]);
    cpu.seg[DS] = 0x500;
    cpu.regs[CX] = 3;
    cpu.regs[SI] = 0x600;
    cpu.regs[DI] = 0x700;
    cpu.regs[SP] = 0x1000;
    mem.put(0x600, &[1, 2, 3, 4, 5, 6]);
    mem.put(0x80, &[0x00, 0x08, 0, 0]);
    mem.put(0x800, &[0x43, 0xcf]); // INC BX, IRET
    cpu.step(&mut mem).unwrap();
    assert!(!cpu.interrupt(&mut mem, 0x20));
    cpu.step(&mut mem).unwrap();
    cpu.step(&mut mem).unwrap();
    assert_eq!(cpu.regs[CX], 2);
    assert!(cpu.interrupt(&mut mem, 0x20));
    assert_eq!(read(&mut mem, 0xffa, true), 0x402);
    assert_eq!(read(&mut mem, 0xffe, true), FIXED | IF);
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs[BX], 1);
    assert_eq!(cpu.regs[CX], 0);
    assert_eq!(cpu.regs[SP], 0x1000);
    assert_eq!(&mem.bytes[0x700..0x706], &[1, 2, 3, 4, 5, 6]);
    assert!(cpu.interrupt(&mut mem, 0x20));
    assert!(!cpu.halted);
}

#[test]
fn rep_scan_stops_on_match_and_zero_count_skips_writes() {
    let (mut cpu, mut mem) = fixture(&[0xfd, 0xf2, 0xae, 0x89, 0xcb, 0x31, 0xc9, 0xf3, 0xaa, 0xf4]);
    cpu.regs[AX] = 2;
    cpu.regs[CX] = 5;
    cpu.regs[DI] = 0x904;
    mem.put(0x900, &[1, 2, 3, 4, 5]);
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs[BX], 1);
    assert_eq!(cpu.regs[DI], 0x900);
    assert_eq!(mem.bytes[0x900], 1);
}

#[test]
fn stack_image_restores_all_eight_words_and_call_returns() {
    let (mut cpu, mut mem) = fixture(&[
        0x60, // PUSH R
        0xbd, 0xf0, 0x1f, // BP = 1ff0h
        0xc7, 0x46, 0x06, 0x34, 0x12, // replace saved SP
        0x61, 0xe8, 1, 0, 0xf4, // POP R, CALL, HLT
        0xc8, 0x08, 0, 0, 0x40, 0xc9, 0xc3, // ENTER, INC AX, LEAVE, RET
    ]);
    cpu.regs = [7, 8, 9, 10, 0x2000, 11, 12, 13];
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs, [8, 8, 9, 10, 0x1234, 11, 12, 13]);
}

#[test]
fn division_overflow_traps_and_negative_limit_is_valid() {
    let (mut cpu, mut mem) = fixture(&[0xf7, 0xfb, 0xf4]);
    cpu.regs[DX] = 0xffff;
    cpu.regs[AX] = 0x8000;
    cpu.regs[BX] = 1;
    run(&mut cpu, &mut mem);
    assert_eq!((cpu.regs[DX], cpu.regs[AX]), (0, 0x8000));
    let (mut cpu, mut mem) = fixture(&[0xf7, 0xfb]);
    mem.put(0, &[0x00, 0x06, 0, 0]);
    mem.put(0x600, &[0xf4]);
    cpu.regs[AX] = 0;
    cpu.regs[DX] = 0x8000;
    cpu.regs[BX] = 0xffff;
    run(&mut cpu, &mut mem);
    assert_eq!(read(&mut mem, 0xfffa, true), 0x400);
    assert_eq!((cpu.regs[DX], cpu.regs[AX]), (0x8000, 0));
}

#[test]
fn nec_bit_operations_and_nibble_round_trip() {
    let (mut cpu, mut mem) = fixture(&[
        0xb0, 0x8b, 0xb3, 0x46, 0x0f, 0x28, 0xc3, 0x89, 0xda, 0x0f, 0x2a, 0xc3, 0x0f, 0x1d, 0xc3,
        0x1f, 0x0f, 0x1a, 0xc3, 1, 0x0f, 0x1e, 0xc3, 0, 0x0f, 0x11, 0xc3, 0xf4,
    ]);
    cpu.regs[CX] = 15;
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs[AX], 0x8b);
    assert_eq!(cpu.regs[BX], 0x8045);
    assert_eq!(cpu.regs[DX], 0x6b);
    assert_eq!(cpu.flags & (ZF | CF | OF), 0);
}

#[test]
fn ports_wrap_and_nec_decimal_carries_across_bytes() {
    let (mut cpu, mut mem) = fixture(&[0xb8, 0x78, 0x56, 0xef, 0x31, 0xc0, 0xed, 0x0f, 0x20, 0xf4]);
    cpu.regs[DX] = 0xffff;
    cpu.regs[CX] = 4;
    cpu.regs[SI] = 0x100;
    cpu.regs[DI] = 0x200;
    mem.put(0x100, &[0x01, 0]);
    mem.put(0x200, &[0x99, 0x99]);
    run(&mut cpu, &mut mem);
    assert_eq!(cpu.regs[AX], 0x5678);
    assert_eq!(&mem.bytes[0x200..0x202], &[0, 0]);
    assert_eq!(cpu.flags & (CF | ZF), CF | ZF);
}

#[test]
fn movbk_charges_setup_once_and_odd_word_transfers_individually() {
    for (count, src, dst, cost) in [
        (0, 0, 0, 3),
        (3, 0, 0, 15),
        (3, 1, 0, 21),
        (3, 0, 1, 21),
        (3, 1, 1, 27),
    ] {
        let (mut cpu, mut mem) = fixture(&[0xf3, 0xa5, 0xf4]);
        cpu.regs[CX] = count;
        cpu.regs[SI] = 0x100 + src;
        cpu.regs[DI] = 0x200 + dst;
        let mut elapsed = 0;
        for _ in 0..count.max(1) {
            elapsed += cpu.step(&mut mem).unwrap();
        }
        assert_eq!(elapsed, cost);
        assert_eq!(cpu.pc(), 0x402);
    }
}

#[test]
fn packed_field_round_trip_crosses_word_and_preserves_surrounding_bits() {
    let (mut cpu, mut mem) = fixture(&[
        0x0f, 0x39, 0xc3, 7, // INS BL,8
        0x31, 0xc0, 0xb3, 12, // clear AX and restore bit offset
        0x0f, 0x3b, 0xc3, 7, // EXT BL,8
        0xf4,
    ]);
    cpu.regs[AX] = 0x65;
    cpu.regs[BX] = 12;
    cpu.regs[DI] = 0x900;
    cpu.regs[SI] = 0x900;
    mem.put(0x900, &[0xff; 4]);
    run(&mut cpu, &mut mem);
    assert_eq!(&mem.bytes[0x900..0x904], &[0xff, 0x5f, 0xf6, 0xff]);
    assert_eq!(cpu.regs[AX], 0x65);
    assert_eq!(cpu.regs[BX], 4);
    assert_eq!(cpu.regs[DI], 0x902);
    assert_eq!(cpu.regs[SI], 0x902);
}

#[test]
fn masked_irq_wakes_halt_without_push_and_popf_shadows_an_irq() {
    let (mut cpu, mut mem) = fixture(&[0xf4, 0x9d, 0x43, 0xf4]);
    cpu.regs[SP] = 0x800;
    mem.put(0x800, &[0xff, 0x02]);
    run(&mut cpu, &mut mem);
    assert!(!cpu.interrupt(&mut mem, 0x50));
    assert_eq!(cpu.regs[SP], 0x800);
    cpu.step(&mut mem).unwrap();
    assert_eq!(cpu.flags, 0xf2d7);
    assert!(!cpu.interrupt(&mut mem, 0x50));
    cpu.step(&mut mem).unwrap();
    assert!(cpu.interrupt(&mut mem, 0x50));
    assert_eq!(cpu.regs[BX], 1);
}

#[test]
fn powered_reset_preserves_general_registers() {
    let (mut cpu, _) = fixture(&[]);
    let regs = [1, 2, 3, 4, 5, 6, 7, 8];
    cpu.regs = regs;
    cpu.seg = [42; 4];
    cpu.flags |= IF;
    cpu.halted = true;
    cpu.reset();
    assert_eq!(cpu.regs, regs);
    assert_eq!(cpu.pc(), 0xffff0);
    assert_eq!(cpu.seg, [0, 0xffff, 0, 0]);
    assert_eq!(cpu.flags, FIXED);
    assert!(!cpu.halted);
}
