// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::execute::bench::{Bench, CODE, DATA, GLOBAL, NEW_SP, NEW_STACK, STACK, START, TSS, at};

use crate::regs::{IF, IOPL, Mode, RF};
use top_x86::CF;

const GENERAL: Exception = Exception::GeneralProtection;
const ABSENT: Exception = Exception::NotPresent;
const TASK: Exception = Exception::InvalidTss;

/// Table entries of the tests, without `RPL`.
const TARGET: u16 = 0x20;
const GATE: u16 = 0x28;
const ENTRY: u32 = GLOBAL + 0x28;
const INNER: u16 = 0x30;

const OUTER: u16 = 0x38;

const CODE_SEGMENT: u8 = 0x9a;
const CONFORMING: u8 = 0x9e;
const DATA_SEGMENT: u8 = 0x92;

fn access(b: &Bench, selector: u16) -> u8 {
    b.access(selector)
}

/// `CALL` or `JMP` to a selector and offset, with 16-bit operands.
fn code(call: bool, selector: u16, offset: u16) -> [u8; 5] {
    let [a, b] = offset.to_le_bytes();
    let [c, d] = selector.to_le_bytes();
    [if call { 0x9a } else { 0xea }, a, b, c, d]
}

/// Machine at a level, about to transfer to `selector`, with a target segment
/// at base 1000h.
fn transfer(call: bool, selector: u16, level: u8, target: u8) -> Bench {
    let mut b = Bench::protected(&code(call, selector, 0x0300), level);
    b.segment(TARGET, 0x1000, 0x0fff, target);
    b
}

/// A machine that calls through the gate from level 3 to a level.
fn inner(wide: bool, wide_task: bool, parameters: u8, level: u8) -> Bench {
    let mut b = transfer(true, GATE | 3, 3, at(level, CODE_SEGMENT));
    let kind = at(3, if wide { 0x8c } else { 0x84 });
    b.gate(ENTRY, TARGET, 0x0444, kind, parameters);
    b.task_stack(wide_task, level, INNER);
    b.r.seg[Seg::Ss as usize].access = at(3, 0x93);
    b.r.gpr[gpr::ESP] = 0xaaaa_1000;
    b
}

#[test]
fn direct_transfer_checks() {
    // Selector, level, access byte of the target, exception.
    for (selector, level, target, exception) in [
        (0x20, 0, CODE_SEGMENT, None),
        (0x23, 3, at(3, CODE_SEGMENT), None),
        (0x21, 2, at(2, CODE_SEGMENT), None),
        (0x20, 0, 0x98, None),
        (0x20, 3, CONFORMING, None),
        (0x23, 2, at(2, CONFORMING), None),
        // Level of the segment, requested level.
        (0x20, 3, CODE_SEGMENT, Some(GENERAL)),
        (0x20, 0, at(3, CODE_SEGMENT), Some(GENERAL)),
        (0x21, 0, CODE_SEGMENT, Some(GENERAL)),
        (0x20, 0, at(1, CONFORMING), Some(GENERAL)),
        // Type, before the present bit.
        (0x20, 0, DATA_SEGMENT, Some(GENERAL)),
        (0x20, 0, 0x82, Some(GENERAL)),
        (0x20, 0, 0x8e, Some(GENERAL)),
        (0x20, 0, 0x8f, Some(GENERAL)),
        (0x20, 0, 0x80, Some(GENERAL)),
        (0x20, 0, 0x12, Some(GENERAL)),
        (0x20, 0, 0x1a, Some(ABSENT)),
        (0x20, 3, 0x1a, Some(GENERAL)),
        // Null, and outside the table.
        (0x03, 3, 0x9a, Some(GENERAL)),
        (0x80, 0, 0x9a, Some(GENERAL)),
    ] {
        for call in [false, true] {
            let mut b = transfer(call, selector, level, target);
            if let Some(exception) = exception {
                b.faults_with(exception, selector & !3);
                assert_eq!(access(&b, TARGET), target);
                assert_eq!(b.peek(STACK, 0xffc, Width::Dword), 0);
                continue;
            }
            b.done();
            let cs = b.r.seg[Seg::Cs as usize];
            assert_eq!((cs.base, cs.limit, cs.access), (0x1000, 0xfff, target | 1));
            assert_eq!(cs.selector, TARGET | u16::from(level));
            assert_eq!((b.r.eip, b.r.level), (0x0300, level));
            assert_eq!(access(&b, TARGET), target | 1);
            let (sp, frame) = if call {
                (0x0ffc, u32::from(CODE) << 16 | (START + 5))
            } else {
                (0x1000, 0)
            };
            assert_eq!(b.r.gpr[gpr::ESP], sp);
            assert_eq!(b.peek(STACK, 0xffc, Width::Dword), frame);
        }
    }
}

