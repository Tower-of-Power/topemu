// SPDX-License-Identifier: MPL-2.0
//! The 3850 against the manufacturer's tables. The expected values are typed
//! from the documents, not taken from the crate:
//!
//! - UG: *F8 User's Guide* (1976), Table 2-7 (instruction execution);
//! - GP: *F8 Guide to Programming* (1977), chapters 2, 6 and 8;
//! - DS: *F3850* data sheet (1982), Table 3, as a cross-check of UG.

mod common;

use common::Rig;
use top_f8::{CARRY, F3850, ICB, Instruction, OVERFLOW, Romc, SIGN, ZERO, decode};

const ARITHMETIC: u8 = SIGN | CARRY | ZERO | OVERFLOW;

/// One row: opcodes, cycles, clocks, effect on OVF ZERO CARRY SIGN, and
/// whether an interrupt is held off after it (UG Table 2-7, GP §8.2.1).
struct Row(u8, u8, &'static str, u32, &'static str, bool);

/// UG Table 2-7, pages 2-17 to 2-20. Branches are the not-taken form.
const TABLE: &[Row] = &[
    Row(0x00, 0x07, "S00", 4, "----", false),
    Row(0x08, 0x08, "L07 L0B S00", 16, "----", false),
    Row(0x09, 0x09, "L15 L18 S00", 16, "----", false),
    Row(0x0a, 0x0b, "S00", 4, "----", false),
    Row(0x0c, 0x0c, "L12 L14 S00", 16, "----", true),
    Row(0x0d, 0x0d, "L17 L14 S00", 16, "----", false),
    Row(0x0e, 0x0e, "L06 L09 S00", 16, "----", false),
    Row(0x0f, 0x10, "L16 L19 S00", 16, "----", false),
    Row(0x11, 0x11, "L06 L09 S00", 16, "----", false),
    Row(0x12, 0x12, "S00", 4, "0*01", false),
    Row(0x13, 0x13, "S00", 4, "0*0*", false),
    Row(0x14, 0x14, "S00", 4, "0*01", false),
    Row(0x15, 0x15, "S00", 4, "0*0*", false),
    Row(0x16, 0x16, "L02 S00", 10, "----", false),
    Row(0x17, 0x17, "L05 S00", 10, "----", false),
    Row(0x18, 0x18, "S00", 4, "0*0*", false),
    Row(0x19, 0x19, "S00", 4, "****", false),
    Row(0x1a, 0x1a, "S1C S00", 8, "----", false),
    Row(0x1b, 0x1b, "S1C S00", 8, "----", true),
    Row(0x1c, 0x1c, "S04 S00", 8, "----", true),
    Row(0x1d, 0x1d, "S1C S00", 8, "****", true),
    Row(0x1e, 0x1e, "S00", 4, "----", false),
    Row(0x1f, 0x1f, "S00", 4, "****", false),
    Row(0x20, 0x20, "L03 S00", 10, "----", false),
    Row(0x21, 0x23, "L03 S00", 10, "0*0*", false),
    Row(0x24, 0x25, "L03 S00", 10, "****", false),
    Row(0x26, 0x26, "L03 L1B S00", 16, "0*0*", false),
    Row(0x27, 0x27, "L03 L1A S00", 16, "----", true),
    Row(0x28, 0x28, "L03 S0D L0C L14 S00", 26, "----", true),
    Row(0x29, 0x29, "L03 L0C L14 S00", 22, "----", true),
    Row(0x2a, 0x2a, "L11 S03 L0E S03 S00", 24, "----", false),
    Row(0x2b, 0x2b, "S00", 4, "----", false),
    Row(0x2c, 0x2c, "S1D S00", 8, "----", false),
    Row(0x30, 0x3e, "L00", 6, "****", false),
    Row(0x40, 0x4e, "S00", 4, "----", false),
    Row(0x50, 0x5e, "S00", 4, "----", false),
    Row(0x60, 0x7f, "S00", 4, "----", false),
    Row(0x80, 0x87, "S1C S03 S00", 12, "----", false),
    Row(0x88, 0x89, "L02 S00", 10, "****", false),
    Row(0x8a, 0x8c, "L02 S00", 10, "0*0*", false),
    Row(0x8d, 0x8d, "L02 S00", 10, "****", false),
    Row(0x8e, 0x8e, "L0A S00", 10, "----", false),
    Row(0x8f, 0x8f, "S03 S00", 8, "----", false),
    Row(0x91, 0x9f, "S1C S03 S00", 12, "----", false),
    Row(0xa0, 0xa1, "S1C S00", 8, "0*0*", false),
    Row(0xa4, 0xaf, "L1C L1B S00", 16, "0*0*", false),
    Row(0xb0, 0xb1, "S1C S00", 8, "----", false),
    Row(0xb4, 0xbf, "L1C L1A S00", 16, "----", true),
    Row(0xc0, 0xce, "S00", 4, "****", false),
    Row(0xd0, 0xde, "S1C S00", 8, "****", false),
    Row(0xe0, 0xee, "S00", 4, "0*0*", false),
    Row(0xf0, 0xfe, "S00", 4, "0*0*", false),
];

