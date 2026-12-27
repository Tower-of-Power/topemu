// SPDX-License-Identifier: MPL-2.0
//! Synthetic decimal instructions, single-source expectations (crate note 8).

use super::*;

fn packed(value: i32) -> u32 {
    ((value / 10) << 4 | (value % 10)) as u32
}

#[test]
fn packed_add_subtract_and_reverse_cover_all_digit_pairs_and_carries() {
    for sub in 0..=2 {
        let (mut cpu, mut bus) = program(Variant::Upd70616, &[0x59, 0x60 | sub, 0x61, 0x62, 0]);
        for src in 0..100 {
            for dst in 0..100 {
                for carry in 0..=1 {
                    let total = match sub {
                        0 => dst + src + carry,
                        1 => dst - src - carry,
                        _ => src - dst - carry,
                    };
                    let regs = &mut cpu.state.regs;
                    regs.pc = 0x100;
                    regs.r[1] = 0xab00 | packed(src);
                    regs.r[2] = 0xcd00 | packed(dst);
                    regs.psw = IS | S | OV | Z | (carry as u32 * CY);
                    retire(&mut cpu, &mut bus);
                    let regs = cpu.registers();
                    let out = !(0..100).contains(&total);
                    assert_eq!(regs.pc, 0x105);
                    assert_eq!(regs.r[1], 0xab00 | packed(src));
                    assert_eq!(regs.r[2], 0xcd00 | packed(total.rem_euclid(100)));
                    assert_eq!(
                        regs.psw,
                        IS | S | OV | (u32::from(out) * CY) | u32::from(total == 0)
                    );
                    bus.accepted.clear();
                }
            }
        }
    }
}

#[test]
fn decimal_chain_keeps_zero_cleared_across_zero_digits() {
    let (mut cpu, mut bus) = program(
        LARGE,
        &[
            0x59, 0x20, 0xe1, 0x61, 0, // 99 + 1 -> 00 with carry
            0x59, 0x21, 0xe0, 0x62, 0, // 01 - 0 - borrow -> 00
            0x59, 0x70, 0x62, 0x63, 0x30, // expand 00
            0x59, 0x78, 0x63, 0x64, 0x30, // pack 00
        ],
    );
    cpu.state.regs.psw |= Z;
    cpu.state.regs.r[1..3].copy_from_slice(&[0x99, 1]);
    for flags in [IS | CY, IS, IS, IS] {
        retire(&mut cpu, &mut bus);
        assert_eq!(cpu.registers().psw, flags);
    }
    assert_eq!(&cpu.registers().r[1..5], &[0, 0, 0x3030, 0]);
}

#[test]
fn decimal_memory_pattern_wait_and_restore_do_not_repeat_auto_updates() {
    // SUBDC [r1+],[-r2],r3. Odd source and even destination share a bus word.
    let (mut cpu, mut bus) = program(SMALL, &[0x59, 0x61, 0x81, 0xa2, 0x83]);
    cpu.state.regs.r[1..3].fill(0x201);
    bus.put(0x200, &[0x10, 0x01]);
    for _ in 0..8 {
        let next = cpu.pending().unwrap();
        bus.wait = true;
        assert_eq!(cpu.step(&mut bus), Step::Wait);
        cpu = restore(&cpu);
        assert_eq!(cpu.pending(), Some(next));
        if cpu.step(&mut bus) == Step::Retired {
            break;
        }
    }
    assert_eq!(cpu.registers().pc, 0x105);
    assert_eq!(&cpu.registers().r[1..3], &[0x202, 0x200]);
    assert_eq!(bus.trace(Kind::Read), [(0x200, 2, 0), (0x200, 1, 0)]);
    assert_eq!(bus.trace(Kind::Write), [(0x200, 1, 9)]);
    assert_eq!(bus.accepted[5].kind, Kind::Fetch);
    assert_eq!(bus.accepted[5].address, 0x104);
}

#[test]
fn decimal_conversions_use_zone_register_and_unaligned_tens_first_pair() {
    for pair in 0..100 {
        let (mut cpu, mut bus) = program(
            SMALL,
            &[
                0x59, 0x50, 0x61, 0x62, 0x84, // CVTD.PZ r1,[r2],r4
                0x59, 0x38, 0x62, 0x63, 0x84, // CVTD.ZP [r2],r3,r4
            ],
        );
        cpu.state.regs.r[1..5].copy_from_slice(&[packed(pair), 0x201, 0x1234_5678, 0xf0]);
        let expected = IS | S | OV | CY | u32::from(pair == 0);
        for _ in 0..2 {
            cpu.state.regs.psw = IS | S | OV | CY | Z;
            retire(&mut cpu, &mut bus);
            assert_eq!(cpu.registers().psw, expected);
        }
        assert_eq!(bus.memory[&0x201], 0xf0 + (pair / 10) as u8);
        assert_eq!(bus.memory[&0x202], 0xf0 + (pair % 10) as u8);
        assert_eq!(cpu.registers().r[3], 0x1234_5600 | packed(pair));
        assert_eq!(bus.trace(Kind::Read).len(), 2);
    }
}

#[test]
fn decimal_rejected_register_pattern_keeps_completed_address_updates() {
    // The current U-5725 fallback checks the whole register. A byte
    // write of zero to r3 would have left bit 8 set.
    let (mut cpu, mut bus) = program(SMALL, &[0x59, 0x61, 0x81, 0xa2, 0x83]);
    cpu.state.regs.r[1..4].copy_from_slice(&[0x201, 0x201, 0x100]);
    cpu.state.regs.psw |= CY | Z;
    bus.put(0x200, &[0x10, 0x01]);
    assert_eq!(
        run(&mut cpu, &mut bus),
        Step::Unsupported {
            opcode: 0x59,
            format: 0x61
        }
    );
    assert_eq!(cpu.registers().pc, 0x100);
    assert_eq!(cpu.registers().psw, IS | CY | Z);
    assert_eq!(&cpu.registers().r[1..4], &[0x202, 0x200, 0x100]);
    assert_eq!(bus.trace(Kind::Read), [(0x200, 2, 0), (0x200, 1, 0)]);
    assert!(bus.trace(Kind::Write).is_empty());
}

#[test]
fn decimal_reserved_forms_and_invalid_data_stop_before_writeback() {
    for (sub, src, dst, pattern) in [
        (3, 0, 0, 0),
        (0, 0x1a, 0, 0),
        (1, 0, 0xf0, 0),
        (2, 0, 0, 1),
        (0x10, 0x9b, 0, 0x30),
        (0x10, 0x10, 0, 0x31),
        (0x18, 0x3041, 0, 0x30),
        (0x18, 0x4a30, 0, 0x40),
        (0x18, 0x3a30, 0, 0x30),
    ] {
        let format = 0x60 | sub;
        let (mut cpu, mut bus) = program(SMALL, &[0x59, format, 0x61, 0x62, pattern]);
        cpu.state.regs.r[1..3].copy_from_slice(&[src, dst]);
        cpu.state.regs.psw |= CY | Z;
        let before = *cpu.registers();
        assert_eq!(
            run(&mut cpu, &mut bus),
            Step::Unsupported {
                opcode: 0x59,
                format
            }
        );
        assert_eq!(*cpu.registers(), before);
        assert!(bus.trace(Kind::Write).is_empty());
        if sub == 3 {
            assert_eq!(bus.accepted.len(), 2);
        }
    }
}
