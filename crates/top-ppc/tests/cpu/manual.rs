// SPDX-License-Identifier: MPL-2.0
//! Rules of the 603 manuals that a first version of the core had wrong.
//! Page numbers are in the crate header.

use top_ppc::exception::{ProgramCause, dsisr, isi, machine_check, tlb_miss};
use top_ppc::mmu::{PTE_C, PTE_G, PTE_I, PTE_R, PTE_W, SR_T, compare_word};
use top_ppc::reg::{hid0, msr, spr};
use top_ppc::{Exception, Step};

use super::{CODE, END, Machine, d, x};

pub(super) const EA: u32 = 0x2000_5010;
const VSID: u32 = 0x123;
const DATA: u32 = 0x1000;

const LWARX: u32 = 20;
const STWCX: u32 = 150;
const DCBST: u32 = 54;
const DCBF: u32 = 86;
const DCBTST: u32 = 246;
const DCBT: u32 = 278;
const ECIWX: u32 = 310;
const ECOWX: u32 = 438;
const DCBI: u32 = 470;
const ICBI: u32 = 982;
const DCBZ: u32 = 1014;

/// `op 3,0,r4` with `r4` holding [`EA`].
fn at_ea(extended: u32) -> u32 {
    x(extended, 3, 0, 4) | u32::from(extended == STWCX)
}

/// Segment 2 paged, data translation on. Physical page 1 holds the data.
fn paged() -> Machine {
    let mut m = Machine::with(&[(3, 0xCAFE), (4, EA)]);
    m.cpu.reg.sr[2] = VSID;
    m.cpu.reg.set_msr(msr::ME | msr::DR | msr::FP);
    m
}

pub(super) fn mapped(flags: u32) -> Machine {
    let mut m = paged();
    let entry = DATA | PTE_R | PTE_C | flags;
    m.cpu.dtlb.load(EA, false, compare_word(VSID, EA), entry);
    m
}

/// Segment 2 is a direct-store segment.
fn direct_store() -> Machine {
    let mut m = paged();
    m.cpu.reg.sr[2] = SR_T;
    m
}

fn dsi(cause: u32) -> Step {
    Step::Exception(Exception::Dsi {
        dar: EA,
        dsisr: cause,
    })
}

fn is_miss(step: Step, for_store: bool) -> bool {
    matches!(step, Step::Exception(Exception::TlbMiss(miss)) if miss.store == for_store)
}

#[test]
fn tlbia_is_an_illegal_instruction() {
    let illegal = Step::Exception(Exception::Program(ProgramCause::Illegal));
    assert_eq!(Machine::new().step(x(370, 0, 0, 0)), illegal);
}

#[test]
fn the_two_register_reads_are_the_same_instruction() {
    let field = |number: u32| (number & 31) << 16 | (number >> 5) << 11;
    for extended in [339, 371] {
        let read = |number| x(extended, 5, 0, 0) | field(number);
        let mut m = Machine::new();
        m.cpu.reg.tb = 0x1234_5678_9ABC_DEF0;
        m.cpu.reg.lr = 77;
        m.cpu.reg.set_msr(msr::ME | msr::PR);
        for (number, value) in [
            (spr::TBU_READ, 0x1234_5678),
            (spr::TBL_READ, 0x9ABC_DEF0),
            (spr::LR, 77),
        ] {
            m.run(read(number));
            assert_eq!(m.gpr(5), value, "{extended} {number}");
        }
        let privileged = Exception::Program(ProgramCause::Privileged);
        assert_eq!(m.step(read(spr::SRR0)), Step::Exception(privileged));
    }
}

#[test]
fn a_conditional_store_only_needs_a_reservation() {
    let mut m = Machine::with(&[(3, 0xCAFE), (4, DATA), (5, DATA + 0x100)]);
    m.run(x(LWARX, 6, 0, 4));
    m.run(x(STWCX, 3, 0, 5) | 1);
    assert_eq!((m.word(0x1100), m.cpu.reg.cr), (0xCAFE, 2 << 28));
    // Another device writes the 32-byte block, or the one next to it.
    for (address, stored) in [(DATA + 0x1F, 0), (DATA + 0x20, 0xCAFE), (DATA - 1, 0xCAFE)] {
        let mut m = Machine::with(&[(3, 0xCAFE), (4, DATA)]);
        m.run(x(LWARX, 6, 0, 4));
        m.cpu.snoop_write(address, 1);
        m.run(x(STWCX, 3, 0, 4) | 1);
        assert_eq!(m.word(0x1000), stored, "{address:x}");
    }
    // A longer write counts from its first block to its last.
    let mut m = Machine::with(&[(3, 0xCAFE), (4, DATA)]);
    m.run(x(LWARX, 6, 0, 4));
    m.cpu.snoop_write(DATA - 0x40, 0x100);
    assert!(!m.cpu.reg.reserve_valid);
}