/// Codes absent from every instruction table (U-4060).
const UNDEFINED: &[u8] = &[
    0x2d, 0x2e, 0x2f, 0x3f, 0x4f, 0x5f, 0xa2, 0xa3, 0xb2, 0xb3, 0xcf, 0xdf, 0xef, 0xff,
];

/// The status that makes this branch fall through: no bit for `BT`, every
/// bit for `BF`. Other instructions run with both.
fn not_taken(opcode: u8, status: u8) -> bool {
    match opcode {
        0x80..=0x87 => status == 0,
        0x90..=0x9f => status == ARITHMETIC,
        _ => true,
    }
}

#[test]
fn the_table_covers_every_opcode_once() {
    let mut seen = [0_u8; 256];
    for Row(first, last, ..) in TABLE {
        for opcode in *first..=*last {
            seen[usize::from(opcode)] += 1;
        }
    }
    for &opcode in UNDEFINED {
        seen[usize::from(opcode)] += 1;
    }
    // 90 is BR, which has no not-taken form; it has its own test.
    seen[0x90] += 1;
    assert!(seen.iter().all(|&count| count == 1), "{seen:?}");
}

#[test]
fn every_opcode_runs_its_documented_cycles() {
    for Row(first, last, cycles, clocks, _, _) in TABLE {
        for opcode in *first..=*last {
            for status in [0, ARITHMETIC] {
                if !not_taken(opcode, status) {
                    continue;
                }
                // ISARL = 7 makes BR7 fall through.
                let mut rig = Rig::start(&[opcode, 0x10, 0x10], |cpu| {
                    cpu.registers_mut().w = status;
                    cpu.registers_mut().isar = 0o27;
                });
                rig.instruction();
                assert_eq!(rig.cycles(), *cycles, "opcode {opcode:02X}");
                assert_eq!(rig.clocks(), *clocks, "opcode {opcode:02X}");
            }
        }
    }
}

#[test]
fn every_opcode_touches_only_its_documented_status_bits() {
    for Row(first, last, _, _, effect, _) in TABLE {
        for opcode in *first..=*last {
            // LR W,J replaces the whole register; it has its own test.
            if opcode == 0x1d {
                continue;
            }
            for status in 0..=ARITHMETIC {
                for a in [0x00, 0x01, 0x7f, 0x80, 0xff] {
                    let mut rig = Rig::start(&[opcode, 0x00, 0x00], |cpu| {
                        let registers = cpu.registers_mut();
                        registers.w = status;
                        registers.a = a;
                    });
                    rig.instruction();
                    let w = rig.cpu.registers().w;
                    let bits = [OVERFLOW, ZERO, CARRY, SIGN];
                    for (rule, bit) in effect.chars().zip(bits) {
                        let expected = match rule {
                            '-' => status & bit,
                            '0' => 0,
                            '1' => bit,
                            _ => continue,
                        };
                        assert_eq!(w & bit, expected, "opcode {opcode:02X}, bit {bit:02X}");
                    }
                    assert_eq!(w & ICB, 0x10 * u8::from(opcode == 0x1b), "{opcode:02X}");
                }
            }
        }
    }
}