#[test]
fn the_target_offset_and_the_stack_are_checked_last() {
    for call in [false, true] {
        let mut b = transfer(call, TARGET, 0, CODE_SEGMENT);
        b.code(&code(call, TARGET, 0x1000));
        b.faults(GENERAL);
        assert_eq!(access(&b, TARGET), CODE_SEGMENT);
        // The absent segment comes first.
        b.segment(TARGET, 0x1000, 0x0fff, 0x1a);
        b.faults_with(ABSENT, TARGET);
    }
    // Room for one slot only, and an offset past the limit.
    let mut b = transfer(true, TARGET, 0, CODE_SEGMENT);
    b.code(&code(true, TARGET, 0x1000));
    b.r.gpr[gpr::ESP] = 0x0102;
    b.r.seg[Seg::Ss as usize].access |= 4;
    b.r.seg[Seg::Ss as usize].limit = 0x00ff;
    b.faults(Exception::Stack);
}

#[test]
fn wide_and_indirect_forms() {
    // CALL dword 20h:0300h
    let mut b = transfer(true, TARGET, 0, CODE_SEGMENT);
    b.code(&[0x66, 0x9a, 0, 3, 0, 0, 0x20, 0]);
    b.done();
    assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x0300, 0x0ff8));
    assert_eq!(b.peek(STACK, 0xff8, Width::Dword), START + 8);
    assert_eq!(b.peek(STACK, 0xffc, Width::Dword), CODE.into());

    // CALL and JMP far [40h]
    for (field, sp) in [(3, 0x0ffc), (5, 0x1000)] {
        let mut b = transfer(true, TARGET, 0, CODE_SEGMENT);
        b.code(&[0xff, 0x06 | field << 3, 0x40, 0]);
        b.poke(DATA, 0x40, 0x0020_0300, Width::Dword);
        b.done();
        assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x0300, sp));
        // The pointer itself past the limit.
        let mut b = transfer(true, TARGET, 0, CODE_SEGMENT);
        b.code(&[0xff, 0x06 | field << 3, 0xff, 0xff]);
        b.faults(GENERAL);
    }
}

#[test]
fn gate_checks() {
    // Selector of the gate, level, access of the gate, selector inside it,
    // access of the target, exception and code.
    for (selector, level, kind, inside, target, exception) in [
        (0x28, 0, 0x84, 0x20, CODE_SEGMENT, None),
        (0x2b, 3, 0xe4, 0x20, at(3, CODE_SEGMENT), None),
        // The level bits of the selector in the gate do not count.
        (0x28, 0, 0x8c, 0x23, CODE_SEGMENT, None),
        (0x2b, 3, 0xec, 0x20, CONFORMING, None),
        // Gate: level, then present.
        (0x28, 1, 0x84, 0x20, CODE_SEGMENT, Some((GENERAL, 0x28))),
        (0x29, 0, 0x84, 0x20, CODE_SEGMENT, Some((GENERAL, 0x28))),
        (0x28, 0, 0x04, 0x20, CODE_SEGMENT, Some((ABSENT, 0x28))),
        (0x28, 1, 0x04, 0x20, CODE_SEGMENT, Some((GENERAL, 0x28))),
        // Target: null, table, type, level, present.
        (0x28, 0, 0x84, 0x03, CODE_SEGMENT, Some((GENERAL, 0))),
        (0x28, 0, 0x84, 0x80, CODE_SEGMENT, Some((GENERAL, 0x80))),
        (0x28, 0, 0x84, 0x20, DATA_SEGMENT, Some((GENERAL, 0x20))),
        (0x28, 0, 0x84, 0x28, CODE_SEGMENT, Some((GENERAL, 0x28))),
        (
            0x28,
            0,
            0x84,
            0x20,
            at(1, CODE_SEGMENT),
            Some((GENERAL, 0x20)),
        ),
        (
            0x28,
            0,
            0x84,
            0x20,
            at(1, CONFORMING),
            Some((GENERAL, 0x20)),
        ),
        (0x28, 0, 0x84, 0x20, 0x1a, Some((ABSENT, 0x20))),
    ] {
        for call in [false, true] {
            let mut b = transfer(call, selector, level, target);
            b.gate(ENTRY, inside, 0x0444, kind, 0);
            if let Some((exception, code)) = exception {
                b.faults_with(exception, code);
                continue;
            }
            b.done();
            let cs = b.r.seg[Seg::Cs as usize];
            assert_eq!((b.r.eip, b.r.level), (0x0444, level));
            assert_eq!(cs.selector, TARGET | u16::from(level));
            // The gate gives the width of the frame.
            let bytes = if !call {
                0
            } else if kind & 8 != 0 {
                8
            } else {
                4
            };
            assert_eq!(b.r.gpr[gpr::ESP], 0x1000 - bytes);
        }
    }
}

