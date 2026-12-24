// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::execute::Step;
use crate::execute::bench::{Bench, DATA, GLOBAL, TABLE_LIMIT};
use crate::regs::gpr;

const GENERAL: Exception = Exception::GeneralProtection;

/// `MOV sreg, AX` with a selector in `AX`.
fn load(seg: Seg, selector: u16, level: u8) -> Bench {
    let mut b = Bench::protected(&[0x8e, 0xc0 | (seg as u8) << 3], level);
    b.r.gpr[gpr::EAX] = selector.into();
    b
}

const DATA_SEGMENTS: [Seg; 4] = [Seg::Es, Seg::Ds, Seg::Fs, Seg::Gs];

#[test]
fn a_load_caches_the_descriptor_and_marks_it_accessed() {
    for seg in DATA_SEGMENTS {
        for selector in [0x20, 0x24] {
            let mut b = load(seg, selector, 0);
            b.describe(selector, 0x92);
            b.done();
            let expected = Segment {
                base: 0x0012_3456,
                limit: 0x6789,
                selector,
                access: 0x93,
                big: false,
            };
            assert_eq!(b.r.seg[seg as usize], expected);
            assert_eq!(b.access(selector), 0x93);
            assert_eq!((b.ram.accesses, b.ram.kept_accesses), (5, 5));
            assert_eq!((b.ram.holds, b.ram.kept), (2, false));

            // The second load has nothing to write.
            let mut again = load(seg, selector, 0);
            again.describe(selector, 0x93);
            again.done();
            assert_eq!(again.r.seg[seg as usize], expected);
            assert_eq!(again.ram.accesses, 4);
        }
    }
}

/// Selector, level, access byte, exception that the load must raise.
type Case = (u16, u8, u8, Option<Exception>);

fn check(seg: Seg, cases: &[Case]) {
    for &(selector, level, access, exception) in cases {
        let mut b = load(seg, selector, level);
        b.describe(selector, access);
        if let Some(exception) = exception {
            b.faults_with(exception, selector & !3);
            assert_eq!(b.access(selector), access);
        } else {
            b.done();
            assert_eq!(b.r.seg[seg as usize].access, access | 1);
            assert_eq!(b.r.seg[seg as usize].selector, selector);
        }
    }
}

#[test]
fn data_segment_checks() {
    let absent = Some(Exception::NotPresent);
    for seg in DATA_SEGMENTS {
        check(
            seg,
            &[
                // Read-only data, writable data, readable code.
                (0x20, 0, 0x90, None),
                (0x20, 0, 0x9a, None),
                // Execute-only code and system segments.
                (0x20, 0, 0x98, Some(GENERAL)),
                (0x20, 0, 0x9c, Some(GENERAL)),
                (0x20, 0, 0x82, Some(GENERAL)),
                (0x20, 0, 0x89, Some(GENERAL)),
                (0x20, 0, 0x8c, Some(GENERAL)),
                // Neither the running nor the requested level may be above
                // the level of the segment.
                (0x22, 1, 0xd2, None),
                (0x20, 2, 0xd2, None),
                (0x23, 0, 0xd2, Some(GENERAL)),
                (0x20, 3, 0xd2, Some(GENERAL)),
                (0x23, 0, 0xda, Some(GENERAL)),
                // Conforming code is open to every level.
                (0x23, 3, 0x9e, None),
                // The type and the level come before the present bit.
                (0x20, 0, 0x12, absent),
                (0x24, 0, 0x12, absent),
                (0x20, 0, 0x18, Some(GENERAL)),
                (0x20, 3, 0x12, Some(GENERAL)),
            ],
        );
    }
}

#[test]
fn stack_segment_checks() {
    let absent = Some(Exception::Stack);
    check(
        Seg::Ss,
        &[
            (0x20, 0, 0x92, None),
            (0x20, 0, 0x96, None),
            (0x23, 3, 0xf2, None),
            // Requested level, level of the segment, type.
            (0x21, 0, 0x92, Some(GENERAL)),
            (0x20, 0, 0xb2, Some(GENERAL)),
            (0x23, 3, 0xd2, Some(GENERAL)),
            (0x20, 0, 0x90, Some(GENERAL)),
            (0x20, 0, 0x9a, Some(GENERAL)),
            (0x20, 0, 0x82, Some(GENERAL)),
            // The present bit comes last.
            (0x20, 0, 0x12, absent),
            (0x20, 0, 0x32, Some(GENERAL)),
        ],
    );
}

