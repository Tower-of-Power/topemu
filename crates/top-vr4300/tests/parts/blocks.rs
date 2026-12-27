// SPDX-License-Identifier: MPL-2.0
//! The decoder may be warm, empty or left over from a different machine.

use super::*;
use top_vr4300::{DecodedBlocks, Register};

/// Compare at every bus boundary, including the saved pending instruction.
/// Return the final part's result, excluding waits.
fn checked_step(cpu: &mut Cpu, ram: &mut Ram, blocks: &mut DecodedBlocks) -> Step {
    let mut exact = *cpu;
    let mut memory = ram.clone();
    loop {
        let part = cpu.part_with_blocks(ram, Some(blocks));
        assert_eq!(part, exact.part(&mut memory));
        assert_eq!(*cpu, exact);
        assert_eq!(ram.seen, memory.seen);
        assert_eq!(ram.bytes, memory.bytes);
        if let Part::End(step) = part {
            return step;
        }
    }
}

#[test]
fn generated_blocks_match_every_part_and_bus_request() {
    // Keep r2 and r3 pointing at conflicting data lines. Vary register
    // dependencies, loads, stores, integer and floating-point clocks.
    let mut seed = 0xfe12_305b_u32;
    let mut blocks = DecodedBlocks::default();
    for _ in 0..128 {
        let words: [u32; 8] = core::array::from_fn(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let source = 4 + (seed >> 16 & 7);
            let target = 4 + (seed >> 20 & 7);
            let base = 2 + (seed >> 24 & 1);
            let value = u16::try_from(seed & 0xffff).unwrap();
            let ram_offset = value & 0b1100;
            match seed >> 28 {
                0..=3 => imm(35, base, target, ram_offset), // LW
                4..=6 => imm(43, base, target, ram_offset), // SW
                7 => source << 21 | target << 16 | 0x19,    // MULTU
                8 => source << 21 | target << 16 | 0x1b,    // DIVU
                9 => 0x4600_0002,                           // MUL.S f0, f0, f0
                10 => 0x4000_4800 | target << 16,           // MFC0 Count
                11 => 0x4000_0800 | target << 16,           // MFC0 Random
                12 => imm(14, source, target, value),       // XORI
                _ => imm(9, source, target, value),         // ADDIU
            }
        });
        let (mut cpu, mut ram) = machine(CACHED, &words);
        cpu.cp0.status = status::CU1;
        cpu.registers.set(2, CACHED + 0x1000);
        cpu.registers.set(3, CACHED + 0x3000);
        for _ in 0..2 {
            cpu.registers.pc = CACHED;
            for _ in words {
                assert!(matches!(
                    checked_step(&mut cpu, &mut ram, &mut blocks),
                    Step::Done(_)
                ));
            }
        }
    }
}

#[test]
fn blocks_follow_cache_maintenance_and_restored_words() {
    let original = imm(13, 0, 7, 9); // ORI
    let (mut cpu, mut ram) = machine(CACHED, &[0, original]);
    let mut blocks = DecodedBlocks::default();
    cpu.registers.set(2, CACHED);
    let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
    let saved = cpu;
    // Another device changes RAM. A hit still sees the old word.
    ram.write(4, 4, u64::from(imm(15, 0, 7, 1))); // LUI
    let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
    assert_eq!(cpu.registers.get(7), 9);
    assert_eq!(ram.seen, [(Access::InstructionFill, 0)]);

    for (code, word, expected) in [
        (4, imm(15, 0, 7, 1), 0x1_0000), // Hit invalidate
        (0, imm(9, 0, 7, 7), 7),         // Index invalidate
        (5, imm(13, 0, 7, 3), 3),        // Explicit fill, same tag
    ] {
        ram.write(4, 4, u64::from(word));
        ram.write(0x1000, 4, u64::from(imm(47, 2, code << 2, 0)));
        cpu.registers.pc = UNCACHED + 0x1000;
        let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
        cpu.registers.pc = CACHED + 4;
        let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
        assert_eq!(cpu.registers.get(7), expected);
    }
    // Restore only the CPU. The model line and the host block now have
    // different words at the same address, without a new fetch request.
    cpu = saved;
    ram.seen.clear();
    let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
    assert_eq!(cpu.registers.get(7), 9);
    assert!(ram.seen.is_empty());
}