#[test]
fn a_reservation_is_on_the_physical_address() {
    let mut m = mapped(2);
    m.run(at_ea(LWARX));
    m.cpu.snoop_write(DATA + 0x10, 4);
    assert!(!m.cpu.reg.reserve_valid);
}

#[test]
fn a_conditional_store_without_reservation_is_checked_like_a_store() {
    assert!(is_miss(paged().step(at_ea(STWCX)), true));
    let store = dsisr::PROTECTION | dsisr::STORE;
    assert_eq!(mapped(3).step(at_ea(STWCX)), dsi(store));
    let mut m = mapped(2);
    m.run(at_ea(STWCX));
    assert_eq!((m.word(0x1010), m.cpu.reg.cr), (0, 0));
}

#[test]
fn only_the_later_processor_reports_the_key() {
    let mut m = paged();
    m.cpu.reg.sr[2] |= 0x4000_0000;
    assert!(is_miss(m.step(d(32, 3, 4, 0)), false));
    // The value of the key is still in the segment register.
    assert_eq!(m.cpu.reg.srr1 & 0x0008_0000, 0);
    assert_eq!(m.cpu.reg.srr1 & tlb_miss::INSTRUCTION, 0);
}

#[test]
fn bus_errors() {
    let mut m = Machine::with(&[(4, END)]);
    let step = m.step(d(32, 3, 4, 0));
    assert_eq!(step, Step::Exception(Exception::MachineCheck));
    assert_eq!(m.cpu.reg.srr1, msr::ME | machine_check::TEA);
    // A fetch is repeated at once, so the second error stops the processor.
    let mut m = Machine::new();
    m.cpu.reg.pc = END;
    assert_eq!(m.cpu.run_instruction(&mut m.ram), Step::Checkstop);
}

#[test]
fn a_store_bus_error_does_not_update_the_base() {
    // The aligned store reaches the bus and reports TEA [1] p. 4-22.
    let mut m = Machine::with(&[(3, 0x1234_5678), (4, END - 4)]);
    assert_eq!(
        m.step(d(37, 3, 4, 4)), // stwu
        Step::Exception(Exception::MachineCheck)
    );
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0x200, CODE));
    assert_eq!(m.cpu.reg.srr1, msr::ME | machine_check::TEA);
    assert_eq!(m.gpr(4), END - 4);
}

#[test]
fn soft_reset_saves_the_next_pc_and_keeps_the_prefix_even_with_ee_clear() {
    // [8] table 4-10. No instruction at the interrupted PC can be fetched.
    for (ip, vector) in [(0, 0x100), (msr::IP, 0xFFF0_0100)] {
        let mut m = mapped(2);
        let dtlb = m.cpu.dtlb;
        let saved = ip | msr::ME | msr::RI | msr::DR | msr::PR;
        m.cpu.reg.set_msr(saved | msr::ILE);
        m.cpu.reg.pc = END;
        m.cpu.reg.hid0 = 0x0000_C000;
        m.cpu.reg.tb = 123;
        m.cpu.lines.set_soft_reset(true);
        m.cpu.lines.set_soft_reset(false);
        assert_eq!(
            m.cpu.step(&mut m.ram),
            Step::Exception(Exception::SystemReset)
        );
        let reg = &m.cpu.reg;
        assert_eq!((reg.pc, reg.srr0, reg.srr1), (vector, END, saved));
        assert_eq!(reg.msr, ip | msr::ME | msr::ILE | msr::LE);
        assert_eq!((reg.hid0, reg.tb, reg.gpr[3]), (0x4000, 123, 0xCAFE));
        assert_eq!(m.cpu.dtlb, dtlb);
    }
}