/// GP §8.2.1 and the marks of UG Table 2-7. For `OUT` to ports 0 and 1 the
/// two differ; the crate follows UG, which marks the opcode.
#[test]
fn an_interrupt_waits_after_a_privileged_instruction() {
    for Row(first, last, _, _, _, privileged) in TABLE {
        for opcode in *first..=*last {
            // The leading NOP lets the request reach the CPU before the
            // opcode under test starts. J keeps ICB set through LR W,J.
            let mut rig = Rig::start(&[0x2b, opcode, 0x10, 0x10], |cpu| {
                cpu.registers_mut().scratchpad[9] = ICB;
            });
            rig.cpu.registers_mut().w |= ICB;
            rig.board.int_req = true;
            rig.instructions(2);
            let closing = rig.board.log.last().map(|cycle| cycle.romc);
            let expected = if *privileged || opcode == 0x1a {
                Romc::FetchOpcode
            } else {
                Romc::FreezeInterrupt
            };
            assert_eq!(closing, Some(expected), "opcode {opcode:02X}");
        }
    }
}

#[test]
fn the_acknowledge_saves_the_next_address_and_takes_the_vector() {
    // UG Table 2-7, row INTRPT: L1C L0F L13 S00 after the freeze.
    let mut rig = Rig::start(&[0x2b, 0x2b, 0x2b], |_| ());
    rig.cpu.registers_mut().w |= ICB;
    rig.board.vector = 0x1234;
    rig.board.memory[0x1234] = 0x2b;
    rig.board.int_req = true;
    rig.instructions(2);
    rig.board.log.clear();
    rig.instruction();
    assert_eq!(rig.cycles(), "L1C L0F L13 S00");
    assert_eq!(rig.at(), 0x1234);
    // The two NOPs ran; the third did not.
    assert_eq!(rig.board.address.pc1, 0x0002);
    assert_eq!(rig.cpu.registers().w & ICB, 0);
    // With ICB clear the request is ignored.
    rig.instruction();
    assert_eq!(rig.at(), 0x1235);
}

#[test]
fn reset_saves_the_address_and_starts_at_zero() {
    // UG Table 2-7, row RESET.
    let mut rig = Rig::start(&[0x2b, 0x2b, 0x2b], |_| ());
    rig.cpu.registers_mut().a = 0x5a;
    rig.cpu.registers_mut().w = ICB | CARRY;
    rig.instructions(2);
    rig.cpu.reset();
    rig.board.log.clear();
    rig.instruction();
    assert_eq!(rig.cycles(), "S1C L08 S00");
    assert_eq!(rig.at(), 0);
    assert_eq!(rig.board.address.pc1, 3);
    assert_eq!(rig.cpu.registers().a, 0x5a);
    assert_eq!(rig.cpu.registers().w, CARRY);
}

#[test]
fn branches_test_the_status_and_land_relative_to_the_displacement() {
    for mask in 0..16_u8 {
        for status in 0..=ARITHMETIC {
            for opcode in [0x80 | (mask & 7), 0x90 | mask] {
                let test = opcode & 0x0f & status;
                let taken = (opcode < 0x90) == (test != 0);
                for (displacement, target) in [(0x10, 0x0011), (0xf0, 0xfff1)] {
                    let mut rig = Rig::start(&[opcode, displacement], |cpu| {
                        cpu.registers_mut().w = status;
                    });
                    rig.instruction();
                    let (cycles, at) = if taken {
                        ("S1C L01 S00", target)
                    } else {
                        ("S1C S03 S00", 2)
                    };
                    assert_eq!(rig.cycles(), cycles, "{opcode:02X} with W {status:02X}");
                    assert_eq!(rig.at(), at, "{opcode:02X} with W {status:02X}");
                }
            }
        }
    }
    for isar in 0..64 {
        let mut rig = Rig::start(&[0x8f, 0x10], |cpu| cpu.registers_mut().isar = isar);
        rig.instruction();
        let taken = isar % 8 != 7;
        assert_eq!(rig.cycles(), if taken { "L01 S00" } else { "S03 S00" });
        assert_eq!(rig.at(), if taken { 0x11 } else { 2 });
    }
}

