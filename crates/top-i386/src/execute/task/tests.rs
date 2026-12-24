// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::access::Port;
use crate::cpu::{Cpu, Event};
use crate::execute::bench::{Bench, CODE, GLOBAL, LOCAL, NEW_STACK, STACK, START, TSS, at};
use crate::execute::gate::{self, Call};
use crate::execute::{Step, step};
use crate::regs::{CR0_ET, CR0_PE, DR6_BS, DR6_BT, IF, IOPL, RF, Registers, TF, VIRTUAL_ACCESS};
use crate::timing::Source;
use top_x86::CF;

/// Descriptors, without `RPL`. `EXTRA` is in the local table.
const TARGET: u16 = 0x20;
const HANDLER_CODE: u16 = 0x28;
const INNER: u16 = 0x30;
const BACK: u16 = 0x38;
const BACK_STACK: u16 = 0x40;
const OLD_TASK: u16 = 0x48;
const NEW_TASK: u16 = 0x50;
const NEW_LOCAL: u16 = 0x58;
const DATA_SEGMENT: u16 = 0x60;
const EXTRA_SEGMENT: u16 = 0x0c;
const MORE: u16 = 0x68;
const GATE: u16 = 0x70;

const NEW_TSS: u32 = 0x6100;
const IDT: u32 = 0x3000;
const LINE: u8 = 0x21;
/// Start of the new task, and of the handler of its faults.
const ENTRY: u32 = 0x0444;
const HANDLER: u32 = 0x0555;
const NEW_SP: u32 = 0x0800;
const NEW_FLAGS: u32 = 0x0893;
/// `CR3` in the new segment. Paging is off in most tests.
const NEW_DIRECTORY: u32 = 0x9000;

/// The four causes; those with an operand come in two forms.
const JUMP: usize = 0;
const CALL: usize = 1;
const SOFTWARE: usize = 2;
const EXTERNAL: usize = 3;
const RETURN: usize = 4;

struct World {
    b: Bench,
    cpu: Cpu,
    line: bool,
    old_wide: bool,
    new_wide: bool,
}

impl World {
    /// A cause at a level, from a task of one format to one of another. With
    /// `gate` a jump or call goes through a task gate.
    fn new(cause: usize, gate: bool, old_wide: bool, new_wide: bool, level: u8) -> Self {
        let selector = if gate { GATE } else { NEW_TASK };
        let [low, high] = selector.to_le_bytes();
        let code: &[u8] = match cause {
            JUMP => &[0xea, 0x34, 0x12, low, high],
            CALL => &[0x9a, 0x34, 0x12, low, high],
            SOFTWARE => &[0xcd, LINE],
            EXTERNAL => &[0x90],
            _ => &[0xcf],
        };
        let mut w = Self::with(code, old_wide, new_wide, level);
        w.line = cause == EXTERNAL;
        if cause == RETURN {
            w.b.r.eflags |= NT;
            w.b.poke(0, TSS, NEW_TASK.into(), Width::Word);
            w.kind(NEW_TASK, new_wide, true);
        }
        w
    }

    fn with(code: &[u8], old_wide: bool, new_wide: bool, level: u8) -> Self {
        let mut b = Bench::protected(code, level);
        let rpl = u16::from(level);
        b.r.gpr = [0x1111_aaaa, 0x2222_bbbb, 3, 4, 0x1000, 6, 7, 0x8888_cccc];
        b.r.eflags |= CF | IF | IOPL;
        b.r.dr7 = 0xffff_23ff;
        b.r.idtr.base = IDT;
        b.r.idtr.limit = 0x07ff;
        for (seg, selector, base, access) in [
            (Seg::Cs, BACK | rpl, u32::from(CODE) << 4, at(level, 0x9b)),
            (
                Seg::Ss,
                BACK_STACK | rpl,
                u32::from(STACK) << 4,
                at(level, 0x93),
            ),
        ] {
            b.segment(selector, base, 0xffff, access);
            let segment = &mut b.r.seg[seg as usize];
            segment.selector = selector;
            segment.access = access;
        }
        for seg in [Seg::Ds, Seg::Es, Seg::Fs, Seg::Gs] {
            b.r.seg[seg as usize].clear();
        }
        b.r.ldtr.clear();
        b.segment(TARGET, 0x1000, 0x0fff, at(2, 0x9a));
        b.segment(HANDLER_CODE, 0x1000, 0x0fff, 0x9e);
        b.segment(INNER, NEW_STACK, 0x0fff, at(2, 0x92));
        b.segment(DATA_SEGMENT, 0x8000, 0x0fff, at(3, 0x92));
        b.segment(EXTRA_SEGMENT, 0xa000, 0x0fff, at(2, 0x90));
        b.segment(MORE, 0xb000, 0x0fff, at(3, 0x92));
        b.segment(NEW_LOCAL, LOCAL, 0x007f, 0x82);
        b.segment(OLD_TASK, TSS, 0x67, 0);
        b.segment(NEW_TASK, NEW_TSS, 0x67, 0);
        b.gate(GLOBAL + u32::from(GATE), NEW_TASK, 0, at(3, 0x85), 0);
        b.gate(IDT + 8 * u32::from(LINE), NEW_TASK, 0, at(3, 0x85), 0);
        b.ram.vector = LINE.into();
        // INC AX, then IRET, at the start of the new task.
        b.poke(0, 0x1000 + ENTRY, 0xcf40, Width::Word);
        b.poke(0, 0x1000 + HANDLER, 0xcf66, Width::Word);
        let mut w = Self {
            b,
            cpu: Cpu::reset(),
            line: false,
            old_wide,
            new_wide,
        };
        w.kind(OLD_TASK, old_wide, true);
        w.kind(NEW_TASK, new_wide, false);
        w.b.r.tr = Segment {
            base: TSS,
            limit: if old_wide { 0x67 } else { 0x2b },
            selector: OLD_TASK,
            access: w.b.access(OLD_TASK),
            big: false,
        };
        for index in 0..8 {
            w.set(GENERAL + index, 0x1a00_0101 * (index as u32 + 1));
        }
        w.set(0, ENTRY);
        w.set(FLAGS, NEW_FLAGS);
        w.set(GENERAL + 4, NEW_SP);
        let segments = [
            EXTRA_SEGMENT | 2,
            TARGET | 2,
            INNER | 2,
            DATA_SEGMENT | 3,
            MORE,
            0,
        ];
        let segments = if new_wide {
            &segments[..]
        } else {
            &segments[..4]
        };
        for (index, selector) in segments.iter().enumerate() {
            w.set(SEGMENTS + index, (*selector).into());
        }
        w.set(SEGMENTS + segments.len(), NEW_LOCAL.into());
        if new_wide {
            w.b.poke(0, NEW_TSS + CR3, NEW_DIRECTORY, Width::Dword);
        }
        w
    }