#[test]
fn soft_reset_precedes_enabled_interrupts_once_per_assertion() {
    let mut m = Machine::new();
    m.cpu.lines.system_management = true;
    m.cpu.lines.external = true;
    m.cpu.lines.decrementer = true;
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    m.cpu.reg.pc = CODE + 8;
    let reset = Step::Exception(Exception::SystemReset);
    let nop = 0x6000_0000;
    m.cpu.lines.set_soft_reset(true);
    assert_eq!(m.step(nop), reset);
    assert_eq!(m.cpu.reg.srr0, CODE + 8);
    m.cpu.lines.set_soft_reset(true);
    m.run(0x4C00_0064); // rfi while SRESET is still asserted
    assert_eq!(m.step(nop), Step::Exception(Exception::SystemManagement));
    assert!(m.cpu.lines.external && m.cpu.lines.decrementer);
    m.cpu.lines.set_soft_reset(false);
    m.cpu.lines.set_soft_reset(true);
    assert_eq!(m.step(nop), reset);
    assert_eq!(m.cpu.reg.srr0, 0x1400);
}

#[test]
fn system_management_is_level_sensitive_and_has_priority() {
    // The 603 samples SMI with EE set and ranks it above external and
    // decrementer interrupts [1] table 4-3, section 4.5.16.
    let mut m = Machine::new();
    m.cpu.lines.system_management = true;
    m.cpu.lines.external = true;
    m.cpu.reg.dec = 0;
    m.cpu.advance_timebase(1);
    let nop = 0x6000_0000;
    m.run(nop);
    let resume = m.cpu.reg.pc;
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    let smi = Step::Exception(Exception::SystemManagement);
    assert_eq!(m.step(nop), smi);
    assert_eq!((m.cpu.reg.srr0, m.cpu.reg.pc), (resume, 0x1400));
    assert_eq!(m.cpu.reg.msr & msr::EE, 0);
    m.run(nop); // The still-asserted line is masked in the handler.
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    assert_eq!(m.step(nop), smi);
    m.cpu.lines.system_management = false;
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    assert_eq!(m.step(nop), Step::Exception(Exception::External));
    m.run(0x4C00_0064); // rfi with INT still asserted
    assert_eq!(m.step(nop), Step::Exception(Exception::External));
    m.cpu.lines.external = false;
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    assert_eq!(m.step(nop), Step::Exception(Exception::Decrementer));
}

#[test]
fn cache_instructions_translate_their_address() {
    for (extended, for_store) in [
        (DCBST, false),
        (DCBF, false),
        (ICBI, false),
        (DCBI, true),
        (DCBZ, true),
    ] {
        let step = paged().step(at_ea(extended));
        assert!(is_miss(step, for_store), "{extended}: {step:?}");
        // No access at all with the key set and PP = 0.
        let mut m = mapped(0);
        m.cpu.reg.sr[2] |= 0x4000_0000;
        let kind = if for_store { dsisr::STORE } else { 0 };
        let expected = dsi(dsisr::PROTECTION | kind);
        assert_eq!(m.step(at_ea(extended)), expected, "{extended}");
        mapped(2).run(at_ea(extended));
    }
    // A touch loads the entry but never reports a protection violation.
    for extended in [DCBT, DCBTST] {
        assert!(is_miss(paged().step(at_ea(extended)), false));
        let mut m = mapped(0);
        m.cpu.reg.sr[2] |= 0x4000_0000;
        m.run(at_ea(extended));
    }
}

#[test]
fn guarded_memory_cannot_be_executed() {
    let expected = Step::Exception(Exception::Isi {
        srr1: isi::NO_EXECUTE,
    });
    let mut m = paged();
    m.cpu.reg.set_msr(msr::ME | msr::IR);
    m.cpu.reg.pc = EA;
    let compare = compare_word(VSID, EA);
    m.cpu
        .itlb
        .load(EA, false, compare, DATA | PTE_R | PTE_G | 2);
    assert_eq!(m.cpu.run_instruction(&mut m.ram), expected);
    assert_eq!(m.cpu.reg.srr0, EA);
    // The same through a block. A data access to it is allowed.
    let mut m = paged();
    m.cpu.reg.ibat[0] = [0x2000_0002, PTE_G | 2];
    m.cpu.reg.dbat[0] = [0x2000_0002, PTE_G | 2];
    m.cpu.reg.gpr[4] = 0x2000_1000;
    m.run(d(32, 3, 4, 0));
    m.cpu.reg.set_msr(msr::ME | msr::IR);
    m.cpu.reg.pc = 0x2000_1000;
    assert_eq!(m.cpu.run_instruction(&mut m.ram), expected);
}