/// Runs `opcode operand` with the accumulator and carry given; register 0
/// and the byte at DC0 hold the operand too.
fn run(opcode: u8, a: u8, operand: u8, carry: bool) -> F3850 {
    let mut rig = Rig::start(&[opcode, operand], |cpu| {
        let registers = cpu.registers_mut();
        registers.a = a;
        registers.w = if carry { CARRY } else { 0 };
        registers.scratchpad[0] = operand;
    });
    rig.board.address.dc0 = 0x4000;
    rig.board.memory[0x4000] = operand;
    rig.instruction();
    rig.cpu
}

fn status(text: &str) -> u8 {
    [('O', OVERFLOW), ('Z', ZERO), ('C', CARRY), ('S', SIGN)]
        .into_iter()
        .filter(|&(letter, _)| text.contains(letter))
        .fold(0, |bits, (_, bit)| bits | bit)
}

/// The worked examples of GP chapter 6: opcode, accumulator, operand, result
/// and the status bits that are 1.
#[test]
fn the_manuals_worked_examples_hold() {
    for (opcode, a, operand, result, bits) in [
        (0x24, 0x3f, 0x7e, 0xbd, "O"),
        (0x88, 0xc2, 0x2a, 0xec, ""),
        (0xc0, 0x34, 0x72, 0xa6, "O"),
        (0xc0, 0x7e, 0xa2, 0x20, "CS"),
        (0x18, 0x8b, 0x00, 0x74, "S"),
        (0x1f, 0xff, 0x00, 0x00, "ZCS"),
        (0x21, 0x2a, 0x36, 0x22, "S"),
        (0xf0, 0x2f, 0xf2, 0x22, "S"),
        (0x8a, 0xa9, 0x67, 0x21, "S"),
        (0x22, 0x0a, 0xa3, 0xab, ""),
        (0x8b, 0x81, 0x16, 0x97, ""),
        (0x8c, 0xa8, 0x1d, 0xb5, ""),
        (0xe0, 0x61, 0x7c, 0x1d, "S"),
        // The text gives operand 42; the printed bits and the result are 22.
        (0x23, 0xab, 0x22, 0x89, ""),
        (0x13, 0x81, 0x00, 0x02, "S"),
        (0x15, 0x81, 0x00, 0x10, "S"),
        (0x12, 0x81, 0x00, 0x40, "S"),
        (0x14, 0x81, 0x00, 0x08, "S"),
    ] {
        let cpu = run(opcode, a, operand, false);
        assert_eq!(cpu.registers().a, result, "opcode {opcode:02X}");
        assert_eq!(cpu.registers().w, status(bits), "opcode {opcode:02X}");
    }
    // LNK adds the carry.
    let cpu = run(0x19, 0x84, 0, true);
    assert_eq!((cpu.registers().a, cpu.registers().w), (0x85, 0));
    // CI subtracts the accumulator from the operand and keeps only status.
    let cpu = run(0x25, 0x1b, 0xd8, false);
    assert_eq!((cpu.registers().a, cpu.registers().w), (0x1b, CARRY));
    // DS works on the scratchpad.
    let cpu = run(0x30, 0x55, 0x17, false);
    assert_eq!(cpu.registers().scratchpad[0], 0x16);
    assert_eq!((cpu.registers().a, cpu.registers().w), (0x55, CARRY | SIGN));
}

