// SPDX-License-Identifier: MPL-2.0
//! Exceptions, block translation, and the software-loaded TLBs.

use top_ppc::exception::{ProgramCause, TlbMiss, machine_check, program, tlb_miss};
use top_ppc::mmu::{
    PTE_C, PTE_R, Permission, bat_lookup, compare_word, page_permission, primary_hash, pteg_address,
};
use top_ppc::reg::{Registers, msr, spr};
use top_ppc::{Exception, Op, Step};

use super::{CODE, Machine, d, x};

#[test]
fn every_exception_enters_its_vector() {
    let miss = |instruction, store| {
        Exception::TlbMiss(TlbMiss {
            instruction,
            store,
            way: true,
        })
    };
    let marks = tlb_miss::WAY | 0x5000_0000;
    let program_cause = Exception::Program(ProgramCause::Illegal);
    let isi = Exception::Isi { srr1: 0x0800_0000 };
    let dsi = Exception::Dsi {
        dar: 0x1234,
        dsisr: 0x0A00_0000,
    };
    let alignment = Exception::Alignment {
        dar: 0x1234,
        dsisr: 0x0A00_0000,
    };
    let program = Exception::Program;
    let old = msr::ME | msr::IP | msr::EE | msr::PR | msr::FP | msr::IR | msr::DR | msr::RI;
    let next = msr::ME | msr::IP;
    for (exception, vector, cause, state) in [
        (Exception::SystemReset, 0x100, 0, next),
        (Exception::MachineCheck, 0x200, machine_check::TEA, msr::IP),
        (dsi, 0x300, 0, next),
        (isi, 0x400, 0x0800_0000, next),
        (Exception::External, 0x500, 0, next),
        (alignment, 0x600, 0, next),
        (program_cause, 0x700, program::ILLEGAL, next),
        (program(ProgramCause::Trap), 0x700, program::TRAP, next),
        (
            program(ProgramCause::Privileged),
            0x700,
            program::PRIVILEGED,
            next,
        ),
        (
            program(ProgramCause::FloatingPoint),
            0x700,
            program::FLOATING_POINT,
            next,
        ),
        (Exception::FpUnavailable, 0x800, 0, next),
        (Exception::Decrementer, 0x900, 0, next),
        (Exception::SystemCall, 0xC00, 0, next),
        (Exception::Trace, 0xD00, 0, next),
        (
            miss(true, false),
            0x1000,
            marks | tlb_miss::INSTRUCTION,
            next | msr::TGPR,
        ),
        (miss(false, false), 0x1100, marks, next | msr::TGPR),
        (
            miss(false, true),
            0x1200,
            marks | tlb_miss::STORE,
            next | msr::TGPR,
        ),
        (Exception::InstructionBreakpoint, 0x1300, 0, next),
        (Exception::SystemManagement, 0x1400, 0, next),
    ] {
        let mut reg = Registers::reset();
        reg.set_msr(old);
        reg.cr = 0x5000_0000;
        exception.enter(&mut reg, 0x4444);
        assert_eq!(reg.pc, 0xFFF0_0000 | vector, "{exception:?}");
        assert_eq!(reg.srr0, 0x4444);
        assert_eq!(reg.srr1, old | cause, "{exception:?}");
        assert_eq!(reg.msr, state, "{exception:?}");
        let data = if exception == dsi || exception == alignment {
            (0x1234, 0x0A00_0000)
        } else {
            (0, 0)
        };
        assert_eq!((reg.dar, reg.dsisr), data);
    }
}

#[test]
fn return_from_interrupt_restores_the_saved_state() {
    let state = msr::ME | msr::EE | msr::PR | msr::FP | msr::RI;
    let mut m = Machine::new();
    m.cpu.reg.srr0 = 0x203;
    m.cpu.reg.srr1 = state | 0x000A_0000;
    m.run(0x4C00_0064);
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.msr), (0x200, state));
}