#[test]
fn direct_store_segments() {
    // The bus protocol is not modelled, so a plain access is not guessed.
    for word in [d(32, 3, 4, 0), d(36, 3, 4, 0)] {
        let mut m = direct_store();
        assert!(matches!(m.step(word), Step::Unimplemented(_)));
        assert_eq!((m.cpu.reg.pc, m.gpr(3)), (CODE, 0xCAFE));
    }
    for (extended, kind) in [
        (LWARX, 0),
        (STWCX, dsisr::STORE),
        (ECIWX, 0),
        (ECOWX, dsisr::STORE),
    ] {
        let mut m = direct_store();
        m.cpu.reg.ear = 0x8000_0000;
        let expected = dsi(dsisr::WRONG_ACCESS | kind);
        assert_eq!(m.step(at_ea(extended)), expected, "{extended}");
    }
    for extended in [DCBT, DCBTST, DCBF, DCBI, DCBST, DCBZ, ICBI] {
        direct_store().run(at_ea(extended));
    }
    let step = direct_store().step(d(50, 3, 4, 0)); // lfd
    assert!(matches!(
        step,
        Step::Exception(Exception::Alignment { dar: EA, .. })
    ));
    // A block that matches hides the segment.
    let mut m = direct_store();
    m.cpu.reg.dbat[0] = [0x2000_0002, 2];
    m.cpu.reg.gpr[4] = 0x2000_1000;
    m.run(d(36, 3, 4, 0));
    assert_eq!(m.word(0x1000), 0xCAFE);
}

#[test]
fn external_control_needs_its_enable_bit() {
    for (extended, kind) in [(ECIWX, 0), (ECOWX, dsisr::STORE)] {
        let expected = dsi(dsisr::EXTERNAL_CONTROL | kind);
        assert_eq!(mapped(2).step(at_ea(extended)), expected);
        // The transfer to the device is not modelled.
        let mut m = mapped(2);
        m.cpu.reg.ear = 0x8000_0000;
        assert!(matches!(m.step(at_ea(extended)), Step::Unimplemented(_)));
    }
}

#[test]
fn the_external_access_register_has_five_bits() {
    let mut m = Machine::with(&[(3, u32::MAX)]);
    m.run(x(467, 3, 0, 0) | (spr::EAR & 31) << 16 | (spr::EAR >> 5) << 11);
    assert_eq!(m.cpu.reg.ear, 0x8000_000F);
}

#[test]
fn writing_the_decrementer_can_request_its_exception() {
    for (old, new, request) in [
        (5, 0x8000_0000, true),
        (0x8000_0000, u32::MAX, false),
        (u32::MAX, 5, false),
    ] {
        let mut m = Machine::with(&[(3, new)]);
        m.cpu.reg.dec = old;
        m.run(x(467, 3, 0, 0) | spr::DEC << 16);
        assert_eq!(m.cpu.lines.decrementer, request, "{old:x} -> {new:x}");
    }
    // Counting: a request when bit 0 goes from 0 to 1, also over a long run.
    for (old, ticks, request) in [
        (0, 1, true),
        (u32::MAX, 0x7FFF_FFFF, false),
        (u32::MAX, 0x8000_0000, false),
        (u32::MAX, 0x1_0000_0000, true),
    ] {
        let mut m = Machine::new();
        m.cpu.reg.dec = old;
        m.cpu.advance_timebase(ticks);
        assert_eq!(m.cpu.lines.decrementer, request, "{old:x} - {ticks:x}");
    }
}