    /// Give a task state segment its type, format and limit.
    fn kind(&mut self, selector: u16, wide: bool, busy: bool) {
        let access = if wide { 0x89 } else { 0x81 } | if busy { BUSY } else { 0 };
        let entry = GLOBAL + u32::from(selector);
        let limit = if wide { 0x67 } else { 0x2b };
        self.b.poke(0, entry, limit, Width::Word);
        self.b.poke(0, entry + 5, at(3, access).into(), Width::Byte);
    }

    fn slot(base: u32, wide: bool, index: usize) -> (u32, Width) {
        let (first, size) = if wide {
            (0x20, Width::Dword)
        } else {
            (0x0e, Width::Word)
        };
        (base + first + index as u32 * size.bytes(), size)
    }

    /// Write a slot of the new task state segment.
    fn set(&mut self, index: usize, value: u32) {
        let (at, size) = Self::slot(NEW_TSS, self.new_wide, index);
        self.b.poke(0, at, value, size);
    }

    /// Read a slot of the old one.
    fn saved(&self, index: usize) -> u32 {
        let (at, size) = Self::slot(TSS, self.old_wide, index);
        self.b.peek(0, at, size)
    }

    fn step(&mut self) -> Event {
        self.cpu.registers = self.b.r;
        let event = self.cpu.step(&mut Port::new(&mut self.b.ram), self.line);
        assert!(self.cpu.valid());
        self.b.r = self.cpu.registers;
        event
    }

    fn busy(&self, selector: u16) -> bool {
        self.b.access(selector) & BUSY != 0
    }

    /// Point a vector to a 32-bit interrupt gate.
    fn handler(&mut self, vector: u8) {
        self.b
            .gate(IDT + 8 * u32::from(vector), HANDLER_CODE, HANDLER, 0x8e, 0);
    }

    /// Doubleword of the frame of a handler.
    fn frame(&self, index: u32) -> u32 {
        let r = &self.b.r;
        let base = r.seg[Seg::Ss as usize].base + r.stack_pointer();
        self.b.peek(0, base + 4 * index, Width::Dword)
    }
}

/// Every cause, format and form.
fn each(mut test: impl FnMut(usize, World)) {
    for cause in [JUMP, CALL, SOFTWARE, EXTERNAL, RETURN] {
        for gate in [false, true] {
            for old_wide in [false, true] {
                for new_wide in [false, true] {
                    for level in [0, 3] {
                        test(cause, World::new(cause, gate, old_wide, new_wide, level));
                    }
                }
            }
        }
    }
}

#[test]
fn every_cause_switches_in_both_formats() {
    each(|cause, mut w| {
        w.b.r.eflags |= NT;
        let before = w.b.r;
        let entered = matches!(cause, SOFTWARE | EXTERNAL);
        let nested = entered || cause == CALL;
        let event = w.step();
        let expected = if entered {
            Event::Interrupt(LINE)
        } else {
            Event::Instruction
        };
        assert_eq!(event, expected);

        // What the old task left.
        let mask = if w.old_wide { u32::MAX } else { 0xffff };
        let length = [5, 5, 2, 0, 1][cause];
        assert_eq!(w.saved(0), START + length);
        let dropped = if cause == RETURN { NT } else { 0 };
        assert_eq!(w.saved(FLAGS), before.eflags & !dropped & mask);
        for (index, value) in before.gpr.iter().enumerate() {
            assert_eq!(w.saved(GENERAL + index), value & mask);
        }
        let count = if w.old_wide { 6 } else { 4 };
        for (index, segment) in before.seg.iter().take(count).enumerate() {
            assert_eq!(w.saved(SEGMENTS + index), segment.selector.into());
        }
        assert_eq!(w.saved(SEGMENTS + count), 0);
        assert_eq!(w.busy(OLD_TASK), nested);

        // What the new one has.
        assert!(w.busy(NEW_TASK));
        let link = if nested { OLD_TASK.into() } else { 0 };
        assert_eq!(w.b.peek(0, NEW_TSS, Width::Word), link);
        let r = w.b.r;
        assert_eq!((r.tr.selector, r.tr.base), (NEW_TASK, NEW_TSS));
        assert_eq!(
            r.tr.kind(),
            Kind::Tss {
                wide: w.new_wide,
                busy: true
            }
        );
        assert_eq!((r.ldtr.selector, r.ldtr.base), (NEW_LOCAL, LOCAL));
        assert_eq!((r.eip, r.level), (ENTRY, 2));
        assert_eq!(r.eflags, NEW_FLAGS | if nested { NT } else { 0 });
        assert_eq!(r.cr0, CR0_PE | CR0_ET | CR0_TS);
        assert_eq!((r.cr3, r.dr7), (0, 0xffff_22aa));
        for (index, value) in r.gpr.iter().enumerate() {
            let loaded = if index == 4 {
                NEW_SP
            } else {
                0x1a00_0101 * (index as u32 + 1)
            };
            let expected = if w.new_wide {
                loaded
            } else {
                0xffff_0000 | loaded & 0xffff
            };
            assert_eq!(*value, expected);
        }
        let bases = [0xa000, 0x1000, NEW_STACK, 0x8000];
        for (index, base) in bases.into_iter().enumerate() {
            assert_eq!(r.seg[index].base, base);
            assert_eq!(r.seg[index].access & 1, 1);
        }
        let more = r.seg[Seg::Fs as usize];
        if w.new_wide {
            assert_eq!((more.selector, more.base), (MORE, 0xb000));
        } else {
            assert_eq!(more, Segment::default());
        }
        let null = r.seg[Seg::Gs as usize];
        assert_eq!((null.selector, null.access), (0, 0));
    });
}