/// GP §2.2: SIGN is the complement of bit 7, OVF the exclusive OR of the
/// carries out of bits 7 and 6. Checked for every operand pair.
#[test]
fn binary_arithmetic_sets_the_status_from_the_carries() {
    let expected = |left: u8, right: u8, carry: u8| {
        let sum = u16::from(left) + u16::from(right) + u16::from(carry);
        let low = (left & 0x7f) + (right & 0x7f) + carry;
        let [high, value] = sum.to_be_bytes();
        let mut bits = (SIGN * u8::from(value < 0x80)) | (ZERO * u8::from(value == 0));
        bits |= (CARRY * high) | (OVERFLOW * (high ^ (low >> 7)));
        (value, bits)
    };
    for left in 0..=255_u8 {
        for right in 0..=255_u8 {
            let cpu = run(0x24, left, right, true);
            let result = (cpu.registers().a, cpu.registers().w);
            assert_eq!(
                result,
                expected(left, right, 0),
                "AI {left:02X} {right:02X}"
            );
            let cpu = run(0x25, left, right, true);
            let result = (cpu.registers().a, cpu.registers().w);
            let bits = expected(right, !left, 1).1;
            assert_eq!(result, (left, bits), "CI {left:02X} {right:02X}");
        }
    }
}

fn to_bcd(value: u8) -> u8 {
    (value / 10) << 4 | (value % 10)
}

/// GP §6.4 and §6.6: add 66, then the decimal add. Only the result and CARRY
/// are pinned; the other bits are U-4061.
#[test]
fn decimal_addition_is_right_for_every_pair_of_digits() {
    for left in 0..100_u8 {
        for right in 0..100_u8 {
            // AI 66 then ASD 0, and AI 66 then AMD.
            for opcode in [0xd0, 0x89] {
                let mut rig = Rig::start(&[0x24, 0x66, opcode], |cpu| {
                    cpu.registers_mut().a = to_bcd(left);
                    cpu.registers_mut().scratchpad[0] = to_bcd(right);
                });
                rig.board.address.dc0 = 0x4000;
                rig.board.memory[0x4000] = to_bcd(right);
                rig.instructions(2);
                let registers = rig.cpu.registers();
                assert_eq!(registers.a, to_bcd((left + right) % 100));
                assert_eq!(registers.w & CARRY != 0, left + right > 99);
            }
        }
    }
}

#[test]
fn decimal_subtraction_follows_the_manuals_program() {
    // GP ch. 6: 80 - 79 with COM, AMD, AI 66, ASD 0 and register 0 = 1.
    let mut rig = Rig::start(&[0x18, 0x89, 0x24, 0x66, 0xd0], |cpu| {
        cpu.registers_mut().a = 0x79;
        cpu.registers_mut().scratchpad[0] = 0x01;
    });
    rig.board.address.dc0 = 0x4000;
    rig.board.memory[0x4000] = 0x80;
    let mut steps = Vec::new();
    for _ in 0..4 {
        rig.instruction();
        steps.push(rig.cpu.registers().a);
    }
    assert_eq!(steps, [0x86, 0x00, 0x66, 0x01]);
    assert_eq!(rig.cpu.registers().w & CARRY, 0);
}

/// UG Table 2-6: S leaves ISAR, I and D step the low octal digit after the
/// access, inside its group of eight.
#[test]
fn isar_operands_step_only_the_low_octal_digit() {
    for isar in 0..64_u8 {
        let up = (isar & 0o70) | ((isar + 1) & 7);
        let down = (isar & 0o70) | (isar.wrapping_sub(1) & 7);
        for (operand, after) in [(0x0c, isar), (0x0d, up), (0x0e, down)] {
            for row in [0x30, 0x40, 0x50, 0xc0, 0xd0, 0xe0, 0xf0] {
                let mut rig = Rig::start(&[row | operand], |cpu| {
                    let registers = cpu.registers_mut();
                    registers.isar = isar;
                    registers.a = 0xff;
                    registers.scratchpad = [0xee; 64];
                    registers.scratchpad[usize::from(isar)] = 0x21;
                });
                rig.instruction();
                let registers = rig.cpu.registers();
                assert_eq!(registers.isar, after, "{:02X}", row | operand);
                let byte = registers.scratchpad[usize::from(isar)];
                let expected = match row {
                    0x30 => 0x20,
                    0x50 => 0xff,
                    _ => 0x21,
                };
                assert_eq!(byte, expected, "{:02X}", row | operand);
            }
        }
    }
    // LISU 5, LISL 3, LR A,IS, then LR IS,A drops the two high bits.
    let mut rig = Rig::start(&[0x65, 0x6b, 0x0a, 0x18, 0x0b], |_| ());
    rig.instructions(3);
    assert_eq!(rig.cpu.registers().a, 0o53);
    rig.instructions(2);
    assert_eq!(rig.cpu.registers().isar, !0o53 & 0x3f);
}