#[test]
fn interrupts_wait_for_the_enable_bit() {
    let mut m = Machine::new();
    m.cpu.lines.external = true;
    // One step past zero requests the decrementer exception.
    m.cpu.reg.dec = 3;
    m.cpu.advance_timebase(3);
    assert!(!m.cpu.lines.decrementer);
    m.cpu.advance_timebase(1);
    assert!(m.cpu.lines.decrementer);
    m.run(0x6000_0000);
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    let pc = m.cpu.reg.pc;
    // The external interrupt is a level; the decrementer is taken once.
    assert_eq!(m.step(0x6000_0000), Step::Exception(Exception::External));
    assert_eq!((m.cpu.reg.srr0, m.cpu.reg.pc), (pc, 0x500));
    m.cpu.lines.external = false;
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    assert_eq!(m.step(0x6000_0000), Step::Exception(Exception::Decrementer));
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    m.run(0x6000_0000);
}

#[test]
fn block_translation() {
    let none = [0; 2];
    // 128 KiB at 0x40020000, supervisor only, read and write.
    let small = [0x4002_0002, 0x0066_0002];
    let bats = [none, none, none, small];
    let hit = bat_lookup(&bats, 0x4003_FFFC, true).expect("inside the block");
    assert_eq!(hit.physical, 0x0067_FFFC);
    assert_eq!(hit.permission, Permission::ReadWrite);
    assert!(bat_lookup(&bats, 0x4004_0000, true).is_none());
    assert!(bat_lookup(&bats, 0x4001_FFFF, true).is_none());
    assert!(bat_lookup(&bats, 0x4003_FFFC, false).is_none());
    // 256 MiB at 0x80000000, user only.
    for (pp, permission) in [
        (0, Permission::None),
        (1, Permission::ReadOnly),
        (2, Permission::ReadWrite),
        (3, Permission::ReadOnly),
    ] {
        let bats = [[0x8000_1FFD, 0x1000_0000 | pp], none, none, none];
        let hit = bat_lookup(&bats, 0x8FFF_FFFF, false).expect("inside the block");
        assert_eq!((hit.physical, hit.permission), (0x1FFF_FFFF, permission));
        assert!(bat_lookup(&bats, 0x9000_0000, false).is_none());
        assert!(bat_lookup(&bats, 0x8000_0000, true).is_none());
    }
}

#[test]
fn page_protection() {
    use Permission::{None, ReadOnly, ReadWrite};
    let without_key = [ReadWrite, ReadWrite, ReadWrite, ReadOnly];
    let with_key = [None, ReadOnly, ReadWrite, ReadOnly];
    for pp in 0..4 {
        assert_eq!(page_permission(false, pp), without_key[pp as usize]);
        assert_eq!(page_permission(true, pp), with_key[pp as usize]);
    }
}

#[test]
fn hash_addresses_and_compare_word() {
    let (vsid, ea, sdr1) = (0x00AB_CDEF, 0x0C34_5678, 0x00F0_0003);
    let hash = primary_hash(vsid, ea);
    assert_eq!(hash, 0x3_0EAA);
    assert_eq!(pteg_address(sdr1, hash), 0x00F3_AA80);
    assert_eq!(pteg_address(sdr1, !hash & 0x7_FFFF), 0x00F0_5540);
    assert_eq!(compare_word(vsid, ea), 0xD5E6_F7B0);
}

/// Physical page 3 mapped at effective page 0x20005 of segment 2.
const EA: u32 = 0x2000_5010;
const VSID: u32 = 0x123;
const TABLE: u32 = 0x1_0000;

fn paged() -> Machine {
    let mut m = Machine::sized(0x2_0000);
    m.cpu.reg.sdr1 = TABLE;
    m.cpu.reg.sr[2] = 0x2000_0000 | VSID;
    m.cpu.reg.set_msr(msr::ME | msr::DR);
    m.cpu.reg.gpr[4] = EA;
    m
}