#[test]
fn a_jump_leaves_the_nested_flag_of_the_new_task() {
    each(|cause, mut w| {
        w.set(FLAGS, NEW_FLAGS | NT);
        w.step();
        assert_eq!(w.b.r.eflags, NEW_FLAGS | NT, "cause {cause}");
    });
}

#[test]
fn a_nested_task_returns_to_the_old_one() {
    each(|cause, mut w| {
        if !matches!(cause, CALL | SOFTWARE | EXTERNAL) {
            return;
        }
        let before = w.b.r;
        w.step();
        w.line = false;
        assert_eq!(w.step(), Event::Instruction);
        assert_eq!(w.b.r.gpr[0] & 0xffff, 0x0102);
        assert_eq!(w.step(), Event::Instruction);
        let mut expected = before;
        expected.eip = START + [5, 5, 2, 0][cause];
        expected.cr0 |= CR0_TS;
        expected.dr7 &= !DR7_LOCAL;
        let mut r = w.b.r;
        for (value, old) in r.gpr.iter_mut().zip(before.gpr) {
            if !w.old_wide {
                assert_eq!(*value >> 16, 0xffff);
                *value = *value & 0xffff | old & 0xffff_0000;
            }
        }
        // Null selectors have no other content.
        for segments in [&mut r.seg, &mut expected.seg] {
            for segment in segments {
                if segment.access == 0 {
                    *segment = Segment::default();
                }
            }
        }
        r.ldtr = expected.ldtr;
        assert_eq!(r, expected);
        assert!(w.busy(OLD_TASK) && !w.busy(NEW_TASK));
        // The nested task goes on behind its IRET when it is called again.
        let (at, size) = World::slot(NEW_TSS, w.new_wide, 0);
        assert_eq!(w.b.peek(0, at, size), ENTRY + 2);
        let (at, size) = World::slot(NEW_TSS, w.new_wide, FLAGS);
        assert_eq!(w.b.peek(0, at, size) & NT, 0);
    });
}

/// Run a switch that must fault in the old task: nothing changes.
fn refused(w: &mut World, exception: Exception, code: u16) {
    let before = w.b.r;
    let memory = w.b.ram.bytes.clone();
    let (step, effect) = attempt(w);
    assert_eq!(step, Step::Fault(Fault { exception, code }));
    assert!(!matches!(effect, Effect::TaskSwitch { .. }));
    assert_eq!(w.b.r, before);
    assert_eq!(w.b.ram.bytes, memory);
}

/// Run one instruction or deliver the interrupt, without a handler for faults.
fn attempt(w: &mut World) -> (Step, Effect) {
    let b = &mut w.b;
    let port = &mut Port::new(&mut b.ram);
    let external = w.line;
    let event = |next, external: bool| Call {
        vector: LINE,
        next,
        fault: None,
        source: if external {
            Source::Event
        } else {
            Source::Immediate
        },
        external,
        #[cfg(feature = "census")]
        instruction: None,
    };
    if external {
        let (step, effect, _) = gate::call(&mut b.r, &mut b.tlb, port, &event(START, true));
        return (step, effect);
    }
    let (mut step, mut effect, _) = step(&mut b.r, &mut b.tlb, port);
    if let Step::Interrupt { next, .. } = step {
        (step, effect, _) = gate::call(&mut b.r, &mut b.tlb, port, &event(next, false));
    }
    (step, effect)
}

#[test]
fn a_task_that_cannot_run_faults_in_the_old_one() {
    each(|cause, w| {
        let external = u16::from(cause == EXTERNAL);
        let refusal = if cause == JUMP {
            Exception::GeneralProtection
        } else {
            Exception::InvalidTss
        };
        let new = |w: &mut World, change: fn(u8) -> u8| {
            let access = change(w.b.access(NEW_TASK));
            let at = GLOBAL + u32::from(NEW_TASK) + 5;
            w.b.poke(0, at, access.into(), Width::Byte);
        };
        let mut w = w;
        let access = w.b.access(NEW_TASK);
        // Wrong state of the busy bit.
        new(&mut w, |access| access ^ BUSY);
        refused(&mut w, refusal, NEW_TASK | external);
        // Not present.
        w.b.poke(0, GLOBAL + 0x55, u32::from(access & 0x7f), Width::Byte);
        refused(&mut w, Exception::NotPresent, NEW_TASK | external);
        w.b.poke(0, GLOBAL + 0x55, access.into(), Width::Byte);
        // Too short.
        let limit = if w.new_wide { 0x66 } else { 0x2a };
        w.b.poke(0, GLOBAL + 0x50, limit, Width::Word);
        refused(&mut w, Exception::InvalidTss, NEW_TASK | external);
        w.b.poke(0, GLOBAL + 0x50, limit + 1, Width::Word);
        // The old one too short, then not loaded.
        w.b.r.tr.limit -= 1;
        refused(&mut w, Exception::InvalidTss, OLD_TASK | external);
        w.b.r.tr.limit += 1;
        w.b.r.tr.access = 0;
        refused(&mut w, Exception::InvalidTss, OLD_TASK | external);
        w.b.r.tr.access = w.b.access(OLD_TASK);
        assert_eq!(attempt(&mut w).0, Step::Done);
    });
}

#[test]
fn a_gate_or_a_link_must_name_the_global_table() {
    for (cause, exception) in [
        (JUMP, Exception::GeneralProtection),
        (CALL, Exception::InvalidTss),
        (SOFTWARE, Exception::InvalidTss),
        (EXTERNAL, Exception::InvalidTss),
        (RETURN, Exception::InvalidTss),
    ] {
        // Null, local, outside the table, and no task state segment.
        for selector in [0, NEW_TASK | 4, 0x80, TARGET] {
            let mut w = World::new(cause, true, true, true, 0);
            let at = match cause {
                JUMP | CALL => GLOBAL + u32::from(GATE) + 2,
                RETURN => TSS,
                _ => IDT + 8 * u32::from(LINE) + 2,
            };
            w.b.poke(0, at, selector.into(), Width::Word);
            let external = u16::from(cause == EXTERNAL);
            refused(&mut w, exception, selector | external);
        }
    }
    // A direct selector of the local table.
    for (opcode, exception) in [
        (0xea, Exception::GeneralProtection),
        (0x9a, Exception::InvalidTss),
    ] {
        let mut w = World::with(&[opcode, 0, 0, 0x0c, 0], true, true, 0);
        w.b.segment(EXTRA_SEGMENT, NEW_TSS, 0x67, 0x89);
        w.b.r.ldtr = Segment {
            base: LOCAL,
            limit: 0x7f,
            selector: NEW_LOCAL,
            access: 0x82,
            big: false,
        };
        refused(&mut w, exception, EXTRA_SEGMENT);
    }
}