#[test]
fn a_gate_target_past_the_limit_faults() {
    for (kind, offset) in [(0x84, 0x1000), (0x8c, 0x0001_0000)] {
        let mut b = transfer(true, GATE, 0, CODE_SEGMENT);
        b.gate(ENTRY, TARGET, offset, kind, 0);
        b.faults(GENERAL);
    }
}

#[test]
fn a_jump_cannot_enter_an_inner_level() {
    let mut b = inner(false, true, 0, 0);
    b.code(&code(false, GATE | 3, 0));
    b.faults_with(GENERAL, TARGET);
}

#[test]
fn calls_to_an_inner_level_copy_the_parameters() {
    for (wide, wide_task, level) in [
        (false, false, 0),
        (false, true, 1),
        (true, true, 2),
        (true, false, 0),
    ] {
        for count in [0, 1, 3, 31] {
            let mut b = inner(wide, wide_task, count, level);
            let size = width(wide);
            let bytes = size.bytes();
            let value = |n: u32| (0x1234_5670 + n) & size.mask();
            for n in 0..u32::from(count) {
                b.poke(STACK, 0x1000 + n * bytes, value(n), size);
            }
            b.done();
            let top = NEW_SP - (4 + u32::from(count)) * bytes;
            let slot = |n: u32| b.peek(0, NEW_STACK + top + n * bytes, size);
            assert_eq!(slot(0), START + 5);
            assert_eq!(slot(1), CODE.into());
            for n in 0..u32::from(count) {
                assert_eq!(slot(2 + n), value(n));
            }
            assert_eq!(slot(2 + u32::from(count)), 0xaaaa_1000 & size.mask());
            assert_eq!(slot(3 + u32::from(count)), STACK.into());

            assert_eq!((b.r.eip, b.r.level), (0x0444, level));
            let (cs, ss) = (b.r.seg[Seg::Cs as usize], b.r.seg[Seg::Ss as usize]);
            assert_eq!(cs.selector, TARGET | u16::from(level));
            assert_eq!(ss.selector, INNER | u16::from(level));
            assert_eq!((ss.base, ss.access & 1), (NEW_STACK, 1));
            assert_eq!(b.r.gpr[gpr::ESP], 0xaaaa_0000 | top);
            assert_eq!(access(&b, TARGET) & access(&b, INNER) & 1, 1);
            assert!(!b.ram.kept);
        }
    }
}

/// Run an inner call that must fault before it changes anything.
fn fails(mut b: Bench, exception: Exception, code: u16) {
    let memory = b.ram.bytes.clone();
    b.faults_with(exception, code);
    assert_eq!(b.ram.bytes, memory);
}

#[test]
fn faults_on_the_new_stack_leave_everything_alone() {
    // Selector in the task, access byte of the stack, exception, code.
    for (selector, access, exception, code) in [
        (0x00, 0x92, TASK, 0),
        (0x80, 0x92, TASK, 0x80),
        (0x31, 0x92, TASK, INNER),
        (0x30, at(1, 0x92), TASK, INNER),
        (0x30, 0x90, TASK, INNER),
        (0x30, 0x9a, TASK, INNER),
        (0x30, 0x82, TASK, INNER),
        (0x30, 0x12, Exception::Stack, INNER),
        (0x30, 0x10, TASK, INNER),
    ] {
        let mut b = inner(true, true, 2, 0);
        b.poke(0, TSS + 8, selector, Width::Word);
        b.segment(INNER, NEW_STACK, 0x0fff, access);
        fails(b, exception, code);
    }
    // Eight bytes for the return address and the old stack, and two for each
    // of two parameters.
    for (room, fits) in [(12, true), (11, false), (7, false)] {
        let mut b = inner(false, true, 2, 0);
        b.poke(0, TSS + 4, 0x100 + room, Width::Word);
        b.segment(INNER, NEW_STACK, 0x00ff, 0x96);
        if fits {
            b.done();
        } else {
            fails(b, Exception::Stack, 0);
        }
    }
    // The new stack comes before the target offset, and that before the
    // parameters.
    let mut b = inner(false, true, 2, 0);
    b.gate(ENTRY, TARGET, 0x1000, 0xe4, 2);
    b.r.gpr[gpr::ESP] = 0xffff;
    fails(b, GENERAL, 0);
    let mut b = inner(false, true, 2, 0);
    b.r.gpr[gpr::ESP] = 0xffff;
    fails(b, Exception::Stack, 0);
}