#[test]
fn a_miss_reports_what_the_handler_needs() {
    let miss = |store| {
        Step::Exception(Exception::TlbMiss(TlbMiss {
            instruction: false,
            store,
            way: false,
        }))
    };
    let mut m = paged();
    assert_eq!(m.step(d(32, 3, 4, 0)), miss(false));
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0x1100, CODE));
    assert_eq!(m.cpu.reg.dmiss, EA);
    assert_eq!(m.cpu.reg.dcmp, compare_word(VSID, EA));
    let hash = primary_hash(VSID, EA);
    assert_eq!(m.cpu.reg.hash1, pteg_address(TABLE, hash));
    assert_eq!(m.cpu.reg.hash2, pteg_address(TABLE, !hash & 0x7_FFFF));
    let mut m = paged();
    m.cpu.reg.set_msr(msr::ME | msr::DR | msr::PR);
    assert_eq!(m.step(d(36, 3, 4, 0)), miss(true));
    assert_eq!(m.cpu.reg.pc, 0x1200);
    // An instruction fetch has its own registers.
    let mut m = paged();
    m.cpu.reg.set_msr(msr::ME | msr::IR);
    m.cpu.reg.pc = EA;
    let step = m.cpu.run_instruction(&mut m.ram);
    assert!(matches!(
        step,
        Step::Exception(Exception::TlbMiss(TlbMiss {
            instruction: true,
            ..
        }))
    ));
    assert_eq!((m.cpu.reg.imiss, m.cpu.reg.pc), (EA, 0x1000));
}

/// Runs a load that misses. The handler is guest code: it searches the
/// primary group, loads the entry and returns to the load.
#[test]
fn a_guest_handler_refills_the_tlb() {
    let field = |number: u32| (number & 31) << 16 | (number >> 5) << 11;
    let from = |number, to| x(339, to, 0, 0) | field(number);
    let handler = [
        from(spr::HASH1, 2),
        from(spr::DCMP, 3),
        d(14, 2, 2, 0xFFF8), // addi r2,r2,-8
        d(33, 1, 2, 8),      // lwzu r1,8(r2)
        x(0, 0, 1, 3),       // cmpw r1,r3
        0x4082_FFF8,         // bne .-8
        d(32, 1, 2, 4),      // lwz r1,4(r2)
        x(467, 1, 0, 0) | field(spr::RPA),
        from(spr::SRR1, 1),
        x(144, 1, 0, 0) | 0x80 << 12, // mtcrf 0x80,r1
        from(spr::DMISS, 0),
        x(978, 0, 0, 0), // tlbld r0
        0x4C00_0064,     // rfi
    ];
    let mut m = paged();
    let mut put = |at: usize, word: u32| {
        m.ram.0[at..at + 4].copy_from_slice(&word.to_be_bytes());
    };
    for (index, word) in handler.into_iter().enumerate() {
        put(0x1100 + 4 * index, word);
    }
    // The entry is the second of its group.
    let group = pteg_address(TABLE, primary_hash(VSID, EA)) as usize;
    put(group + 8, compare_word(VSID, EA));
    put(group + 12, 0x3000 | PTE_R | 2);
    put(0x3010, 0xFEED_F00D);
    put(CODE as usize, d(32, 5, 4, 0)); // lwz r5,0(r4)
    put(CODE as usize + 4, d(36, 5, 4, 0)); // stw r5,0(r4)
    m.cpu.reg.gpr[..4].copy_from_slice(&[10, 11, 12, 13]);
    m.cpu.reg.cr = 0x8000_0001;
    let mut steps = 0;
    while m.cpu.reg.pc != CODE + 4 {
        m.cpu.run_instruction(&mut m.ram);
        steps += 1;
        assert!(steps < 40, "pc {:x}", m.cpu.reg.pc);
    }
    assert_eq!(m.gpr(5), 0xFEED_F00D);
    // The handler used the temporary registers and restored CR0.
    assert_eq!(m.cpu.reg.gpr[..4], [10, 11, 12, 13]);
    assert_eq!(m.cpu.reg.cr, 0x8000_0001);
    assert_eq!(m.cpu.reg.msr, msr::ME | msr::DR);

    // The changed bit is clear, so the store goes to the store handler.
    let step = m.cpu.run_instruction(&mut m.ram);
    let Step::Exception(Exception::TlbMiss(miss)) = step else {
        panic!("{step:?}");
    };
    assert!(miss.store && !miss.instruction);
    assert_eq!(m.cpu.reg.pc, 0x1200);
    // Software sets the bit, reloads the entry, and the store passes.
    m.cpu.dtlb.load(
        EA,
        false,
        compare_word(VSID, EA),
        0x3000 | PTE_R | PTE_C | 2,
    );
    m.cpu.reg.set_msr(msr::ME | msr::DR);
    m.cpu.reg.pc = CODE + 4;
    m.cpu.reg.gpr[5] = 7;
    assert!(matches!(
        m.cpu.run_instruction(&mut m.ram),
        Step::Executed(_)
    ));
    assert_eq!(m.word(0x3010), 7);
    // tlbie drops the entry.
    m.cpu.dtlb.invalidate(EA);
    m.cpu.reg.pc = CODE;
    assert!(matches!(
        m.cpu.run_instruction(&mut m.ram),
        Step::Exception(Exception::TlbMiss(_))
    ));
}