#[test]
fn a_jump_or_call_needs_the_level_of_what_it_names() {
    for (cause, exception) in [
        (JUMP, Exception::GeneralProtection),
        (CALL, Exception::InvalidTss),
    ] {
        for (gate, named) in [(false, NEW_TASK), (true, GATE)] {
            for (dpl, level, rpl, allowed) in [
                (0, 0, 0, true),
                (0, 0, 1, false),
                (2, 3, 0, false),
                (2, 2, 2, true),
            ] {
                let mut w = World::new(cause, gate, true, true, level);
                // The level of the segment behind a gate does not count.
                w.b.poke(0, GLOBAL + 0x55, 0x89, Width::Byte);
                let access = if gate { 0x85 } else { 0x89 };
                let entry = GLOBAL + u32::from(named) + 5;
                w.b.poke(0, entry, at(dpl, access).into(), Width::Byte);
                let operand = u32::from(CODE) << 4 | START;
                w.b.poke(0, operand + 3, u32::from(named | rpl), Width::Byte);
                if allowed {
                    assert_eq!(attempt(&mut w).0, Step::Done);
                } else {
                    refused(&mut w, exception, named);
                }
            }
        }
        // The gate is absent; its level is checked first.
        let mut w = World::new(cause, true, true, true, 3);
        let entry = GLOBAL + u32::from(GATE) + 5;
        w.b.poke(0, entry, at(3, 0x05).into(), Width::Byte);
        refused(&mut w, Exception::NotPresent, GATE);
        w.b.poke(0, entry, 0x05, Width::Byte);
        refused(&mut w, exception, GATE);
    }
}

/// A selector slot of the new task, by its place in the 32-bit format.
type Broken = (usize, u16, Option<(u16, u8)>, Exception, u16);

#[test]
fn bad_selectors_fault_in_the_new_task() {
    use Exception::{InvalidTss, NotPresent, Stack as StackFault};
    const LDT: usize = 6;
    let [es, cs, ss, ds] = [0, 1, 2, 3];
    let cases: [Broken; 23] = [
        // Slot, selector, change of its access byte, exception, code.
        (LDT, NEW_LOCAL | 4, None, InvalidTss, NEW_LOCAL | 4),
        (LDT, 0x80, None, InvalidTss, 0x80),
        (LDT, DATA_SEGMENT, None, InvalidTss, DATA_SEGMENT),
        (
            LDT,
            NEW_LOCAL,
            Some((NEW_LOCAL, 0x02)),
            InvalidTss,
            NEW_LOCAL,
        ),
        (cs, 0, None, InvalidTss, 0),
        (cs, TARGET | 3, None, InvalidTss, TARGET),
        (cs, TARGET | 1, None, InvalidTss, TARGET),
        (cs, INNER | 2, None, InvalidTss, INNER),
        (cs, TARGET | 2, Some((TARGET, 0x5a)), NotPresent, TARGET),
        (cs, TARGET | 2, Some((TARGET, 0xfe)), InvalidTss, TARGET),
        // Absent and with a wrong level: absent comes first.
        (cs, TARGET | 2, Some((TARGET, 0x7a)), NotPresent, TARGET),
        (ss, INNER | 2, Some((INNER, 0x72)), StackFault, INNER),
        (
            ds,
            DATA_SEGMENT,
            Some((DATA_SEGMENT, 0x12)),
            NotPresent,
            DATA_SEGMENT,
        ),
        (ss, 0, None, InvalidTss, 0),
        (ss, INNER | 3, None, InvalidTss, INNER),
        (ss, INNER | 2, Some((INNER, 0xd0)), InvalidTss, INNER),
        (ss, INNER | 2, Some((INNER, 0xf2)), InvalidTss, INNER),
        (ss, INNER | 2, Some((INNER, 0x52)), StackFault, INNER),
        (ds, 0x80, None, InvalidTss, 0x80),
        (
            ds,
            DATA_SEGMENT,
            Some((DATA_SEGMENT, 0xb2)),
            InvalidTss,
            DATA_SEGMENT,
        ),
        (
            ds,
            DATA_SEGMENT,
            Some((DATA_SEGMENT, 0xf8)),
            InvalidTss,
            DATA_SEGMENT,
        ),
        (
            ds,
            DATA_SEGMENT,
            Some((DATA_SEGMENT, 0x72)),
            NotPresent,
            DATA_SEGMENT,
        ),
        (es, EXTRA_SEGMENT | 3, None, InvalidTss, EXTRA_SEGMENT),
    ];
    each(|cause, w| {
        let World {
            new_wide, old_wide, ..
        } = w;
        let level = w.b.r.level;
        let external = u16::from(cause == EXTERNAL);
        for (slot, selector, change, exception, code) in cases {
            let mut w = World::new(cause, true, old_wide, new_wide, level);
            let slot = if slot == LDT && !new_wide { 4 } else { slot };
            w.set(SEGMENTS + slot, selector.into());
            if let Some((entry, access)) = change {
                w.b.poke(0, GLOBAL + u32::from(entry) + 5, access.into(), Width::Byte);
            }
            let (step, effect) = attempt(&mut w);
            let code = code | external;
            assert_eq!(step, Step::Fault(Fault { exception, code }));
            assert!(matches!(effect, Effect::TaskSwitch { .. }));
            // The switch is complete but for the segments.
            let r = &w.b.r;
            assert_eq!((r.eip, r.tr.selector), (ENTRY, NEW_TASK));
            assert_eq!(r.gpr[4] & 0xffff, NEW_SP);
            assert!(w.busy(NEW_TASK));
            assert_eq!(
                w.busy(OLD_TASK),
                matches!(cause, CALL | SOFTWARE | EXTERNAL)
            );
            // The segments behind the bad one are visible but not loaded.
            let gs = Seg::Gs as usize;
            assert_eq!(r.seg[gs], Segment::default());
            if slot != 0 {
                assert_eq!(r.seg[0].selector, EXTRA_SEGMENT | 2);
                assert_eq!(r.seg[0].access, 0);
            }
        }
    });
}