#[test]
fn the_task_must_hold_the_stack_of_the_level() {
    for (wide_task, level, last) in [(true, 0, 9), (true, 2, 25), (false, 0, 5), (false, 2, 13)] {
        let mut b = inner(false, wide_task, 0, level);
        b.r.tr.limit = last;
        b.done();
        let mut b = inner(false, wide_task, 0, level);
        b.r.tr.limit = last - 1;
        fails(b, TASK, 0x48);
    }
    let mut b = inner(false, true, 0, 0);
    b.r.tr.access = 0;
    fails(b, TASK, 0x48);
}

/// A far return at a level, with a frame of 16-bit slots.
fn returning(level: u8, frame: &[u16], release: u16) -> Bench {
    let [low, high] = release.to_le_bytes();
    let mut b = Bench::protected(&[0xca, low, high], level);
    b.r.seg[Seg::Ss as usize].access = at(level, 0x93);
    for (value, offset) in frame.iter().zip((0x1000..).step_by(2)) {
        b.poke(STACK, offset, (*value).into(), Width::Word);
    }
    b
}

#[test]
fn return_checks_of_the_code_segment() {
    // Level, selector, access byte, exception.
    for (level, selector, target, exception) in [
        (0, 0x20, CODE_SEGMENT, None),
        (2, 0x22, at(2, CODE_SEGMENT), None),
        (2, 0x22, CONFORMING, None),
        (2, 0x21, at(1, CODE_SEGMENT), Some(GENERAL)),
        (0, 0x20, at(1, CODE_SEGMENT), Some(GENERAL)),
        (0, 0x20, at(1, CONFORMING), Some(GENERAL)),
        (2, 0x22, CODE_SEGMENT, Some(GENERAL)),
        (0, 0x20, DATA_SEGMENT, Some(GENERAL)),
        (0, 0x20, 0x84, Some(GENERAL)),
        (0, 0x20, 0x1a, Some(ABSENT)),
        (0, 0x20, 0x12, Some(GENERAL)),
        (0, 0x00, CODE_SEGMENT, Some(GENERAL)),
        (0, 0x80, CODE_SEGMENT, Some(GENERAL)),
    ] {
        let mut b = returning(level, &[0x0300, selector], 6);
        b.segment(TARGET, 0x1000, 0x0fff, target);
        if let Some(exception) = exception {
            b.faults_with(exception, selector & !3);
            continue;
        }
        b.done();
        let cs = b.r.seg[Seg::Cs as usize];
        assert_eq!((cs.selector, cs.base), (selector, 0x1000));
        assert_eq!((b.r.eip, b.r.level), (0x0300, level));
        assert_eq!(b.r.gpr[gpr::ESP], 0x100a);
        assert_eq!(access(&b, TARGET), target | 1);
    }
    let mut b = returning(0, &[0x1000, 0x20], 0);
    b.segment(TARGET, 0x1000, 0x0fff, CODE_SEGMENT);
    b.faults(GENERAL);
    b.r.seg[Seg::Ss as usize].limit = 0x1002;
    b.faults(Exception::Stack);
}

/// Return from level 0 to level 3, past two bytes of parameters.
fn outward(ss: u16, stack: u8) -> Bench {
    let mut b = returning(0, &[0x0300, 0x23, 0x5555, 0x0600, ss], 2);
    b.segment(TARGET, 0x1000, 0x0fff, at(3, CODE_SEGMENT));
    b.segment(OUTER, NEW_STACK, 0x0fff, stack);
    b
}