#[test]
fn a_masked_decrementer_request_waits() {
    let mut m = Machine::with(&[(3, 0x8000_0000)]);
    m.cpu.reg.dec = 5;
    m.run(x(467, 3, 0, 0) | spr::DEC << 16);
    m.run(0x6000_0000);
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    let next = m.cpu.reg.pc;
    let step = m.step(0x6000_0000);
    assert_eq!(step, Step::Exception(Exception::Decrementer));
    assert_eq!((m.cpu.reg.pc, m.cpu.reg.srr0), (0x900, next));
    // One request, one exception.
    m.cpu.reg.set_msr(msr::ME | msr::EE);
    m.run(0x6000_0000);
}

#[test]
fn the_time_base_wraps_and_is_written_by_halves() {
    let write = |number: u32| x(467, 3, 0, 0) | (number & 31) << 16 | (number >> 5) << 11;
    let mut m = Machine::with(&[(3, u32::MAX)]);
    m.run(write(spr::TBL_WRITE));
    assert_eq!(m.cpu.reg.tb, 0xFFFF_FFFF);
    m.cpu.advance_timebase(1);
    assert_eq!(m.cpu.reg.tb, 0x1_0000_0000);
    m.run(write(spr::TBU_WRITE));
    m.run(write(spr::TBL_WRITE));
    m.cpu.advance_timebase(2);
    assert_eq!(m.cpu.reg.tb, 1);
}

#[test]
fn operands_that_must_be_aligned() {
    let r4 = 0x1002;
    // Word, DAR and DSISR, computed from the instruction by hand.
    for (word, dar, fields) in [
        (d(46, 30, 4, 0), r4 + 4, 0x1C00 | 30 << 5 | 4), // lmw
        (d(47, 30, 4, 0), r4 + 4, 0x5C00 | 30 << 5 | 4), // stmw
        (d(48, 3, 4, 0), r4, 0x2000 | 3 << 5 | 4),       // lfs
        (d(55, 3, 4, 0), r4, 0x6C00 | 3 << 5 | 4),       // stfdu
        (x(LWARX, 3, 0, 4), r4, 3 << 5),
        (x(STWCX, 3, 0, 4) | 1, r4, 0x1_0800 | 3 << 5),
        (x(983, 3, 0, 4), r4, 0x1_BC00 | 3 << 5), // stfiwx
    ] {
        let mut m = Machine::with(&[(4, r4)]);
        m.cpu.reg.set_msr(msr::ME | msr::FP);
        let expected = Exception::Alignment { dar, dsisr: fields };
        assert_eq!(m.step(word), Step::Exception(expected), "{word:08x}");
        assert_eq!((m.cpu.reg.pc, m.gpr(4)), (0x600, r4));
    }
    // Integer accesses are split; a double needs word alignment only.
    let mut m = Machine::with(&[(4, r4)]);
    m.cpu.reg.set_msr(msr::ME | msr::FP);
    m.run(d(32, 3, 4, 0));
    m.run(d(50, 3, 4, 2));
    // With page translation a double cannot cross into the next page.
    let mut m = mapped(2);
    let last = (EA & !0xFFF) + 0xFFC;
    m.cpu.reg.gpr[4] = last;
    let step = m.step(d(50, 3, 4, 0));
    assert!(matches!(
        step,
        Step::Exception(Exception::Alignment { dar, .. }) if dar == last
    ));
}

#[test]
fn clearing_a_block_needs_a_writable_cache() {
    let aligned = |m: &mut Machine| {
        let step = m.step(at_ea(DCBZ));
        assert!(
            matches!(step, Step::Exception(Exception::Alignment { dar: EA, dsisr })
                if dsisr >> 10 == 0b101_1111),
            "{step:?}"
        );
    };
    for flag in [PTE_W, PTE_I] {
        aligned(&mut mapped(flag | 2));
    }
    let mut m = mapped(2);
    m.cpu.reg.dbat[1] = [0x2000_0002, PTE_I | 2];
    aligned(&mut m);
    let mut m = mapped(2);
    m.cpu.reg.hid0 = hid0::DLOCK;
    aligned(&mut m);
    // The attribute comes before the protection and the changed bit.
    let mut m = paged();
    let entry = DATA | PTE_R | PTE_I | 3;
    m.cpu.dtlb.load(EA, false, compare_word(VSID, EA), entry);
    aligned(&mut m);
    // A miss comes first.
    assert!(is_miss(paged().step(at_ea(DCBZ)), true));
}