#[test]
fn conforming_code_keeps_the_level_of_its_selector() {
    let mut w = World::new(JUMP, false, true, true, 0);
    w.b.segment(TARGET, 0x1000, 0x0fff, 0x9e);
    w.step();
    assert_eq!((w.b.r.eip, w.b.r.level), (ENTRY, 2));
    assert_eq!(w.b.r.seg[Seg::Cs as usize].selector, TARGET | 2);
}

#[test]
fn an_entry_outside_the_code_faults_in_the_new_task() {
    each(|cause, mut w| {
        let exception = if cause == CALL {
            Exception::InvalidTss
        } else {
            Exception::GeneralProtection
        };
        w.set(0, 0x1000);
        let (step, _) = attempt(&mut w);
        assert_eq!(step, Step::Fault(Fault { exception, code: 0 }));
        assert_eq!((w.b.r.eip, w.b.r.level), (0x1000, 2));
        assert_eq!(w.b.r.seg[Seg::Cs as usize].base, 0x1000);
    });
}

#[test]
fn the_handler_returns_to_the_task_that_faulted() {
    each(|cause, w| {
        let World {
            new_wide, old_wide, ..
        } = w;
        let level = w.b.r.level;
        // Before the commit point: the instruction, or the interrupted place.
        let mut w = World::new(cause, false, old_wide, new_wide, level);
        w.kind(NEW_TASK, new_wide, cause != RETURN);
        let vector = if cause == JUMP && !w.line { 13 } else { 10 };
        w.handler(vector);
        assert_eq!(w.step(), Event::Interrupt(vector));
        let external = u32::from(cause == EXTERNAL);
        assert_eq!(w.frame(0), u32::from(NEW_TASK) | external);
        assert_eq!(w.frame(1), START);
        assert_eq!(w.b.r.tr.selector, OLD_TASK);

        // Behind it: the first instruction of the new task.
        let mut w = World::new(cause, false, old_wide, new_wide, level);
        w.set(SEGMENTS + Seg::Ds as usize, 0x80);
        w.handler(10);
        assert_eq!(w.step(), Event::Interrupt(10));
        assert_eq!(w.frame(0), 0x80 | external);
        assert_eq!(w.frame(1), ENTRY);
        assert_eq!(w.frame(2), u32::from(TARGET | 2));
        assert_eq!(w.frame(3) & RF, RF);
        assert_eq!(w.b.r.tr.selector, NEW_TASK);
        // The handler repairs the selector by ignoring it, and returns.
        w.line = false;
        w.b.r.gpr[4] += 4;
        w.b.r.eflags &= !NT;
        assert_eq!(w.step(), Event::Instruction);
        assert_eq!((w.b.r.eip, w.b.r.level), (ENTRY, 2));
    });
}

/// A fault with an error code whose handler is a task: `MOV AX, [0]` with a
/// null `DS`.
fn faulting(old_wide: bool, new_wide: bool) -> World {
    let mut w = World::with(&[0xa1, 0, 0], old_wide, new_wide, 3);
    w.b.gate(IDT + 8 * 13, NEW_TASK, 0, 0x85, 0);
    w
}

#[test]
fn an_exception_gives_its_code_to_the_new_task() {
    for old_wide in [false, true] {
        for new_wide in [false, true] {
            let mut w = faulting(old_wide, new_wide);
            // A code of another value than 0: a segment that is not there.
            w.b.code(&[0x8e, 0xd8]);
            w.b.r.gpr[0] = 0x83;
            let flags = w.b.r.eflags;
            assert_eq!(w.step(), Event::Interrupt(13));
            let size = width(new_wide);
            let top = NEW_SP - size.bytes();
            assert_eq!(w.b.r.gpr[4] & 0xffff, top);
            assert_eq!(w.b.peek(0, NEW_STACK + top, size), 0x80);
            assert_eq!(w.saved(0), START);
            let expected = if old_wide { flags | RF } else { flags & 0xffff };
            assert_eq!(w.saved(FLAGS), expected);
        }
    }
    // An exception without a code, and a software interrupt of its vector.
    for (code, vector, next) in [(&[0x0f, 0xff], 6, 0), (&[0xcd, 13], 13, 2)] {
        let mut w = World::with(code, true, true, 3);
        let gate = IDT + 8 * vector;
        w.b.gate(gate, NEW_TASK, 0, at(3, 0x85), 0);
        assert_eq!(w.step(), Event::Interrupt(vector as u8));
        assert_eq!((w.b.r.gpr[4], w.saved(0)), (NEW_SP, START + next));
    }
}

#[test]
fn an_error_code_needs_room_in_the_new_task() {
    let mut w = faulting(true, true);
    w.set(GENERAL + 4, 0x1004);
    // The offset is wrong too, but the stack comes first.
    w.set(0, 0x1000);
    let mut other = faulting(true, true);
    other.set(0, 0x1000);
    for (w, exception, pointer) in [
        (&mut w, Exception::Stack, 0x1004),
        // With room, the code is on the stack before the offset is checked.
        (&mut other, Exception::GeneralProtection, NEW_SP - 4),
    ] {
        let mut b = Bench::protected(&[], 0);
        core::mem::swap(&mut b, &mut w.b);
        let call = Call {
            vector: 13,
            next: START,
            fault: Some(Fault {
                exception: Exception::GeneralProtection,
                code: 0x80,
            }),
            source: Source::Event,
            external: false,
            #[cfg(feature = "census")]
            instruction: None,
        };
        let before = (b.r, b.ram.bytes.clone());
        let (step, ..) = gate::call(&mut b.r, &mut b.tlb, &mut Port::new(&mut b.ram), &call);
        assert_eq!(step, Step::Fault(Fault::new(exception)));
        assert_eq!(b.r.gpr[4], pointer);
        if exception == Exception::GeneralProtection {
            assert_eq!(b.peek(0, NEW_STACK + pointer, Width::Dword), 0x80);
        }
        (b.r, b.ram.bytes) = before;
        core::mem::swap(&mut b, &mut w.b);
    }
    w.b.gate(IDT + 8 * 12, HANDLER_CODE, HANDLER, 0x8e, 0);
    w.b.gate(IDT + 8 * 8, HANDLER_CODE, HANDLER, 0x8e, 0);
    // The second fault makes a double fault, whose frame has no room either.
    assert_eq!(w.step(), Event::Shutdown);
    assert_eq!((w.b.r.tr.selector, w.b.r.eip), (NEW_TASK, 0x1000));
}