#[test]
fn return_to_an_outer_level() {
    let mut b = outward(0x3b, at(3, DATA_SEGMENT));
    b.r.gpr[gpr::ESP] = 0xbbbb_1000;
    let segments = [
        (Seg::Es, at(0, 0x93), false),
        (Seg::Ds, at(3, 0x93), true),
        (Seg::Fs, at(2, 0x9b), false),
        (Seg::Gs, at(0, 0x9f), true),
    ];
    for (seg, access, _) in segments {
        b.r.seg[seg as usize].access = access;
        b.r.seg[seg as usize].selector = 0x50;
    }
    b.done();
    assert_eq!((b.r.eip, b.r.level), (0x0300, 3));
    let (cs, ss) = (b.r.seg[Seg::Cs as usize], b.r.seg[Seg::Ss as usize]);
    assert_eq!((cs.selector, cs.base), (0x23, 0x1000));
    assert_eq!((ss.selector, ss.base), (0x3b, NEW_STACK));
    assert_eq!(b.r.gpr[gpr::ESP], 0xbbbb_0602);
    for (seg, access, stays) in segments {
        let segment = b.r.seg[seg as usize];
        let expected = if stays { (0x50, access) } else { (0, 0) };
        assert_eq!((segment.selector, segment.access), expected);
    }
}

#[test]
fn return_checks_of_the_outer_stack() {
    for (selector, stack, exception) in [
        (0x00, at(3, 0x92), GENERAL),
        (0x83, at(3, 0x92), GENERAL),
        (0x38, at(3, 0x92), GENERAL),
        (0x3b, at(2, 0x92), GENERAL),
        (0x3b, at(3, 0x90), GENERAL),
        (0x3b, at(3, 0x9a), GENERAL),
        (0x3b, at(3, 0x12), ABSENT),
        (0x3b, at(2, 0x12), GENERAL),
    ] {
        let mut b = outward(selector, stack);
        b.faults_with(exception, selector & !3);
        assert_eq!(access(&b, TARGET), at(3, CODE_SEGMENT));
    }
    // The frame must be inside the limit before the selectors count.
    let mut b = outward(0, 0);
    b.r.seg[Seg::Ss as usize].limit = 0x1008;
    b.faults(Exception::Stack);
    // The target offset comes last.
    let mut b = outward(0x3b, at(3, 0x12));
    b.poke(STACK, 0x1000, 0x1000, Width::Word);
    b.faults_with(ABSENT, OUTER);
    b.segment(OUTER, NEW_STACK, 0x0fff, at(3, 0x92));
    b.faults(GENERAL);
    assert_eq!(access(&b, OUTER), at(3, 0x92));
}

#[test]
fn a_call_and_its_return_give_the_caller_back() {
    for wide in [false, true] {
        let mut b = inner(wide, true, 2, 0);
        let bytes = width(wide).bytes();
        // The caller runs in a segment that the return can load.
        let base = u32::from(CODE) << 4;
        b.segment(OUTER, base, 0xffff, at(3, 0x9b));
        b.segment(0x40, 0x1_0000, 0xffff, at(3, 0x93));
        b.r.seg[Seg::Cs as usize].selector = OUTER | 3;
        b.r.seg[Seg::Ss as usize].selector = 0x43;
        // RETF with the size of the parameters.
        let release = (2 * bytes) as u8;
        let prefix = if wide { 0x66 } else { 0x90 };
        for (byte, offset) in [prefix, 0xca, release, 0].into_iter().zip(0x1444..) {
            b.poke(0, offset, byte.into(), Width::Byte);
        }
        let before = b.r;
        b.done();
        assert_eq!(b.r.level, 0);
        b.done();
        if !wide {
            b.done();
        }
        assert_eq!((b.r.eip, b.r.level), (START + 5, 3));
        assert_eq!(b.r.gpr[gpr::ESP], before.gpr[gpr::ESP] + 2 * bytes);
        for seg in [Seg::Cs, Seg::Ss] {
            let (now, old) = (b.r.seg[seg as usize], before.seg[seg as usize]);
            assert_eq!((now.selector, now.base), (old.selector, old.base));
        }
    }
}

/// `IRETD` at a level with a frame that goes to virtual 8086 mode.
fn virtual_frame(level: u8) -> Bench {
    let mut b = Bench::protected(&[0x66, 0xcf], level);
    let frame = [
        0x5555_0123,
        0x5555_0c01,
        VM | IOPL | IF | RF | CF,
        0xabcd_4321,
        0x5555_0c02,
        0x5555_0c03,
        0x5555_0c04,
        0x5555_0c05,
        0x5555_0c06,
    ];
    for (index, value) in (0..).zip(frame) {
        b.poke(STACK, 0x1000 + 4 * index, value, Width::Dword);
    }
    b.poke(STACK, 0x1000, 0x0123, Width::Dword);
    b
}

