// SPDX-License-Identifier: MPL-2.0

use top_x86::CF;

use super::super::Step;
use super::super::bench::{Bench, CODE, DATA, STACK, START};
use super::*;
use crate::regs::{CR0_PE, FLAGS_ONES, IOPL, TF, VM, gpr};

/// Run an instruction that calls an interrupt procedure.
fn calls(code: &[u8], vector: u8) {
    let mut b = Bench::new(code);
    b.r.eflags |= OF;
    let before = b.r;
    let next = START + code.len() as u32;
    assert_eq!(b.step(), Step::Interrupt { vector, next });
    assert_eq!((b.r, b.ram.accesses), (before, 0));
}

#[test]
fn software_interrupts_return_to_the_next_instruction() {
    calls(&[0xcc], 3);
    calls(&[0xcd, 0x21], 0x21);
    calls(&[0xcd, 0xff], 0xff);
    calls(&[0xce], 4);
    calls(&[0xf1], 1);
}

#[test]
fn into_without_overflow_does_nothing() {
    let mut b = Bench::new(&[0xce]);
    b.done();
    assert_eq!((b.r.eip, b.ram.accesses), (START + 1, 0));
}

/// `BOUND EAX, [0]` with the bounds in memory.
fn bound(width: Width, index: u32, lower: u32, upper: u32) -> Bench {
    let code: &[u8] = match width {
        Width::Dword => &[0x66, 0x62, 0x06, 0x00, 0x00],
        _ => &[0x62, 0x06, 0x00, 0x00],
    };
    let mut b = Bench::new(code);
    b.r.gpr[gpr::EAX] = index;
    b.poke(DATA, 0, lower, width);
    b.poke(DATA, width.bytes(), upper, width);
    b
}

#[test]
fn bound_compares_signed_and_includes_both_ends() {
    // The high half of the register does not count for a word.
    for (width, high, minus) in [
        (Width::Word, 0x7fff_0000, 0xffff),
        (Width::Dword, 0, u32::MAX),
    ] {
        for index in [minus, 0, 5] {
            let mut b = bound(width, high | index, minus, 5);
            let next = START + if width == Width::Word { 4 } else { 5 };
            b.done();
            assert_eq!(b.r.eip, next);
        }
        for index in [minus - 1, 6] {
            bound(width, high | index, minus, 5).faults(Exception::Bounds);
        }
    }
}

#[test]
fn bound_reads_the_lower_bound_before_it_checks_the_upper() {
    let mut b = Bench::new(&[0x62, 0x06, 0xfd, 0xff]);
    b.faults(Exception::GeneralProtection);
    assert_eq!(b.ram.accesses, 2);
    let mut b = Bench::new(&[0x36, 0x62, 0x06, 0xfd, 0xff]);
    b.faults(Exception::Stack);
    // A 16-bit address wraps between the bounds.
    let mut b = Bench::new(&[0x62, 0x06, 0xfe, 0xff]);
    b.poke(DATA, 0xfffe, 3, Width::Word);
    b.poke(DATA, 0, 5, Width::Word);
    b.r.gpr[gpr::EAX] = 4;
    b.done();
    // So does a 32-bit address, past the last byte of a 4 GiB segment.
    let mut b = Bench::new(&[0x67, 0x62, 0x05, 0xfe, 0xff, 0xff, 0xff]);
    b.r.seg[Seg::Ds as usize].limit = u32::MAX;
    let before = (u32::from(DATA) << 4) - 2;
    b.poke(0, before, 3, Width::Word);
    b.poke(DATA, 0, 5, Width::Word);
    b.r.gpr[gpr::EAX] = 4;
    b.done();
}

