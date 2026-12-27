// SPDX-License-Identifier: MPL-2.0
//! CP15 calls through the CPU and synthetic translation tables in machine memory.

use super::{Effect, Lines, Mode, Registers, START, TrapKind, program};
use crate::arm920t::cp15::{RECALLED_ID_CODE, control};
use crate::arm920t::{cache, mmu};
use crate::{CoprocessorCall, Trap};

const READ_ID: u32 = 0xEE10_0F10;
const WRITE_PID: u32 = 0xEE0D_0F10;
const READ_PID: u32 = 0xEE1D_1F10;

#[test]
fn privileged_transfers_reach_the_machine_registers() {
    let (mut cpu, mut bus) = program(false, WRITE_PID);
    bus.ram.arm(START + 4, &[READ_PID, READ_ID]);
    cpu.switch_mode(Mode::Supervisor as u32);
    cpu.jump_to(&mut bus, START);
    cpu.state.r[0] = 0x0200_0000;
    cpu.step(&mut bus, Lines::default());
    assert_eq!(bus.cp15.remap(0x01FF_FFFF), 0x03FF_FFFF);
    assert_eq!(bus.cp15.remap(0x0200_0000), 0x0200_0000);
    cpu.step(&mut bus, Lines::default());
    assert_eq!(cpu.state.r[1], 0x0200_0000);
    cpu.step(&mut bus, Lines::default());
    assert_eq!(cpu.state.r[0], RECALLED_ID_CODE);
    assert_eq!(cpu.next_address(), START + 12);
    assert_eq!(bus.calls, 3);
    assert_eq!(bus.pending, None);
    assert_eq!(bus.effect, Some(Effect::None));
}

#[test]
fn refused_calls_leave_before_banking_and_deliver_does_not_repeat_the_call() {
    for (opcode, privileged, calls) in [
        (WRITE_PID, false, 1),
        (READ_ID, false, 1),
        (0xEE10_0E10, true, 1), // p14
        (0xEE00_0F00, true, 1), // CDP
        (0xEE1F_0F10, true, 1), // unmodelled c15
        (0xEE00_0F10, true, 1), // write to ID
        (0xEE17_0F10, true, 1), // unsupported read of c7
        (0xEC42_1F00, true, 0), // MCRR needs ARMv5TE
        (0xED90_0F00, true, 0), // LDC never asks
    ] {
        let (mut cpu, mut bus) = program(false, opcode);
        if privileged {
            cpu.switch_mode(Mode::Supervisor as u32);
        }
        cpu.state.r[0] = u32::MAX;
        let before = cpu.clone();
        cpu.step(&mut bus, Lines::default());
        let trap = bus.pending.take().unwrap();
        assert_eq!(
            trap,
            Trap {
                kind: TrapKind::Undefined,
                address: START,
                opcode,
            }
        );
        assert_eq!(cpu, before);
        assert!(bus.ram.log.is_empty());
        assert_eq!(bus.cp15, Registers::reset());
        assert_eq!(bus.effect, None);
        assert_eq!(bus.calls, calls);
        cpu.deliver(&mut bus, &trap);
        assert_eq!(cpu.mode(), Some(Mode::Undefined));
        assert_eq!(cpu.next_address(), 4);
        assert_eq!(bus.calls, calls);
        assert_eq!(bus.pending, None);
    }
}

#[test]
fn maintenance_effects_are_returned_to_the_machine() {
    let mut regs = Registers::reset();
    let request = |opcode| CoprocessorCall {
        opcode,
        sent: [0x2340, 0],
        privileged: true,
    };
    for (opcode, effect) in [
        (
            0xEE07_0F3A,
            Effect::CacheOperation {
                crm: 10,
                opcode2: 1,
                value: 0x2340,
            },
        ),
        (
            0xEE08_0F37,
            Effect::TlbOperation {
                crm: 7,
                opcode2: 1,
                value: 0x2340,
            },
        ),
    ] {
        assert_eq!(regs.access(request(opcode)), Some(([0; 2], effect)));
    }
    for opcode in [0xFE0D_0F10, 0xEE2D_0F10, 0xEE0D_0F11, 0xEC42_1F00] {
        assert_eq!(regs.access(request(opcode)), None);
    }
    assert_eq!(regs, Registers::reset());
    assert!(regs.access(request(0xEE01_0F10)).is_some());
    let control = 0x2340 | control::RECALLED_READ_AS_ONE;
    assert_eq!(
        regs.access(request(0xEE11_0F10)),
        Some(([control, 0], Effect::None))
    );
}