#[test]
fn a_double_fault_can_have_its_own_task() {
    // The stack of the program has no room for a frame.
    let mut w = World::with(&[0xa1, 0, 0], true, true, 0);
    w.b.r.gpr[4] = 2;
    w.b.r.seg[Seg::Ss as usize].limit = 0x0fff;
    w.handler(13);
    w.b.gate(IDT + 8 * 8, NEW_TASK, 0, 0x85, 0);
    assert_eq!(w.step(), Event::Interrupt(8));
    assert_eq!(w.b.r.tr.selector, NEW_TASK);
    assert_eq!(w.frame(0), 0);
    assert_eq!((w.saved(0), w.saved(GENERAL + 4)), (START, 2));
}

/// A new task in virtual 8086 mode.
fn virtual_task(cause: usize) -> World {
    let mut w = World::new(cause, false, true, true, 0);
    w.set(FLAGS, VM | IF | FLAGS_ONES);
    let segments = [0x0801, 0x0100, 0x0700, 0x0803, 0x0104, 0x0c05];
    for (index, selector) in segments.into_iter().enumerate() {
        w.set(SEGMENTS + index, selector);
    }
    w
}

#[test]
fn a_task_can_run_in_virtual_8086_mode() {
    for cause in [JUMP, CALL, SOFTWARE, EXTERNAL, RETURN] {
        let mut w = virtual_task(cause);
        w.step();
        let r = w.b.r;
        assert_eq!((r.cpl(), r.level, r.eip), (3, 3, ENTRY));
        assert_eq!(r.eflags & (VM | IF), VM | IF);
        assert_eq!(r.ldtr.base, LOCAL);
        for (index, selector) in [0x0801, 0x0100, 0x0700, 0x0803, 0x0104, 0x0c05]
            .into_iter()
            .enumerate()
        {
            assert_eq!(r.seg[index], Segment::real(selector, VIRTUAL_ACCESS));
        }
    }
    // The local table is checked, and the offset against FFFFh.
    let mut w = virtual_task(JUMP);
    w.set(SEGMENTS + 6, TARGET.into());
    let code = TARGET;
    let exception = Exception::InvalidTss;
    assert_eq!(attempt(&mut w).0, Step::Fault(Fault { exception, code }));
    let mut w = virtual_task(JUMP);
    w.set(0, 0x1_0000);
    let exception = Exception::GeneralProtection;
    assert_eq!(attempt(&mut w).0, Step::Fault(Fault { exception, code: 0 }));
}

#[test]
fn a_task_gate_leaves_virtual_8086_mode() {
    let mut w = World::with(&[0xcd, LINE], true, true, 3);
    w.b.r.eflags |= VM;
    for (index, segment) in w.b.r.seg.iter_mut().enumerate() {
        *segment = Segment::real([0x0c, 0x100, 0x1000, 0x80, 1, 2][index], VIRTUAL_ACCESS);
    }
    let before = w.b.r;
    assert_eq!(w.step(), Event::Interrupt(LINE));
    assert_eq!((w.b.r.eflags & VM, w.b.r.level), (0, 2));
    assert_eq!(w.saved(FLAGS), before.eflags);
    w.step();
    w.step();
    assert_eq!(w.b.r.seg, before.seg);
    assert_eq!((w.b.r.eflags, w.b.r.eip), (before.eflags, START + 2));
}

#[test]
fn the_16_bit_format_has_no_upper_flags() {
    let mut w = World::new(RETURN, false, true, false, 0);
    w.b.r.eflags |= RF;
    w.step();
    assert_eq!(w.b.r.eflags, NEW_FLAGS);
}

#[test]
fn loaded_flags_keep_the_restart_flag_and_lose_undefined_bits() {
    for cause in [JUMP, CALL, SOFTWARE, EXTERNAL, RETURN] {
        let mut w = World::new(cause, false, true, true, 0);
        w.set(FLAGS, 0xfffd_0000);
        w.step();
        let nested = matches!(cause, CALL | SOFTWARE | EXTERNAL);
        let expected = RF | FLAGS_ONES | if nested { NT } else { 0 };
        assert_eq!(w.b.r.eflags, expected);
        assert!(w.b.r.valid());
    }
    // JMP and IRET take NT from the new segment.
    for cause in [JUMP, RETURN] {
        let mut w = World::new(cause, false, true, true, 0);
        w.set(FLAGS, NT);
        w.step();
        assert_eq!(w.b.r.eflags & NT, NT);
    }
}

#[test]
fn the_trap_bit_stops_before_the_first_instruction() {
    for cause in [JUMP, CALL, SOFTWARE, EXTERNAL, RETURN] {
        let mut w = World::new(cause, false, true, true, 0);
        w.b.poke(0, NEW_TSS + TRAP, 0xffff, Width::Word);
        w.handler(1);
        w.step();
        w.line = false;
        assert_eq!((w.b.r.eip, w.b.r.dr6), (ENTRY, 0));
        assert_eq!(w.step(), Event::Interrupt(1));
        assert_eq!(w.b.r.dr6, DR6_BT);
        assert_eq!(w.frame(0), ENTRY);
    }
    // Other bits of the word do nothing.
    let mut w = World::new(JUMP, false, true, true, 0);
    w.b.poke(0, NEW_TSS + TRAP, 0xfffe, Width::Word);
    w.step();
    assert_eq!(w.step(), Event::Instruction);
}