#[test]
fn null_selectors() {
    for seg in DATA_SEGMENTS {
        for selector in 0..4 {
            let mut b = load(seg, selector, 0);
            b.done();
            assert_eq!(b.r.seg[seg as usize].selector, selector);
            assert_eq!(b.ram.accesses, 0);
            // MOV AL, seg:[0]
            let prefix = [0x26, 0, 0, 0x3e, 0x64, 0x65][seg as usize];
            b.code(&[prefix, 0xa0, 0, 0]);
            b.faults(GENERAL);
            assert_eq!(b.ram.accesses, 0);
        }
    }
    for selector in 0..4 {
        load(Seg::Ss, selector, selector as u8).faults(GENERAL);
    }
}

#[test]
fn the_whole_entry_must_be_inside_the_table() {
    for selector in [0x20, 0x24] {
        for (limit, fits) in [(0x26, false), (0x27, true)] {
            let mut b = load(Seg::Ds, selector, 0);
            b.describe(selector, 0x92);
            b.r.gdtr.limit = if selector == 0x20 { limit } else { TABLE_LIMIT };
            b.r.ldtr.limit = if selector == 0x24 { limit } else { TABLE_LIMIT }.into();
            if fits {
                b.done();
            } else {
                b.faults_with(GENERAL, selector);
                assert_eq!(b.ram.accesses, 0);
            }
        }
    }
    let mut b = load(Seg::Ds, 0x24, 0);
    b.describe(0x24, 0x92);
    b.r.ldtr.access = 0;
    b.faults_with(GENERAL, 0x24);
}

#[test]
fn other_instructions_that_load_a_segment() {
    // POP DS: the stack pointer stays on a fault.
    for (access, exception) in [(0x92, None), (0x12, Some(Exception::NotPresent))] {
        let mut b = Bench::protected(&[0x1f], 0);
        b.describe(0x20, access);
        b.poke(crate::execute::bench::STACK, 0x1000, 0x20, Width::Word);
        if let Some(exception) = exception {
            b.faults_with(exception, 0x20);
        } else {
            b.done();
            assert_eq!(b.r.gpr[gpr::ESP], 0x1002);
        }
        // LSS SP, [10h]
        let mut b = Bench::protected(&[0x0f, 0xb2, 0x26, 0x10, 0], 0);
        b.describe(0x20, access);
        b.poke(DATA, 0x10, 0x0020_0444, Width::Dword);
        if exception.is_some() {
            b.faults_with(Exception::Stack, 0x20);
        } else {
            b.done();
            assert_eq!(b.r.gpr[gpr::ESP], 0x0444);
            assert_eq!(b.r.seg[Seg::Ss as usize].base, 0x0012_3456);
        }
    }
}

#[test]
fn big_and_page_granular_segments() {
    let mut b = load(Seg::Ss, 0x20, 0);
    b.poke(0, GLOBAL + 0x20, 0x0000_000f, Width::Dword);
    b.poke(0, GLOBAL + 0x24, 0x00c0_9200, Width::Dword);
    b.r.gpr[gpr::ESP] = 0x0001_0000;
    b.done();
    let stack = b.r.seg[Seg::Ss as usize];
    assert_eq!((stack.base, stack.limit, stack.big), (0, 0xffff, true));
    // PUSH AX through ESP, with SP zero.
    b.code(&[0x50]);
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0xfffe);
}

#[test]
fn an_expand_down_stack_ends_above_its_limit() {
    let mut b = load(Seg::Ss, 0x20, 0);
    b.poke(0, GLOBAL + 0x20, 0x0000_0fff, Width::Dword);
    b.poke(0, GLOBAL + 0x24, 0x0000_9601, Width::Dword);
    b.r.gpr[gpr::ESP] = 0x1002;
    b.done();
    b.code(&[0x50]);
    b.done();
    assert_eq!(b.r.gpr[gpr::ESP], 0x1000);
    b.code(&[0x50]);
    b.faults(Exception::Stack);
}

#[test]
fn code_segment_loads_are_still_missing() {
    // JMP 20h:0
    let mut b = Bench::protected(&[0xea, 0, 0, 0x20, 0], 0);
    b.describe(0x20, 0x9a);
    let before = b.r;
    assert_eq!(b.step(), Step::Missing);
    assert_eq!((b.r, b.ram.accesses), (before, 0));
}