#[test]
fn table_walk_distinguishes_domain_and_subpage_permission_faults() {
    let mut regs = Registers::reset();
    regs.translation_base = 0x5ABC;
    regs.domain_access = 1 << 6; // domain 3, client
    regs.process_id = 0x0200_0000;
    let va = regs.remap(0x0012_3C56);
    let read = |address| match address {
        0x4084 => 0x8061,      // coarse table at 0x8000, domain 3
        0x808C => 0xABC0_0802, // small page, AP=10 for the last KiB
        _ => panic!("unexpected table read at {address:08x}"),
    };
    assert_eq!(
        mmu::translate(&regs, va, false, false, read),
        Ok(0xABC0_0C56)
    );
    let fault = mmu::translate(&regs, va, false, true, read).unwrap_err();
    assert_eq!(fault.status_word(), 0x3F);
    assert_eq!(mmu::translate(&regs, va, true, true, read), Ok(0xABC0_0C56));
    regs.domain_access = 0;
    let fault = mmu::translate(&regs, va, true, false, read).unwrap_err();
    assert_eq!(fault.status_word(), 0x3B);
    regs.domain_access = 3 << 6; // manager bypasses AP
    assert_eq!(
        mmu::translate(&regs, va, false, true, read),
        Ok(0xABC0_0C56)
    );
    assert_eq!(
        mmu::translate(&regs, va, false, true, |_| 0x5000_0062),
        Ok(0x5002_3C56)
    );
}

#[test]
fn fine_table_uses_the_page_size_and_reports_the_faulting_level() {
    let mut regs = Registers::reset();
    regs.domain_access = 1 << 4; // domain 2, client
    let va = 0x0038_8534;
    let walk = |first, second| {
        mmu::translate(&regs, va, false, true, |address| match address {
            0x000C => first,
            0x8884 => second, // fine table at 0x8000, entry 0x221
            _ => panic!("unexpected table read at {address:08x}"),
        })
    };
    let fine = 0x8043;
    // Large page, AP=11 only for the third 16 KiB subpage.
    assert_eq!(walk(fine, 0xABCD_0301), Ok(0xABCD_8534));
    // Tiny page, AP=11 for the whole KiB.
    assert_eq!(walk(fine, 0x1234_5833), Ok(0x1234_5934));
    assert_eq!(walk(0, 0).unwrap_err().status_word(), 0x05);
    assert_eq!(walk(fine, 0).unwrap_err().status_word(), 0x27);
}

#[test]
fn zero_ap_qualifies_reads_with_system_and_rom_bits_and_denies_writes() {
    for (bits, user, privileged) in [
        (0, false, false),
        (control::SYSTEM, false, true),
        (control::ROM, true, true),
        (control::SYSTEM | control::ROM, false, false), // reserved, U-5310
    ] {
        assert_eq!(mmu::permits(0, bits, false, false), user);
        assert_eq!(mmu::permits(0, bits, true, false), privileged);
        assert!(!mmu::permits(0, bits, false, true));
        assert!(!mmu::permits(0, bits, true, true));
    }
}

#[test]
fn cache_set_wrap_advances_the_tag() {
    assert_eq!((cache::set_of(31), cache::tag_of(31)), (0, 0));
    assert_eq!((cache::set_of(32), cache::tag_of(32)), (1, 0));
    assert_eq!((cache::set_of(255), cache::tag_of(255)), (7, 0));
    assert_eq!((cache::set_of(256), cache::tag_of(256)), (0, 1));
}