#[test]
fn single_step_goes_on_into_the_new_task() {
    let mut w = World::new(JUMP, false, true, true, 0);
    w.b.r.eflags |= TF;
    w.b.poke(0, NEW_TSS + TRAP, 1, Width::Word);
    w.handler(1);
    w.step();
    assert_eq!(w.step(), Event::Interrupt(1));
    assert_eq!(w.b.r.dr6, DR6_BT | DR6_BS);
    assert_eq!(w.frame(0), ENTRY);
}

#[test]
fn a_non_maskable_handler_can_be_a_task() {
    let mut w = World::with(&[0x90], true, true, 0);
    w.b.gate(IDT + 8 * 2, NEW_TASK, 0, 0x85, 0);
    w.cpu.nmi();
    assert_eq!(w.step(), Event::Interrupt(2));
    // Another edge waits for the IRET.
    w.cpu.nmi();
    assert_eq!(w.step(), Event::Instruction);
    assert_eq!(w.step(), Event::Instruction);
    assert_eq!(w.b.r.tr.selector, OLD_TASK);
    assert_eq!(w.step(), Event::Interrupt(2));
    assert_eq!(w.b.r.eip, ENTRY + 2);
}

#[test]
fn a_return_that_faults_in_the_old_task_ends_the_block() {
    let mut w = World::with(&[0x90], true, true, 0);
    w.b.gate(IDT + 8 * 2, NEW_TASK, 0, 0x85, 0);
    w.handler(10);
    w.cpu.nmi();
    assert_eq!(w.step(), Event::Interrupt(2));
    // `DS` of the old task becomes bad, and another edge waits.
    w.b.poke(0, TSS + 0x54, 0x80, Width::Dword);
    w.cpu.nmi();
    assert_eq!(w.step(), Event::Instruction);
    assert_eq!(w.step(), Event::Interrupt(10));
    assert_eq!((w.b.r.tr.selector, w.b.r.eip), (OLD_TASK, HANDLER));
    assert_eq!((w.frame(0), w.frame(1)), (0x80, START));
    assert_eq!(w.step(), Event::Interrupt(2));
}

/// Turn paging on. The directory at `directory` maps the first 128 KiB to
/// themselves through a table behind it.
fn map(w: &mut World, directory: u32) {
    let table = directory + 0x1000;
    w.b.poke(0, directory, table | 7, Width::Dword);
    for page in 0..32 {
        w.b.poke(0, table + 4 * page, page << 12 | 7, Width::Dword);
    }
    w.b.r.cr0 |= CR0_PG;
}

const DIRECTORY: u32 = 0xc000;
const OTHER: u32 = 0xe000;

/// A jump with paging on, between tasks with their own directories.
fn paged() -> World {
    let mut w = World::new(JUMP, false, true, true, 0);
    map(&mut w, DIRECTORY);
    map(&mut w, OTHER);
    w.b.r.cr3 = DIRECTORY;
    w.b.poke(0, NEW_TSS + CR3, OTHER | 0xfff, Width::Dword);
    w
}

#[test]
fn a_task_brings_its_page_directory() {
    let mut w = paged();
    // The new task sees another page at 1000h.
    w.b.poke(0, OTHER + 0x1004, 0x1_0007, Width::Dword);
    w.b.poke(0, 0x1_0000 + ENTRY, 0x4b, Width::Byte);
    assert_eq!(w.step(), Event::Instruction);
    assert_eq!(w.b.r.cr3, OTHER);
    let before = w.b.r.gpr[3];
    assert_eq!(w.step(), Event::Instruction);
    assert_eq!(w.b.r.gpr[3] & 0xffff, (before - 1) & 0xffff);

    // The same directory keeps the translations.
    let mut w = paged();
    w.b.poke(0, NEW_TSS + CR3, DIRECTORY, Width::Dword);
    let r: &mut Registers = &mut w.b.r;
    r.eip = START;
    let (step, _) = attempt(&mut w);
    assert_eq!(step, Step::Done);
    w.b.poke(0, DIRECTORY, 0, Width::Dword);
    assert_eq!(attempt(&mut w).0, Step::Done);
}

#[test]
fn a_page_fault_belongs_to_the_task_that_runs() {
    // One of the two segments, or its table entry, is absent: the old task.
    for page in [4, 6] {
        let mut w = paged();
        w.b.r.tr.base = if page == 6 { 0x5fc0 } else { TSS };
        w.b.poke(0, DIRECTORY + 0x1000 + 4 * page, 0, Width::Dword);
        let (step, effect) = attempt(&mut w);
        let Step::Fault(fault) = step else {
            panic!("{step:?}");
        };
        // The table entry is read, the saved state is written.
        let (code, address) = if page == 4 {
            (0, GLOBAL + u32::from(NEW_TASK))
        } else {
            (2, 0x6000)
        };
        assert_eq!((fault.exception, fault.code), (Exception::PageFault, code));
        assert_eq!(w.b.r.cr2, address);
        assert_eq!(effect, Effect::None);
        assert_eq!((w.b.r.eip, w.b.r.tr.selector), (START, OLD_TASK));
        assert_eq!(w.b.r.cr3, DIRECTORY);
        assert_eq!(w.b.peek(0, 0x5fc0 + 0x20, Width::Dword), 0);
        assert!(w.busy(OLD_TASK) && !w.busy(NEW_TASK));
    }
    // The global table is absent in the new directory: the new task.
    let mut w = paged();
    w.b.poke(0, OTHER + 0x1000 + 4 * 4, 0, Width::Dword);
    let (step, effect) = attempt(&mut w);
    let fault = Fault {
        exception: Exception::PageFault,
        code: 0,
    };
    assert_eq!(step, Step::Fault(fault));
    assert!(matches!(effect, Effect::TaskSwitch { .. }));
    assert_eq!((w.b.r.eip, w.b.r.tr.selector), (ENTRY, NEW_TASK));
    assert_eq!(w.b.r.cr2, GLOBAL + u32::from(NEW_LOCAL));
}

