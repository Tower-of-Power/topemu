// SPDX-License-Identifier: MPL-2.0
//! Synthetic character scans. Single-source bounds and flags (crate note 6).

use super::*;

#[test]
fn descending_search_and_skip_report_the_stopping_index_and_address() {
    // At either width the fixture has indices 0..=2. Put the stopping
    // element at each index in turn, then omit it to exhaust the scan.
    for variant in [SMALL, Variant::Upd70616, LARGE] {
        for (opcode, stride, length) in [(0x58, 1_u32, 2), (0x5a, 2, 3)] {
            for sub in [25, 27] {
                for index in [2_u32, 1, 0, u32::MAX] {
                    let (mut cpu, mut bus) = program(variant, &[opcode, sub, 0x61, length, 0xe7]);
                    cpu.state.regs.r[1] = 0x200;
                    let zero = opcode == 0x58 && index == 2;
                    cpu.state.regs.psw = IS | S | CY | OV | u32::from(!zero);
                    for i in 0..3 {
                        let same = (i == index) == (sub == 25);
                        // Only the upper byte differs for unequal halfwords.
                        let value = if same {
                            7_u16
                        } else if stride == 1 {
                            9
                        } else {
                            0x107
                        };
                        bus.put(0x200 + stride * i, &value.to_le_bytes()[..stride as usize]);
                    }
                    retire(&mut cpu, &mut bus);
                    assert_eq!(cpu.registers().pc, 0x105);
                    assert_eq!(cpu.registers().psw, IS | S | CY | OV | u32::from(zero));
                    let address = 0x200_u32.wrapping_add(stride.wrapping_mul(index));
                    assert_eq!(&cpu.registers().r[27..29], &[index, address]);
                    let reads = bus.trace(Kind::Read);
                    assert_eq!(
                        reads.len(),
                        if index == u32::MAX {
                            3
                        } else {
                            3 - index as usize
                        }
                    );
                    assert!(bus.trace(Kind::Write).is_empty());
                }
            }
        }
    }
}

#[test]
fn descending_scan_handles_zero_length_and_signed_index_boundaries() {
    for (op, length, result, reads) in [
        (0x58, 0, u32::MAX, 1),
        (0x5a, 0, u32::MAX, 0),
        (0x58, 0x8000_0000, 0x8000_0000, 0),
        (0x5a, u32::MAX, u32::MAX - 1, 0),
    ] {
        let (mut cpu, mut bus) = program(LARGE, &[op, 25, 0x61, 0x82, 0xe7]);
        cpu.state.regs.r[2] = length;
        bus.put(0, &[3]);
        retire(&mut cpu, &mut bus);
        assert_eq!(bus.trace(Kind::Read).len(), reads);
        assert_eq!(cpu.registers().r[27], result);
        let width = if op == 0x58 { 1 } else { 2 };
        assert_eq!(cpu.registers().r[28], result.wrapping_mul(width));
        assert_eq!(cpu.registers().psw & Z != 0, result == length);
    }
}

#[test]
fn descending_byte_snapshot_checks_the_pending_address_and_inclusive_bound() {
    let (mut cpu, mut bus) = program(SMALL, &[0x58, 25, 0x61, 1, 0xe7]);
    cpu.state.regs.r[1] = 0x01ff_ffff;
    bus.put(0, &[2]);
    bus.put(0xff_ffff, &[7]);
    for _ in 0..6 {
        assert_eq!(cpu.step(&mut bus), Step::Progress);
    }
    // The final byte is still pending. Its physical address wraps to
    // 24 bits, but the saved transfer and work register keep all 32.
    let mut bad = cpu.snapshot();
    bad.flight.bus.address &= 0xff_ffff;
    assert_eq!(V60::validate(&bad, &SMALL), Err(StateError::InvalidScalar));
    let mut past_end = cpu.snapshot();
    past_end.flight.counter += 1;
    past_end.flight.bus.address -= 1;
    assert_eq!(
        V60::validate(&past_end, &SMALL),
        Err(StateError::InvalidScalar)
    );
    cpu = restore(&cpu);
    retire(&mut cpu, &mut bus);
    assert_eq!(bus.trace(Kind::Read), [(0, 1, 0), (0xff_fffe, 2, 0)]);
    assert_eq!(&cpu.registers().r[27..29], &[0, 0x01ff_ffff]);
}

#[test]
fn descending_halfword_skip_retries_split_reads_without_reloading_the_key() {
    // Register length, postincrement comparison operand, unaligned data.
    let (mut cpu, mut bus) = program(Variant::Upd70616, &[0x5a, 0x3b, 0x61, 0x83, 0x82]);
    cpu.state.regs.r[1..4].copy_from_slice(&[0x201, 0x400, 3]);
    bus.put(0x400, &[5, 6]);
    bus.put(0x201, &[5, 9, 5, 6, 5, 6]);
    for _ in 0..12 {
        let pending = cpu.pending().unwrap();
        bus.wait = true;
        assert_eq!(cpu.step(&mut bus), Step::Wait);
        assert_eq!(cpu.pending(), Some(pending));
        cpu = restore(&cpu);
        assert_eq!(cpu.pending(), Some(pending));
        if cpu.step(&mut bus) == Step::Retired {
            break;
        }
    }
    assert_eq!(cpu.registers().pc, 0x105);
    assert_eq!(cpu.registers().r[2], 0x402);
    assert_eq!(&cpu.registers().r[27..29], &[0, 0x201]);
    assert_eq!(
        bus.trace(Kind::Read),
        [
            (0x400, 3, 0),
            (0x204, 2, 0),
            (0x206, 1, 0),
            (0x202, 2, 0),
            (0x204, 1, 0),
            (0x200, 2, 0),
            (0x202, 1, 0),
        ]
    );
}

#[test]
fn forward_search_and_skip_still_set_zero_only_on_exhaustion() {
    for (sub, key, index) in [(24, 4, 2), (24, 8, 3), (26, 3, 2), (26, 4, 0)] {
        let (mut cpu, mut bus) = program(SMALL, &[0x58, sub, 0x61, 3, 0xe0 | key]);
        cpu.state.regs.r[1] = 0x200;
        bus.put(0x200, &[3, 3, 4]);
        retire(&mut cpu, &mut bus);
        assert_eq!(&cpu.registers().r[27..29], &[index, 0x200 + index]);
        assert_eq!(cpu.registers().psw & Z != 0, index == 3);
    }
}