#[test]
fn return_to_virtual_8086_mode() {
    let mut b = virtual_frame(0);
    b.done();
    assert_eq!((b.r.mode(), b.r.level), (Mode::Virtual8086, 3));
    assert_eq!((b.r.eip, b.r.gpr[gpr::ESP]), (0x0123, 0xabcd_4321));
    assert_eq!(b.r.eflags, 2 | VM | IOPL | IF | RF | CF);
    for (seg, selector) in [
        (Seg::Cs, 0x0c01),
        (Seg::Ss, 0x0c02),
        (Seg::Es, 0x0c03),
        (Seg::Ds, 0x0c04),
        (Seg::Fs, 0x0c05),
        (Seg::Gs, 0x0c06),
    ] {
        let expected = Segment::real(selector, VIRTUAL_ACCESS);
        assert_eq!(b.r.seg[seg as usize], expected);
    }
}

#[test]
fn faults_of_the_return_to_virtual_8086_mode() {
    // Nine doublewords must be inside the stack segment.
    for (limit, fits) in [(0x1023, true), (0x1022, false), (0x100b, false)] {
        let mut b = virtual_frame(0);
        b.r.seg[Seg::Ss as usize].limit = limit;
        if fits {
            b.done();
        } else {
            b.faults(Exception::Stack);
        }
    }
    let mut b = virtual_frame(0);
    b.poke(STACK, 0x1000, 0xffff, Width::Dword);
    b.done();
    assert_eq!(b.r.eip, 0xffff);
    let mut b = virtual_frame(0);
    b.poke(STACK, 0x1000, 0x1_0000, Width::Dword);
    b.faults(Exception::GeneralProtection);
}

#[test]
fn only_level_0_returns_to_virtual_8086_mode() {
    // The selector names a table entry then, and VM stays clear.
    let mut b = virtual_frame(3);
    b.segment(0x20, 0x1000, 0x0fff, at(3, 0x9a));
    b.poke(STACK, 0x1004, 0x23, Width::Dword);
    b.done();
    assert_eq!((b.r.mode(), b.r.level), (Mode::Protected, 3));
    assert_eq!(b.r.gpr[gpr::ESP], 0x100c);
}

#[test]
fn clocks_of_far_transfers() {
    let pointer = |mut b: Bench, field: u8, selector: u16| {
        b.code(&[0xff, 0x06 | field << 3, 0x40, 0]);
        b.poke(DATA, 0x40, u32::from(selector) << 16 | 0x0300, Width::Dword);
        b.clocks()
    };
    for (call, field, counts) in [(true, 3, [42, 46, 64, 68]), (false, 5, [31, 31, 53, 49])] {
        let direct = || transfer(call, TARGET, 0, CODE_SEGMENT);
        let gate = || {
            let mut b = transfer(call, GATE, 0, CODE_SEGMENT);
            b.gate(ENTRY, TARGET, 0x0444, 0x84, 0);
            b
        };
        let found = [
            direct().clocks(),
            pointer(direct(), field, TARGET),
            gate().clocks(),
            pointer(gate(), field, GATE),
        ];
        assert_eq!(found, counts);
    }
    for (parameters, direct, memory) in [(0, 98, 102), (1, 114, 118), (3, 130, 134)] {
        let b = || inner(false, false, parameters, 0);
        assert_eq!(b().clocks(), direct);
        assert_eq!(pointer(b(), 3, GATE | 3), memory);
    }
}

#[test]
fn clocks_of_far_returns() {
    let same = || {
        let mut b = returning(0, &[0x0300, TARGET], 0);
        b.segment(TARGET, 0x1000, 0x0fff, CODE_SEGMENT);
        b
    };
    assert_eq!(same().clocks(), 36);
    assert_eq!(outward(OUTER | 3, at(3, DATA_SEGMENT)).clocks(), 72);
    let mut b = same();
    b.code(&[0xcf]);
    assert_eq!(b.clocks(), 42);
    let mut b = outward(OUTER | 3, at(3, DATA_SEGMENT));
    b.code(&[0xcf]);
    // The slot of the flags holds no NT.
    b.poke(STACK, 0x1004, 2, Width::Word);
    assert_eq!(b.clocks(), 86);
    assert_eq!(virtual_frame(0).clocks(), 113);
}