#[test]
fn blocks_obey_translation_and_tag_replacement() {
    let pc = 0x0dea_0000;
    let (mut cpu, mut ram) = machine(pc, &[imm(13, 0, 7, 1)]);
    ram.write(0x4000, 4, u64::from(imm(15, 0, 7, 2)));
    let mut blocks = DecodedBlocks::default();
    cpu.cp0.write(Register::EntryHi, pc);
    for (page, expected) in [(0, 1), (4, 0x2_0000), (0, 1)] {
        cpu.cp0.write(Register::EntryLo0, page << 6 | 3 << 3 | 7);
        cpu.cp0.write(Register::EntryLo1, 1);
        cpu.tlb.write_entry(10, &cpu.cp0);
        for _ in 0..2 {
            cpu.registers.pc = pc;
            let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
            assert_eq!(cpu.registers.get(7), expected);
        }
    }
    assert_eq!(ram.seen.len(), 3);
    cpu.cp0.write(Register::EntryLo0, 1);
    cpu.tlb.write_entry(10, &cpu.cp0);
    cpu.registers.pc = pc;
    assert_eq!(
        checked_step(&mut cpu, &mut ram, &mut blocks),
        Step::Exception(Exception::TlbLoad)
    );
    assert_eq!(cpu.cp0.bad_vaddr, pc);
}

#[test]
fn blocks_keep_interrupts_and_faults_precise_in_delay_slots() {
    let mut blocks = DecodedBlocks::default();
    for exception in [Exception::Interrupt, Exception::Syscall] {
        let (mut cpu, mut ram) = machine(CACHED, &[0, imm(4, 0, 0, 3), 0x0000_000c]);
        // Ten clocks to fetch and one each for the NOP and the branch.
        cpu.cp0.compare = 6;
        if exception == Exception::Interrupt {
            cpu.cp0.status = status::IE | cause::IP7;
        }
        for _ in 0..2 {
            assert_eq!(checked_step(&mut cpu, &mut ram, &mut blocks), Step::Done(1));
        }
        assert_eq!(cpu.registers.delay, Delay::Taken);
        assert_eq!(
            checked_step(&mut cpu, &mut ram, &mut blocks),
            Step::Exception(exception)
        );
        assert_eq!(cpu.cp0.epc, CACHED + 4);
        assert_ne!(cpu.cp0.cause & cause::BD, 0);
    }
}

#[test]
fn blocks_resume_the_load_after_a_dirty_write_back() {
    let (mut cpu, mut ram) = program();
    let mut blocks = DecodedBlocks::default();
    for _ in 0..3 {
        let _ = checked_step(&mut cpu, &mut ram, &mut blocks);
    }
    assert_eq!(ram.seen[2], (Access::DataWriteBack, 0x3450));
    assert_eq!(ram.seen[3], (Access::DataFill, 0x5450));
    assert_eq!(cpu.registers.pc, CACHED + 0x10);
}

#[test]
fn cached_permissions_change_without_refilling_the_line() {
    // The branch and its delay slot stay in a mapped page while the
    // operating mode changes. Reuse the same line after a fault too.
    let pc = 0x0dea_0000;
    let user = 2 << status::KSU_SHIFT;
    let reserved = Step::Exception(Exception::ReservedInstruction);
    let unusable = Step::Exception(Exception::CoprocessorUnusable);
    for (slot, enable, denied, unit) in [
        (0x6423_0001, status::UX, reserved, 0),  // DADDIU
        (0x4003_4800, status::CU0, unusable, 0), // MFC0 Count
        (0x4403_0000, status::CU1, unusable, 1), // MFC1
    ] {
        let (mut cpu, mut ram) = machine(pc, &[imm(4, 0, 0, 1), slot]);
        let mut blocks = DecodedBlocks::default();
        cpu.cp0.write(Register::EntryHi, pc);
        cpu.cp0.write(Register::EntryLo0, 3 << 3 | 7);
        cpu.cp0.write(Register::EntryLo1, 1);
        cpu.tlb.write_entry(10, &cpu.cp0);
        for bits in [user | enable, user, user | enable] {
            cpu.cp0.status = bits;
            cpu.registers.pc = pc;
            assert_eq!(checked_step(&mut cpu, &mut ram, &mut blocks), Step::Done(1));
            let before = cpu.registers.get(3);
            let step = checked_step(&mut cpu, &mut ram, &mut blocks);
            if bits == user {
                assert_eq!(step, denied);
                assert_eq!(cpu.registers.get(3), before);
                assert_eq!(cpu.cp0.epc, pc);
                assert_ne!(cpu.cp0.cause & cause::BD, 0);
                assert_eq!((cpu.cp0.cause & cause::CE) >> cause::CE_SHIFT, unit);
            } else {
                assert_eq!(step, Step::Done(1));
                assert_eq!(cpu.registers.pc, pc + 8);
            }
        }
        assert_eq!(ram.seen, [(Access::InstructionFill, 0)]);
    }
}