#[test]
fn only_fields_that_the_switch_uses_need_a_page() {
    const PAGE: u32 = 0x1d;
    let absent = |w: &mut World| w.b.poke(0, DIRECTORY + 0x1000 + 4 * PAGE, 0, Width::Dword);

    // The slot of the local table starts the absent page: the old task keeps it.
    let mut w = paged();
    w.b.r.tr.base = (PAGE << 12) - 0x60;
    absent(&mut w);
    assert_eq!(attempt(&mut w).0, Step::Done);
    // One slot earlier, `GS` would be saved there.
    let mut w = paged();
    w.b.r.tr.base = (PAGE << 12) - 0x5c;
    absent(&mut w);
    assert!(matches!(attempt(&mut w).0, Step::Fault(_)));

    // Only the link of the new segment is on the absent page.
    for cause in [JUMP, CALL, RETURN] {
        let mut w = World::new(cause, false, true, true, 0);
        map(&mut w, DIRECTORY);
        w.b.r.cr3 = DIRECTORY;
        w.b.poke(0, NEW_TSS + CR3, DIRECTORY, Width::Dword);
        let base = ((PAGE + 1) << 12) - CR3;
        for offset in 0..0x68 {
            let byte = w.b.peek(0, NEW_TSS + offset, Width::Byte);
            w.b.poke(0, base + offset, byte, Width::Byte);
        }
        w.b.segment(NEW_TASK, base, 0x67, 0);
        w.kind(NEW_TASK, true, cause == RETURN);
        absent(&mut w);
        let (step, _) = attempt(&mut w);
        assert_eq!(step == Step::Done, cause != CALL, "{step:?}");
    }
}

#[cfg(feature = "census")]
#[test]
fn the_census_counts_switches_and_forgets_undefined_flags() {
    extern crate std;
    use crate::census::Census;
    use std::{borrow::ToOwned, string::ToString, vec::Vec};

    let report = |code: &[u8], steps| {
        let mut w = World::with(code, true, true, 0);
        // SETS AL at the start of the new task.
        w.b.poke(0, 0x1000 + ENTRY, 0x00c0_980f, Width::Dword);
        w.b.gate(IDT + 8 * 4, NEW_TASK, 0, at(3, 0x85), 0);
        w.cpu.registers = w.b.r;
        let mut census = Census::new();
        let mut port = Port::counted(&mut w.b.ram, &mut census);
        for _ in 0..steps {
            let event = w.cpu.step(&mut port, false);
            assert!(matches!(event, Event::Instruction | Event::Interrupt(4)));
        }
        let report = census.report("-").to_string();
        report
            .lines()
            .filter(|line| {
                ["far.", "segment.tss", "segment.ldt", "undefined_read."]
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
            })
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let [low, high] = NEW_TASK.to_le_bytes();
    // MUL AL leaves SF undefined.
    assert_eq!(
        report(&[0xf6, 0xe0, 0x0f, 0x98, 0xc0], 2),
        ["undefined_read.sf\t1"]
    );
    assert_eq!(
        report(&[0xf6, 0xe0, 0x9a, 0, 0, low, high], 3),
        [
            "segment.ldt\t1",
            "segment.tss\t1",
            "far.task_call.changed\t1"
        ]
    );
    // SHL AL, 2 leaves OF undefined, and set for AAh. INTO reads it.
    assert_eq!(
        report(&[0xc0, 0xe0, 2, 0xce], 3),
        [
            "segment.ldt\t1",
            "segment.tss\t1",
            "far.task_interrupt.changed\t1",
            "undefined_read.of\t1"
        ]
    );
}

fn clocks(mut w: World) -> u32 {
    w.cpu.registers = w.b.r;
    w.cpu.warm(&mut w.b.ram);
    let mut port = Port::new(&mut w.b.ram);
    w.cpu.step(&mut port, w.line);
    port.clock()
}

#[test]
fn clocks_of_a_task_switch() {
    // From a 286 task to a 286 and a 386 one, then from a 386 task. An
    // interrupt from outside has its acknowledge cycles too.
    for (cause, counts) in [
        (JUMP, [285, 310, 285, 392]),
        (CALL, [285, 310, 285, 392]),
        (SOFTWARE, [438, 465, 440, 467]),
        (EXTERNAL, [8 + 382, 8 + 409, 8 + 384, 8 + 411]),
        (RETURN, [285, 318, 324, 328]),
    ] {
        for gate in [false, true] {
            let formats = [(false, false), (false, true), (true, false), (true, true)];
            let found = formats.map(|(old, new)| clocks(World::new(cause, gate, old, new, 0)));
            assert_eq!(found, counts);
        }
    }
    for (cause, count) in [
        (JUMP, 395),
        (CALL, 309),
        (SOFTWARE, 384),
        (EXTERNAL, 8 + 328),
        (RETURN, 377),
    ] {
        assert_eq!(clocks(virtual_task(cause)), count);
    }
    // CALL and JMP far CS:[206h]
    for (field, count) in [(3, 399), (5, 328)] {
        let [low, high] = NEW_TASK.to_le_bytes();
        let code = [0x2e, 0xff, 0x06 | field << 3, 6, 2, 0x90, 0, 0, low, high];
        assert_eq!(clocks(World::with(&code, true, true, 0)), count);
    }
    // INT n in virtual 8086 mode.
    let mut w = World::with(&[0xcd, LINE], true, true, 3);
    w.b.r.eflags |= VM;
    w.b.r.seg = w.b.r.seg.map(|s| Segment::real(s.selector, VIRTUAL_ACCESS));
    w.b.r.seg[Seg::Cs as usize] = Segment::real(CODE, VIRTUAL_ACCESS);
    assert_eq!(clocks(w), 472);
}

#[test]
fn a_fault_of_the_new_task_comes_after_the_whole_switch() {
    // A data segment outside the table: the handler runs in the new task.
    for (cause, count) in [(JUMP, 392), (SOFTWARE, 467)] {
        let mut w = World::new(cause, false, true, true, 0);
        w.handler(Exception::InvalidTss.vector());
        w.set(SEGMENTS + 3, 0x0ff8);
        let clocks = clocks(w);
        assert!(clocks >= count + 71, "{clocks}");
    }
}
