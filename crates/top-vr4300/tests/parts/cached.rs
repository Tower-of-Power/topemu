// SPDX-License-Identifier: MPL-2.0
//! One instruction without a port against the ordinary one-request part.

use super::*;

/// Fill one instruction line and one data line. Leave a load interlock.
fn warm() -> (Cpu, Ram) {
    let (mut cpu, mut ram) = machine(CACHED, &[imm(35, 2, 3, 0)]);
    cpu.registers.set(2, CACHED + 0x1000);
    ram.bytes[0x1000..0x1010].copy_from_slice(&[
        0x81, 2, 0x83, 4, 0x85, 6, 0x87, 8, 0x89, 10, 0x8b, 12, 0x8d, 14, 0x8f, 16,
    ]);
    assert_eq!(cpu.step(&mut ram), Step::Done(21));
    cpu.registers.pc = CACHED;
    ram.seen.clear();
    (cpu, ram)
}

fn hit(cpu: &mut Cpu, ram: &mut Ram, word: u32) {
    // The last word uses the low half of the last pair on the warm line.
    cpu.registers.pc = CACHED + 28;
    cpu.instructions.data[3] = u64::from(word);
    let mut model = *cpu;
    let clocks = cpu
        .try_cached_instruction()
        .expect("a resident instruction");
    assert_eq!(model.part(ram), Part::End(Step::Done(clocks)), "{word:08x}");
    assert!(ram.seen.is_empty());
    assert_eq!(*cpu, model, "{word:08x}");
}

fn refused(cpu: &mut Cpu) {
    let before = *cpu;
    assert_eq!(cpu.try_cached_instruction(), None);
    assert_eq!(*cpu, before);
}

#[test]
fn cached_integer_units_match_with_load_and_delay_hazards() {
    let (start, mut ram) = warm();
    for word in [
        0x2463_0001, // ADDIU
        0x0062_2826, // XOR
        0x0003_28c0, // SLL
        0x0062_0019, // MULTU
        0x0000_3812, // MFLO
        0x0060_0034, // TEQ r3, r0 (does not fire)
        0x0401_fffe, // BGEZ taken
        0x1060_0002, // BEQ untaken
        0x5060_0002, // BEQL annuls the slot
        0x0c00_0010, // JAL
        0x400a_4800, // MFC0 Count
        0x402a_0800, // DMFC0 Random
    ] {
        for delay in [Delay::None, Delay::Taken, Delay::NotTaken] {
            let mut cpu = start;
            cpu.registers.delay = delay;
            cpu.registers.branch_target = CACHED + 0x204;
            cpu.cp0.count_phase = true;
            cpu.cp0.compare = cpu.cp0.count.wrapping_add(1);
            hit(&mut cpu, &mut ram, word);
        }
    }
}

#[test]
fn cached_cop1_branches_follow_the_live_condition_and_enable() {
    let (start, mut ram) = warm();
    for kind in 0..4 {
        let word = imm(17, 8, kind, 2);
        for condition in [0, 1 << 23] {
            let mut cpu = start;
            cpu.registers.fcr31 = condition;
            cpu.instructions.data[0] = u64::from(word) << 32;
            refused(&mut cpu);
            cpu.cp0.status = status::CU1;
            hit(&mut cpu, &mut ram, word);
        }
    }

    // Enabling COP1 still leaves its memory and arithmetic units on the model.
    for word in [0xc443_0000_u32, 0xe443_0000, 0x4600_0000] {
        let mut cpu = start;
        cpu.cp0.status = status::CU1;
        cpu.instructions.data[0] = u64::from(word) << 32;
        refused(&mut cpu);
    }
}

#[test]
fn every_aligned_lane_matches_including_the_store_interlock() {
    let (start, mut ram) = warm();
    for (bytes, store, signed, unsigned) in [
        (1, 40, 32, 36),
        (2, 41, 33, 37),
        (4, 43, 35, 39),
        (8, 63, 55, 55),
    ] {
        for offset in (0..16).step_by(bytes) {
            let mut cpu = start;
            cpu.registers.set(5, 0xfedc_ba98_89ab_cdef);
            for row in [store, signed, unsigned] {
                let target = if row == store { 5 } else { 6 };
                hit(&mut cpu, &mut ram, imm(row, 2, target, offset));
            }
        }
    }
}

#[test]
fn misses_waits_and_faults_leave_the_part_intact() {
    let (mut cpu, mut ram) = program();
    refused(&mut cpu); // Empty instruction cache.
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    refused(&mut cpu); // Pending fetch.
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(11)));
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(1)));
    refused(&mut cpu); // Dirty replacement in the delay slot.
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    refused(&mut cpu); // Pending fill after write-back.

    let (start, _) = warm();
    for word in [
        0x2063_0001_u32, // ADDI overflowing
        0x0063_0034,     // TEQ trapping
        0x4200_0018,     // ERET
        0x0000_000c,     // SYSCALL
        0x7000_0000,     // reserved primary opcode
        0x4083_6000,     // MTC0 Status
        0xbc40_0000,     // CACHE
        0x8c43_0002,     // unaligned LW
        0xac43_0001,     // unaligned SW
        0xc043_0000,     // LL
        0xe043_0000,     // SC
        0x8843_0001,     // LWL
        0xb843_0001,     // SWR
        0xac43_2000,     // data tag miss
    ] {
        let mut cpu = start;
        cpu.registers.set(3, 0x7fff_ffff);
        cpu.instructions.data[0] = u64::from(word) << 32;
        refused(&mut cpu);
    }
    for pc in [CACHED + 1, CACHED + 0x4000, UNCACHED, 0x8000_0000] {
        let mut cpu = start;
        cpu.registers.pc = pc;
        refused(&mut cpu);
    }
    let mut cpu = start;
    cpu.registers.set(3, 0x7fff_ffff_ffff_ffff);
    cpu.instructions.data[0] = 0x6063_0001_0000_0000; // DADDI overflowing
    refused(&mut cpu);
    cpu = start;
    cpu.cp0.config = 2;
    refused(&mut cpu);
    cpu = start;
    cpu.cp0.status = 2 << status::KSU_SHIFT;
    refused(&mut cpu);
    cpu = start;
    cpu.cp0.status = status::IE | cause::IP7;
    cpu.cp0.cause |= cause::IP7;
    refused(&mut cpu);
    cpu = start;
    cpu.registers.set(2, UNCACHED + 0x1000);
    refused(&mut cpu);
}