#[test]
fn status_moves_to_and_from_j_with_all_five_bits() {
    let mut rig = Rig::start(&[0x1e, 0x1d], |cpu| cpu.registers_mut().w = 0x0b);
    rig.instruction();
    assert_eq!(rig.cpu.registers().scratchpad[9], 0x0b);
    rig.cpu.registers_mut().scratchpad[9] = 0xf4;
    rig.instruction();
    assert_eq!(rig.cpu.registers().w, ICB | ZERO);
}

#[test]
fn calls_jumps_and_returns_move_the_address_registers() {
    // PI 1234; there LR K,P then PK to K. GP §6.24, §6.26, §6.27.
    let mut rig = Rig::start(&[0x28, 0x12, 0x34], |_| ());
    rig.board.memory[0x1234..0x1237].copy_from_slice(&[0x08, 0x1c, 0x2b]);
    rig.instruction();
    assert_eq!((rig.at(), rig.board.address.pc1), (0x1234, 0x0003));
    assert_eq!(rig.cpu.registers().a, 0x12);
    rig.instruction();
    assert_eq!(rig.cpu.registers().scratchpad[12..14], [0x00, 0x03]);
    rig.instruction();
    assert_eq!(rig.at(), 0x0003);

    let mut rig = Rig::start(&[0x0c], |cpu| {
        cpu.registers_mut().scratchpad[12..14].copy_from_slice(&[0x56, 0x78]);
    });
    rig.instruction();
    assert_eq!((rig.at(), rig.board.address.pc1), (0x5678, 0x0001));

    let mut rig = Rig::start(&[0x0d], |cpu| {
        cpu.registers_mut().scratchpad[14..16].copy_from_slice(&[0x9a, 0xbc]);
    });
    rig.instruction();
    assert_eq!((rig.at(), rig.board.address.pc1), (0x9abc, 0x0000));

    let mut rig = Rig::start(&[0x29, 0xde, 0xf0], |_| ());
    rig.instruction();
    assert_eq!((rig.at(), rig.cpu.registers().a), (0xdef0, 0xde));
}

#[test]
fn data_counter_instructions_reach_memory_and_scratchpad() {
    // DCI 2040; LM; ST; ADC; LR Q,DC; LR H,DC; XDC; LR DC,H; LR DC,Q.
    let program = [
        0x2a, 0x20, 0x40, 0x16, 0x17, 0x8e, 0x0e, 0x11, 0x2c, 0x10, 0x0f,
    ];
    let mut rig = Rig::start(&program, |_| ());
    rig.board.memory[0x2040] = 0xfe;
    rig.instruction();
    assert_eq!((rig.at(), rig.board.address.dc0), (3, 0x2040));
    rig.instructions(2);
    assert_eq!(rig.board.memory[0x2041], 0xfe);
    assert_eq!(rig.board.address.dc0, 0x2042);
    // The accumulator is a signed offset.
    rig.instruction();
    assert_eq!(rig.board.address.dc0, 0x2040);
    rig.instructions(2);
    let scratchpad = rig.cpu.registers().scratchpad;
    assert_eq!(scratchpad[10..12], [0x20, 0x40]);
    assert_eq!(scratchpad[14..16], [0x20, 0x40]);
    rig.instruction();
    assert_eq!(rig.board.address.dc0, 0);
    assert_eq!(rig.board.address.dc1, 0x2040);
    rig.instruction();
    assert_eq!(rig.board.address.dc0, 0x2040);
    rig.board.address.dc0 = 0;
    rig.instruction();
    assert_eq!(rig.board.address.dc0, 0x2040);
}