#[test]
fn word_return_loads_the_low_flags_only() {
    let mut b = Bench::new(&[0xcf]);
    b.r.gpr[gpr::ESP] = 0xabcd_1000;
    b.r.eflags |= RF | CF;
    b.poke(STACK, 0x1000, 0x1234, Width::Word);
    b.poke(STACK, 0x1002, 0x0456, Width::Word);
    b.poke(STACK, 0x1004, 0xffff, Width::Word);
    b.done();
    assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x1234, 0xabcd_1006));
    let code = b.r.seg[Seg::Cs as usize];
    assert_eq!((code.selector, code.base), (0x0456, 0x4560));
    assert_eq!(b.r.eflags, 0x0001_7fd7);
}

#[test]
fn doubleword_return_also_loads_the_resume_flag() {
    let mut b = Bench::new(&[0x66, 0xcf]);
    b.poke(STACK, 0x1000, 0x0000_1234, Width::Dword);
    b.poke(STACK, 0x1004, 0x9999_0456, Width::Dword);
    b.poke(STACK, 0x1008, RF | VM | TF | IF, Width::Dword);
    b.done();
    assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x1234, 0x100c));
    assert_eq!(b.r.seg[Seg::Cs as usize].selector, 0x0456);
    assert_eq!(b.r.eflags, RF | TF | IF | FLAGS_ONES);
}

#[test]
fn return_faults_leave_everything() {
    // The flags are the slot that does not fit.
    let mut b = Bench::new(&[0xcf]);
    b.r.gpr[gpr::ESP] = 0xfffb;
    b.faults(Exception::Stack);
    assert_eq!(b.ram.accesses, 0);
    let mut b = Bench::new(&[0x66, 0xcf]);
    b.r.gpr[gpr::ESP] = 0xfff6;
    b.faults(Exception::Stack);
    // The target is outside the code segment.
    let mut b = Bench::new(&[0x66, 0xcf]);
    b.poke(STACK, 0x1000, 0x0001_0000, Width::Dword);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn return_wraps_with_the_stack_pointer() {
    let mut b = Bench::new(&[0xcf]);
    b.r.gpr[gpr::ESP] = 0xfffe;
    b.poke(STACK, 0xfffe, 0x0300, Width::Word);
    b.poke(STACK, 0, u32::from(CODE), Width::Word);
    b.done();
    assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x0300, 4));
}

#[test]
fn interrupt_flag_instructions() {
    let mut b = Bench::new(&[0xfb, 0xfa]);
    b.r.eflags |= CF;
    b.done();
    assert_eq!(b.r.eflags, FLAGS_ONES | CF | IF);
    b.done();
    assert_eq!((b.r.eflags, b.r.eip), (FLAGS_ONES | CF, START + 2));
}

#[test]
fn privilege_of_halt_and_the_interrupt_flag() {
    let run = |code: u8, level: u8, flags: u32| {
        let mut b = Bench::new(&[code]);
        b.r.cr0 |= CR0_PE;
        b.r.level = level;
        b.r.eflags |= flags;
        b.step()
    };
    let refused = Step::Fault(Fault::new(Exception::GeneralProtection));
    assert_eq!(run(0xf4, 0, 0), Step::Done);
    assert_eq!(run(0xf4, 1, IOPL), refused);
    assert_eq!(run(0xf4, 0, VM | IOPL), refused);
    for code in [0xfa, 0xfb] {
        assert_eq!(run(code, 0, 0), Step::Done);
        assert_eq!(run(code, 1, 0), refused);
        assert_eq!(run(code, 2, 2 << 12), Step::Done);
        assert_eq!(run(code, 3, 2 << 12), refused);
        assert_eq!(run(code, 0, VM | 2 << 12), refused);
        assert_eq!(run(code, 0, VM | IOPL), Step::Done);
    }
}

#[test]
fn protected_mode_return_is_missing() {
    let mut b = Bench::new(&[0xcf]);
    b.r.cr0 |= CR0_PE;
    let before = b.r;
    assert_eq!(b.step(), Step::Missing);
    assert_eq!((b.r, b.ram.accesses), (before, 0));
}