#[test]
fn protected_pages_raise_the_data_access_exception() {
    let mut m = paged();
    m.cpu.dtlb.load(
        EA,
        false,
        compare_word(VSID, EA),
        0x3000 | PTE_R | PTE_C | 3,
    );
    let dsisr = 0x0A00_0000;
    let dsi = Exception::Dsi { dar: EA, dsisr };
    assert_eq!(m.step(d(36, 3, 4, 0)), Step::Exception(dsi));
    assert_eq!((m.cpu.reg.dar, m.cpu.reg.dsisr), (EA, dsisr));
    assert_eq!(m.cpu.reg.pc, 0x300);
    // Kp applies in user state, Ks in supervisor state.
    let mut m = paged();
    m.cpu
        .dtlb
        .load(EA, false, compare_word(VSID, EA), 0x3000 | PTE_R);
    m.run(d(32, 3, 4, 0));
    m.cpu.reg.set_msr(msr::ME | msr::DR | msr::PR);
    let dsisr = 0x0800_0000;
    let dsi = Exception::Dsi { dar: EA, dsisr };
    assert_eq!(m.step(d(32, 3, 4, 0)), Step::Exception(dsi));
}

/// Every key and protection value, for loads, stores and fetches, in both
/// states \[2] table 7-18.
#[test]
fn page_protection_applies_to_each_access() {
    // (key, PP, load allowed, store allowed)
    let table = [
        (false, 0, true, true),
        (false, 1, true, true),
        (false, 2, true, true),
        (false, 3, true, false),
        (true, 0, false, false),
        (true, 1, true, false),
        (true, 2, true, true),
        (true, 3, true, false),
    ];
    for (key, pp, load, store) in table {
        for user in [false, true] {
            // Only the key of the current state is set, or only the other.
            let bit = if key == user {
                0x2000_0000
            } else {
                0x4000_0000
            };
            let privilege = if user { msr::PR } else { 0 };
            let entry = 0x1000 | PTE_R | PTE_C | pp;
            let machine = |translate| {
                let mut m = Machine::with(&[(3, 0xCAFE), (4, EA)]);
                m.cpu.reg.sr[2] = bit | VSID;
                m.cpu.reg.set_msr(msr::ME | translate | privilege);
                m.cpu.dtlb.load(EA, false, compare_word(VSID, EA), entry);
                m.cpu.itlb.load(EA, false, compare_word(VSID, EA), entry);
                m
            };
            for (opcode, allowed, dsisr) in [(32, load, 0x0800_0000), (36, store, 0x0A00_0000)] {
                let mut m = machine(msr::DR);
                let step = m.step(d(opcode, 3, 4, 0));
                let expected = if allowed {
                    Step::Executed(if opcode == 32 { Op::Lwz } else { Op::Stw })
                } else {
                    Step::Exception(Exception::Dsi { dar: EA, dsisr })
                };
                assert_eq!(step, expected, "{key} {pp} {user} {opcode}");
                let kept = opcode == 32 || !allowed;
                assert_eq!(m.word(0x1010), if kept { 0 } else { 0xCAFE });
            }
            let mut m = machine(msr::IR);
            m.ram.0[0x1010..0x1014].copy_from_slice(&0x6000_0000_u32.to_be_bytes());
            m.cpu.reg.pc = EA;
            let expected = if load {
                Step::Executed(Op::Ori)
            } else {
                Step::Exception(Exception::Isi { srr1: 0x0800_0000 })
            };
            assert_eq!(
                m.cpu.run_instruction(&mut m.ram),
                expected,
                "{key} {pp} {user}"
            );
        }
    }
}