#[test]
fn ports_inside_and_outside_the_cpu() {
    // LIS 5; OUTS 1; INS 1; OUTS 4; CLR; INS 4; OUT 80; IN 80.
    let program = [0x75, 0xb1, 0xa1, 0xb4, 0x70, 0xa4, 0x27, 0x80, 0x26, 0x80];
    let mut rig = Rig::start(&program, |_| ());
    rig.board.pins[1] = 0x82;
    rig.instructions(3);
    assert_eq!(rig.cpu.port_latch(1), 0x05);
    assert_eq!(rig.cpu.registers().a, 0x87);
    assert_eq!(rig.cpu.registers().w, 0);
    rig.instructions(3);
    assert_eq!(rig.board.ports[4], 0x87);
    assert_eq!(rig.cpu.registers().a, 0x87);
    rig.instructions(2);
    assert_eq!(rig.board.ports[0x80], 0x87);
    // IN and OUT with operand 0 or 1 reach the CPU's own ports.
    let mut rig = Rig::start(&[0x76, 0x27, 0x00, 0x70, 0x26, 0x00], |_| ());
    rig.instructions(4);
    assert_eq!(rig.cpu.port_latch(0), 0x06);
    assert_eq!(rig.cpu.registers().a, 0x06);
}

#[test]
fn undefined_codes_are_reported_and_do_nothing() {
    for &opcode in UNDEFINED {
        let mut rig = Rig::start(&[opcode], |cpu| cpu.registers_mut().w = ZERO);
        assert!(rig.cpu.executing_undefined());
        let before = *rig.cpu.registers();
        rig.instruction();
        assert_eq!(rig.cycles(), "S00", "opcode {opcode:02X}");
        assert_eq!(*rig.cpu.registers(), before, "opcode {opcode:02X}");
    }
}

#[test]
fn a_restored_cpu_continues_from_any_cycle() {
    for opcode in 0..=255_u8 {
        let program = [opcode, 0x21, 0x43, 0x28, 0x11, 0x22];
        let mut rig = Rig::start(&program, |cpu| {
            cpu.registers_mut().w = CARRY;
            cpu.registers_mut().a = 0x93;
        });
        loop {
            let mut copy = F3850::new();
            copy.restore(&rig.cpu.snapshot()).expect("a valid state");
            assert_eq!(copy, rig.cpu);
            assert_eq!(copy.request(), rig.cpu.request());
            if rig.cycle() {
                break;
            }
        }
    }
    let mut cpu = F3850::new();
    cpu.registers_mut().isar = 0x40;
    let invalid = cpu.snapshot();
    assert!(F3850::new().restore(&invalid).is_err());
}

#[test]
fn instruction_text_matches_the_manuals_notation() {
    for (bytes, length, text) in [
        ([0x00, 0, 0], 1, "LR A,KU"),
        ([0x07, 0, 0], 1, "LR QL,A"),
        ([0x0d, 0, 0], 1, "LR P0,Q"),
        ([0x20, 0x2a, 0], 2, "LI H'2A'"),
        ([0x28, 0x12, 0x34], 3, "PI H'1234'"),
        ([0x3e, 0, 0], 1, "DS D"),
        ([0x4d, 0, 0], 1, "LR A,I"),
        ([0x5b, 0, 0], 1, "LR 11,A"),
        ([0x90, 0xfe, 0], 2, "BR H'0FFF'"),
        ([0x84, 0x02, 0], 2, "BT 4,H'1003'"),
        ([0x2f, 0, 0], 1, "DC H'2F'"),
    ] {
        let instruction = Instruction {
            address: 0x1000,
            bytes,
        };
        assert_eq!(instruction.to_string(), text);
        assert_eq!(instruction.length(), length);
        assert_eq!(instruction.op(), decode(bytes[0]));
    }
}
