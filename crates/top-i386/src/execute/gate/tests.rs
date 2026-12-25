// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::cpu::{Cpu, Event};
use crate::exception::Outcome;
use crate::execute::bench::{
    Bench, CODE, DATA, NEW_SP, NEW_STACK, STACK, START, TABLE_LIMIT, TSS, at,
};
use crate::regs::{IOPL, Segment, VIRTUAL_ACCESS};
use top_x86::{CF, OF};

/// Table entries of the tests, without `RPL`.
const TARGET: u16 = 0x20;
const INNER: u16 = 0x30;
/// Segments that describe those the program starts in.
const BACK: u16 = 0x38;
const BACK_STACK: u16 = 0x40;

/// Linear address of the interrupt table.
const IDT: u32 = 0x3000;
const HANDLER: u32 = 0x0444;
/// Vector of the interrupt controller and of the software interrupts.
const LINE: u8 = 0x21;

const INTERRUPT16: u8 = 0x86;
const TRAP16: u8 = 0x87;
const INTERRUPT32: u8 = 0x8e;
const TRAP32: u8 = 0x8f;
const CODE_SEGMENT: u8 = 0x9a;
const CONFORMING: u8 = 0x9e;

struct Machine {
    b: Bench,
    cpu: Cpu,
    line: bool,
}

impl Machine {
    /// Code at a level. Its handlers run in `TARGET`, at base 1000h.
    fn new(code: &[u8], level: u8) -> Self {
        let mut b = Bench::protected(code, level);
        b.r.idtr.base = IDT;
        b.r.idtr.limit = 0x07ff;
        b.r.seg[Seg::Cs as usize].selector = BACK | u16::from(level);
        b.r.seg[Seg::Cs as usize].access = at(level, 0x9b);
        b.r.seg[Seg::Ss as usize].selector = BACK_STACK | u16::from(level);
        b.r.seg[Seg::Ss as usize].access = at(level, 0x93);
        b.segment(BACK, u32::from(CODE) << 4, 0xffff, at(level, 0x9b));
        b.segment(BACK_STACK, u32::from(STACK) << 4, 0xffff, at(level, 0x93));
        b.segment(TARGET, 0x1000, 0x0fff, CODE_SEGMENT);
        b.ram.vector = LINE.into();
        // IRET with either operand size.
        b.poke(0, 0x1000 + HANDLER, 0xcf66, Width::Word);
        Self {
            b,
            cpu: Cpu::reset(),
            line: false,
        }
    }

    fn gate(&mut self, vector: u8, access: u8) {
        self.b
            .gate(IDT + 8 * u32::from(vector), TARGET, HANDLER, access, 0);
    }

    fn step(&mut self) -> Event {
        self.cpu.registers = self.b.r;
        let event = self.cpu.step(&mut Port::new(&mut self.b.ram), self.line);
        self.b.r = self.cpu.registers;
        event
    }

    fn enters(&mut self, vector: u8) {
        assert_eq!(self.step(), Event::Interrupt(vector));
    }

    /// Slot `index` of the frame.
    fn slot(&self, index: u32, wide: bool) -> u32 {
        let r = &self.b.r;
        let width = width(wide);
        let base = r.seg[Seg::Ss as usize].base + r.stack_pointer();
        self.b.peek(0, base + index * width.bytes(), width)
    }
}

/// Code, interrupt input, vector, return address, error code.
type Cause = (&'static [u8], bool, u8, u32, Option<u32>);

/// Ways to call a handler: software, controller, fault with an error code,
/// fault without one.
const CAUSES: [Cause; 4] = [
    (&[0xcd, LINE], false, LINE, START + 2, None),
    (&[0x90], true, LINE, START, None),
    // MOV AX, [FFFFh]
    (&[0xa1, 0xff, 0xff], false, 13, START, Some(0)),
    (&[0x0f, 0xff], false, 6, START, None),
];

#[test]
fn entry_and_return_at_every_level() {
    for (code, line, vector, next, error) in CAUSES {
        for kind in [INTERRUPT16, TRAP16, INTERRUPT32, TRAP32] {
            for (level, target) in [(0, 0), (3, 3), (3, 0), (2, 1)] {
                for wide_task in [false, true] {
                    let mut m = Machine::new(code, level);
                    m.line = line;
                    m.gate(vector, at(3, kind));
                    m.b.segment(TARGET, 0x1000, 0x0fff, at(target, CODE_SEGMENT));
                    m.b.task_stack(wide_task, target, INNER);
                    m.b.r.gpr[gpr::ESP] = 0x0000_1000;
                    m.b.r.eflags |= IF | TF | NT | CF | IOPL;
                    let before = m.b.r;
                    m.enters(vector);
                    m.line = false;

                    let wide = kind & 8 != 0;
                    let inner = target != level;
                    let r = m.b.r;
                    assert_eq!((r.eip, r.level), (HANDLER, target));
                    let cs = r.seg[Seg::Cs as usize];
                    assert_eq!(cs.selector, TARGET | u16::from(target));
                    assert_eq!((cs.base, cs.access & 1), (0x1000, 1));
                    let kept = if kind & 1 == 0 { 0 } else { IF };
                    let cleared = IF | TF | NT;
                    assert_eq!(r.eflags, before.eflags & !cleared | kept);

                    let skip = u32::from(error.is_some());
                    if let Some(error) = error {
                        assert_eq!(m.slot(0, wide), error);
                    }
                    assert_eq!(m.slot(skip, wide), next);
                    let old = before.seg[Seg::Cs as usize].selector;
                    assert_eq!(m.slot(skip + 1, wide), old.into());
                    let restart = if wide && matches!(vector, 6 | 13) {
                        RF
                    } else {
                        0
                    };
                    let image = before.eflags | restart;
                    let mask = width(wide).mask();
                    assert_eq!(m.slot(skip + 2, wide), image & mask);
                    let count = 3 + skip + if inner { 2 } else { 0 };
                    let top = if inner { NEW_SP } else { 0x1000 };
                    assert_eq!(r.gpr[gpr::ESP], top - count * width(wide).bytes());
                    let ss = r.seg[Seg::Ss as usize];
                    if inner {
                        assert_eq!(ss.selector, INNER | u16::from(target));
                        assert_eq!(ss.base, NEW_STACK);
                        assert_eq!(m.slot(skip + 3, wide), 0x1000);
                        let old = before.seg[Seg::Ss as usize].selector;
                        assert_eq!(m.slot(skip + 4, wide), old.into());
                    } else {
                        assert_eq!(ss, before.seg[Seg::Ss as usize]);
                    }

                    // The handler drops the error code and returns.
                    m.b.r.gpr[gpr::ESP] += skip * width(wide).bytes();
                    m.b.r.eip += u32::from(!wide);
                    assert_eq!(m.step(), Event::Instruction);
                    let mut expected = before;
                    expected.eip = next;
                    expected.eflags |= restart;
                    assert_eq!(m.b.r.seg[Seg::Cs as usize], expected.seg[Seg::Cs as usize]);
                    assert_eq!(m.b.r.seg[Seg::Ss as usize], expected.seg[Seg::Ss as usize]);
                    assert_eq!(m.b.r.gpr, expected.gpr);
                    assert_eq!((m.b.r.eip, m.b.r.eflags), (expected.eip, expected.eflags));
                    assert_eq!(m.b.r.level, level);
                }
            }
        }
    }
}

/// Deliver the vector `LINE` with a call that must fault. No register and no
/// memory changes.
fn refused(mut m: Machine, external: bool) -> Fault {
    let before = m.b.r;
    let memory = m.b.ram.bytes.clone();
    let event = Call {
        vector: LINE,
        next: START,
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
    let step = call(
        &mut m.b.r,
        &mut m.b.tlb,
        &mut Port::new(&mut m.b.ram),
        &event,
    );
    assert_eq!(m.b.r, before);
    assert_eq!(m.b.ram.bytes, memory);
    let (Step::Fault(fault), Effect::None, _) = step else {
        panic!("{step:?}");
    };
    fault
}

const GENERAL: Exception = Exception::GeneralProtection;
const ABSENT: Exception = Exception::NotPresent;
const TASK: Exception = Exception::InvalidTss;

fn check_both(prepare: impl Fn(&mut Machine), exception: Exception, code: u16, bit: bool) {
    for external in [false, true] {
        let mut m = Machine::new(&[], 2);
        m.gate(LINE, at(3, INTERRUPT32));
        m.b.task_stack(true, 0, INNER);
        prepare(&mut m);
        let code = code | u16::from(external && bit);
        assert_eq!(refused(m, external), Fault { exception, code });
    }
}

#[test]
fn checks_of_the_gate() {
    let entry = 8 * u16::from(LINE) + 2;
    let entry_is = |access: u8, exception| {
        check_both(|m| m.gate(LINE, access), exception, entry, true);
    };
    for kind in [0x80, 0x81, 0x82, 0x84, 0x8c, 0x8a, 0x8d, 0x9a, 0x92] {
        entry_is(at(3, kind), GENERAL);
        // The type comes before the present bit.
        entry_is(at(3, kind & 0x7f), GENERAL);
    }
    entry_is(at(3, 0x0e), ABSENT);
    entry_is(at(3, 0x05), ABSENT);
    for limit in [8 * u16::from(LINE) + 6, 0] {
        check_both(|m| m.b.r.idtr.limit = limit, GENERAL, entry, true);
    }
    // The level counts for software only.
    let machine = |access| {
        let mut m = Machine::new(&[], 2);
        m.gate(LINE, access);
        m.b.task_stack(true, 0, INNER);
        m
    };
    let fault = |exception, code| Fault { exception, code };
    assert_eq!(refused(machine(at(1, 0x8e)), false), fault(GENERAL, entry));
    assert_eq!(refused(machine(at(1, 0x0e)), false), fault(GENERAL, entry));
    assert_eq!(
        refused(machine(at(1, 0x0e)), true),
        fault(ABSENT, entry | 1)
    );
    let mut m = machine(at(1, 0x8e));
    m.line = true;
    m.b.r.eflags |= IF;
    m.enters(LINE);
    // The last byte of the entry is the last of the table.
    let mut m = machine(at(3, 0x8e));
    m.b.r.idtr.limit = 8 * u16::from(LINE) + 7;
    m.b.code(&[0xcd, LINE]);
    m.enters(LINE);
}

#[test]
fn checks_of_the_target() {
    let selector = |selector| {
        move |m: &mut Machine| {
            m.b.gate(IDT + 8 * u32::from(LINE), selector, HANDLER, at(3, 0x8e), 0);
        }
    };
    check_both(selector(0x0003), GENERAL, 0, true);
    check_both(selector(TABLE_LIMIT + 1), GENERAL, 0x80, true);
    for (access, exception) in [
        (0x92, GENERAL),
        (0x82, GENERAL),
        (0x12, GENERAL),
        (0x1a, ABSENT),
        // The present bit comes before the level.
        (at(3, 0x1a), ABSENT),
        (at(3, CODE_SEGMENT), GENERAL),
        (at(3, CONFORMING), GENERAL),
    ] {
        let prepare = |m: &mut Machine| m.b.segment(TARGET, 0x1000, 0x0fff, access);
        check_both(prepare, exception, TARGET, true);
    }
    // The offset comes last and has code 0.
    let limit = |m: &mut Machine| m.b.segment(TARGET, 0x1000, 0x0443, CODE_SEGMENT);
    check_both(limit, GENERAL, 0, false);
}

#[test]
fn checks_of_the_inner_stack() {
    let selector =
        |selector: u32| move |m: &mut Machine| m.b.poke(0, TSS + 8, selector, Width::Word);
    check_both(selector(0), GENERAL, 0, true);
    check_both(selector(0x80), TASK, 0x80, true);
    check_both(selector(INNER as u32 | 1), TASK, INNER, true);
    for (access, exception) in [
        (at(1, 0x92), TASK),
        (0x90, TASK),
        (0x9a, TASK),
        (0x10, TASK),
        (0x12, Exception::Stack),
    ] {
        let prepare = |m: &mut Machine| m.b.segment(INNER, NEW_STACK, 0x0fff, access);
        check_both(prepare, exception, INNER, true);
    }
    check_both(|m| m.b.r.tr.limit = 9 - 1, TASK, 0x48, true);
}

#[test]
fn the_whole_frame_needs_room() {
    // Gate, level of the program, whether the event has an error code, bytes.
    for (kind, level, error, bytes) in [
        (0x86, 0, false, 6),
        (0x86, 0, true, 8),
        (0x8e, 0, false, 12),
        (0x8e, 0, true, 16),
        (0x86, 3, false, 10),
        (0x86, 3, true, 12),
        (0x8e, 3, false, 20),
        (0x8e, 3, true, 24),
    ] {
        for room in [bytes, bytes - 1] {
            let mut m = Machine::new(&[], level);
            m.gate(13, kind);
            m.b.task_stack(true, 0, INNER);
            // Expand-down stacks above 0FFh.
            m.b.segment(INNER, NEW_STACK, 0x00ff, 0x96);
            m.b.poke(0, TSS + 4, 0x100 + room, Width::Word);
            m.b.r.gpr[gpr::ESP] = 0x100 + room;
            m.b.r.seg[Seg::Ss as usize].access |= 4;
            m.b.r.seg[Seg::Ss as usize].limit = 0xff;
            let event = Call {
                vector: 13,
                next: START,
                fault: error.then_some(Fault::new(GENERAL)),
                source: Source::Event,
                external: true,
                #[cfg(feature = "census")]
                instruction: None,
            };
            let step = call(
                &mut m.b.r,
                &mut m.b.tlb,
                &mut Port::new(&mut m.b.ram),
                &event,
            );
            let expected = if room == bytes {
                Step::Done
            } else {
                Step::Fault(Fault::new(Exception::Stack))
            };
            assert_eq!(step.0, expected, "{kind:x} {level} {error} {room}");
        }
    }
}

#[test]
fn conforming_handlers_keep_the_level() {
    let mut m = Machine::new(&[0xcd, LINE], 3);
    m.gate(LINE, at(3, INTERRUPT16));
    m.b.segment(TARGET, 0x1000, 0x0fff, CONFORMING);
    m.enters(LINE);
    assert_eq!((m.b.r.level, m.b.r.gpr[gpr::ESP]), (3, 0x0ffa));
    assert_eq!(m.b.r.seg[Seg::Cs as usize].selector, TARGET | 3);
}

#[test]
fn a_fault_in_the_delivery_calls_its_own_handler() {
    // No gate for the vector: exception 13 with the code of the entry.
    for (code, line, bit) in [(&[0xcd, LINE], false, 0), (&[0x90, 0x90], true, 1)] {
        let mut m = Machine::new(code, 0);
        m.line = line;
        m.b.r.eflags |= IF;
        m.gate(13, INTERRUPT32);
        m.enters(13);
        assert_eq!(m.slot(0, true), 8 * u32::from(LINE) + 2 + bit);
        assert_eq!(m.slot(1, true), START);
        assert_eq!(m.slot(3, true), 2 | IF | RF);
    }
    // An undefined opcode is benign, so its missing gate is one more fault.
    let mut m = Machine::new(&[0x0f, 0xff], 0);
    m.gate(13, INTERRUPT32);
    m.enters(13);
    assert_eq!(m.slot(0, true), 6 * 8 + 3);
}

#[test]
fn double_fault_and_shutdown() {
    // Exception 13 without a gate: exception 8 with code 0.
    let general: &[u8] = &[0xa1, 0xff, 0xff];
    let mut m = Machine::new(general, 0);
    m.gate(8, INTERRUPT32);
    m.enters(8);
    assert_eq!((m.slot(0, true), m.slot(1, true)), (0, START));
    // An abort: RF stays clear.
    assert_eq!(m.slot(3, true), 2);

    // No gate for exception 8 either.
    let mut m = Machine::new(general, 0);
    let before = m.b.r;
    let memory = m.b.ram.bytes.clone();
    assert_eq!(m.step(), Event::Shutdown);
    assert_eq!(m.step(), Event::Shutdown);
    assert_eq!(m.b.r, before);
    assert_eq!(m.b.ram.bytes, memory);
    // A non-maskable interrupt without a gate leaves it there.
    m.cpu.nmi();
    assert_eq!(m.step(), Event::Shutdown);

    let mut m = Machine::new(general, 0);
    assert_eq!(m.step(), Event::Shutdown);
    m.gate(2, INTERRUPT32);
    m.cpu.nmi();
    m.enters(2);
    assert_eq!(m.slot(0, true), START);
    assert_eq!(m.step(), Event::Instruction);

    // The software interrupt 13 is not the exception.
    let mut m = Machine::new(&[0xcd, 0x0d], 0);
    m.b.r.idtr.limit = 0x6f;
    m.gate(13, 0x0e);
    m.gate(11, INTERRUPT32);
    m.enters(11);
    assert_eq!(m.slot(0, true), 13 * 8 + 2);
}

#[test]
fn every_pair_of_exceptions() {
    use Exception as E;
    const ALL: [Exception; 16] = [
        E::Divide,
        E::Debug,
        E::Nmi,
        E::Breakpoint,
        E::Overflow,
        E::Bounds,
        E::InvalidOpcode,
        E::CoprocessorNotAvailable,
        E::DoubleFault,
        E::CoprocessorOverrun,
        E::InvalidTss,
        E::NotPresent,
        E::Stack,
        E::GeneralProtection,
        E::PageFault,
        E::CoprocessorError,
    ];
    // The classes of table 9-3, by vector.
    let contributory = |e: Exception| matches!(e.vector(), 0 | 9 | 10 | 11 | 12 | 13);
    for first in ALL {
        for second in ALL {
            let page = second == E::PageFault;
            let expected = if first == E::DoubleFault {
                Outcome::Shutdown
            } else if contributory(first) && contributory(second)
                || first == E::PageFault && (page || contributory(second))
            {
                Outcome::Double
            } else {
                Outcome::Serial
            };
            assert_eq!(first.followed_by(second), expected, "{first:?} {second:?}");
        }
    }
}

#[test]
fn a_software_interrupt_clears_the_restart_flag() {
    let mut m = Machine::new(&[0xcd, LINE], 0);
    m.gate(LINE, INTERRUPT32);
    m.b.r.eflags |= RF;
    m.enters(LINE);
    assert!(!m.b.r.flag(RF));
    // Its own fault does not, although the vector is the same.
    let mut m = Machine::new(&[0xcd, 0x0d], 3);
    m.gate(13, INTERRUPT32);
    m.b.task_stack(true, 0, INNER);
    m.b.r.eflags |= RF;
    m.enters(13);
    assert!(m.b.r.flag(RF));
    assert_eq!(m.slot(0, true), 13 * 8 + 2);
}

#[test]
fn return_flags_follow_the_old_level() {
    // Level, IOPL, flags in the image, flags after it.
    for (level, iopl, image, expected) in [
        (0, 0, IF | IOPL | RF | CF, IF | IOPL | RF | CF),
        (2, 1 << 12, IF | IOPL | RF, 1 << 12 | RF),
        (2, 2 << 12, IF | IOPL, 2 << 12 | IF),
        // VM counts at level 0 only.
        (2, 0, VM | CF, CF),
    ] {
        let mut m = Machine::new(&[0x66, 0xcf], level);
        m.b.r.eflags |= iopl;
        let selector = u32::from(BACK) | u32::from(level);
        for (value, offset) in [START, selector, image]
            .into_iter()
            .zip((0x1000..).step_by(4))
        {
            m.b.poke(STACK, offset, value, Width::Dword);
        }
        assert_eq!(m.step(), Event::Instruction);
        assert_eq!(m.b.r.eflags, expected | 2);
        assert_eq!(m.b.r.gpr[gpr::ESP], 0x100c);
    }
}

#[test]
fn return_checks() {
    // The flags must fit too, before the selector counts.
    let mut b = Bench::protected(&[0xcf], 0);
    b.r.seg[Seg::Ss as usize].limit = 0x1004;
    b.faults(Exception::Stack);
    b.r.seg[Seg::Ss as usize].limit = 0x1005;
    b.faults(GENERAL);
    b.poke(STACK, 0x1002, BACK.into(), Width::Word);
    b.faults_with(GENERAL, BACK);
}

#[test]
fn a_return_that_faults_lets_the_next_nmi_in() {
    let mut m = Machine::new(&[0x90], 0);
    m.gate(2, 0x86);
    m.gate(13, 0x86);
    m.cpu.nmi();
    m.enters(2);
    // The handler finds a null selector in its frame.
    m.cpu.nmi();
    m.b.poke(STACK, 0x1000 - 4, 0, Width::Word);
    m.b.r.seg[Seg::Cs as usize].big = false;
    m.b.poke(0, 0x1000 + HANDLER, 0xcf, Width::Byte);
    m.enters(13);
    m.enters(2);
}

#[test]
fn a_return_reaches_conforming_code_of_an_inner_level() {
    let mut m = Machine::new(&[0xcf], 0);
    m.b.segment(TARGET, 0x1000, 0x0fff, at(0, 0x9f));
    m.b.segment(BACK_STACK, u32::from(STACK) << 4, 0xffff, at(3, 0x93));
    let frame = [
        HANDLER,
        (TARGET | 3).into(),
        2,
        0x800,
        (BACK_STACK | 3).into(),
    ];
    for (value, offset) in frame.into_iter().zip((0x1000..).step_by(2)) {
        m.b.poke(STACK, offset, value, Width::Word);
    }
    assert_eq!(m.step(), Event::Instruction);
    assert_eq!((m.b.r.cpl(), m.b.r.eip), (3, HANDLER));
}

#[test]
fn a_frame_wraps_between_slots() {
    let mut m = Machine::new(&[0xcd, LINE], 0);
    m.gate(LINE, 0x86);
    m.b.r.gpr[gpr::ESP] = 2;
    m.b.poke(0, 0x1000 + HANDLER, 0xcf, Width::Byte);
    m.enters(LINE);
    assert_eq!(m.b.r.gpr[gpr::ESP], 0xfffc);
    assert_eq!(m.b.peek(STACK, 0xfffc, Width::Word), START + 2);
    assert_eq!(m.step(), Event::Instruction);
    assert_eq!((m.b.r.gpr[gpr::ESP], m.b.r.eip), (2, START + 2));
}

#[test]
fn an_instruction_breakpoint_stops_once() {
    let mut m = Machine::new(&[0x90, 0x90], 0);
    m.gate(1, INTERRUPT32);
    m.b.r.breakpoint[1] = (u32::from(CODE) << 4) + START;
    m.b.r.dr7 = 8;
    let before = m.b.r;
    m.enters(1);
    assert_eq!(m.b.r.dr6, 2);
    assert_eq!(m.slot(0, true), START);
    assert_eq!(m.slot(2, true), before.eflags | RF);
    // IRETD brings RF back, and the instruction clears it.
    assert_eq!(m.step(), Event::Instruction);
    assert_eq!((m.b.r.eip, m.b.r.eflags), (START, before.eflags | RF));
    assert_eq!(m.step(), Event::Instruction);
    assert_eq!((m.b.r.eip, m.b.r.eflags), (START + 1, before.eflags));
    m.b.r.eip = START;
    m.enters(1);
}

#[test]
fn a_software_interrupt_reports_its_frame() {
    for external in [false, true] {
        let mut m = Machine::new(&[0xcd, LINE], 0);
        m.gate(1, INTERRUPT32);
        m.gate(LINE, INTERRUPT32);
        m.b.r.eflags |= IF;
        m.line = external;
        // The slot of CS.
        let top = (u32::from(STACK) << 4) + m.b.r.gpr[gpr::ESP];
        m.b.r.breakpoint[0] = top - 8;
        m.b.r.dr7 = 0x0001_0001;
        m.enters(LINE);
        m.line = false;
        if external {
            assert_eq!(m.step(), Event::Instruction);
            assert_eq!(m.b.r.dr6, 0);
        } else {
            m.enters(1);
            assert_eq!((m.b.r.dr6, m.slot(0, true)), (1, HANDLER));
        }
    }
}

/// A program in virtual 8086 mode, with a stack for level 0 and different
/// values in all segment registers.
fn virtual_machine(code: &[u8], flags: u32) -> Machine {
    let mut m = Machine::new(code, 3);
    m.b.task_stack(true, 0, INNER);
    m.b.poke(0, TSS + 4, 0x1234_0000 | NEW_SP, Width::Dword);
    m.b.r.eflags |= VM | flags;
    m.b.r.gpr[gpr::ESP] = 0xabcd_1000;
    for (seg, selector) in [
        (Seg::Cs, CODE),
        (Seg::Ss, STACK),
        (Seg::Ds, DATA),
        (Seg::Es, 0x0c01),
        (Seg::Fs, 0x0c02),
        (Seg::Gs, 0x0c03),
    ] {
        m.b.r.seg[seg as usize] = Segment::real(selector, VIRTUAL_ACCESS);
    }
    m
}

#[test]
fn out_of_virtual_8086_mode_and_back() {
    for (code, line, vector, next, error) in CAUSES {
        for kind in [INTERRUPT32, TRAP32] {
            let mut m = virtual_machine(code, IF | TF | NT | CF | IOPL);
            m.line = line;
            m.gate(vector, at(3, kind));
            let before = m.b.r;
            m.enters(vector);
            m.line = false;

            let r = m.b.r;
            assert_eq!((r.mode(), r.level, r.eip), (Mode::Protected, 0, HANDLER));
            assert_eq!(r.seg[Seg::Cs as usize].selector, TARGET);
            assert_eq!(r.seg[Seg::Ss as usize].selector, INNER);
            for seg in [Seg::Es, Seg::Ds, Seg::Fs, Seg::Gs] {
                let segment = r.seg[seg as usize];
                assert_eq!((segment.selector, segment.access), (0, 0));
            }
            let kept = if kind == TRAP32 { IF } else { 0 };
            assert_eq!(r.eflags, before.eflags & !(IF | TF | NT | VM) | kept);

            let skip = u32::from(error.is_some());
            if let Some(error) = error {
                assert_eq!(m.slot(0, true), error);
            }
            let restart = if matches!(vector, 6 | 13) { RF } else { 0 };
            let frame = [
                next,
                CODE.into(),
                before.eflags | restart,
                0xabcd_1000,
                STACK.into(),
                0x0c01,
                DATA.into(),
                0x0c02,
                0x0c03,
            ];
            for (index, value) in (skip..).zip(frame) {
                assert_eq!(m.slot(index, true), value, "slot {index}");
            }
            // A 16-bit stack; the upper half is that of the task too.
            let pointer = 0x1234_0000 | (NEW_SP - 4 * (9 + skip));
            assert_eq!(r.gpr[gpr::ESP], pointer);

            m.b.r.gpr[gpr::ESP] += 4 * skip;
            assert_eq!(m.step(), Event::Instruction);
            let mut expected = before;
            expected.eip = next;
            expected.eflags |= restart;
            assert_eq!(m.b.r, expected);
        }
    }
}

#[test]
fn a_target_out_of_virtual_8086_mode_is_plain_code_of_level_0() {
    let machine = |access| {
        let mut m = virtual_machine(&[0xcd, LINE], IOPL);
        m.gate(LINE, at(3, INTERRUPT32));
        m.b.segment(TARGET, 0x1000, 0x0fff, access);
        m
    };
    let code = TARGET;
    for access in [
        CONFORMING,
        at(3, CONFORMING),
        at(1, CODE_SEGMENT),
        at(3, CODE_SEGMENT),
        0x92,
    ] {
        let fault = |code| Fault {
            exception: Exception::GeneralProtection,
            code,
        };
        assert_eq!(refused(machine(access), false), fault(code));
        assert_eq!(refused(machine(access), true), fault(code | 1));
    }
    let absent = Fault {
        exception: Exception::NotPresent,
        code,
    };
    assert_eq!(refused(machine(CODE_SEGMENT & 0x7f), false), absent);
}

#[test]
fn the_stack_out_of_virtual_8086_mode_holds_the_whole_frame() {
    for (room, fits) in [(36, true), (35, false), (32, false)] {
        let mut m = virtual_machine(&[0xcd, LINE], IOPL);
        m.gate(LINE, at(3, INTERRUPT32));
        // An expand-down segment: the last bytes above its limit are the room.
        m.b.segment(INNER, NEW_STACK, (NEW_SP - 1 - room) as u16, 0x96);
        if fits {
            m.enters(LINE);
        } else {
            let fault = refused(m, false);
            assert_eq!(fault, Fault::new(Exception::Stack));
        }
    }
}

#[test]
fn a_16_bit_gate_out_of_virtual_8086_mode() {
    let mut m = virtual_machine(&[0xcd, LINE], IOPL);
    m.gate(LINE, at(3, INTERRUPT16));
    m.enters(LINE);
    let frame = [
        START + 2,
        CODE.into(),
        IOPL | 2,
        0x1000,
        STACK.into(),
        0x0c01,
        DATA.into(),
        0x0c02,
        0x0c03,
    ];
    for (index, value) in (0..).zip(frame) {
        assert_eq!(m.slot(index, false), value);
    }
    assert_eq!(m.b.r.mode(), Mode::Protected);
    assert_eq!(m.b.r.seg[Seg::Ds as usize].selector, 0);
}

#[test]
fn software_interrupts_in_virtual_8086_mode() {
    // INT n without IOPL 3 becomes exception 13, whatever its own gate allows.
    for iopl in 0..=3 {
        let mut m = virtual_machine(&[0xcd, LINE], iopl << 12);
        m.gate(LINE, at(3, INTERRUPT32));
        m.gate(13, INTERRUPT32);
        if iopl == 3 {
            m.enters(LINE);
            assert_eq!(m.slot(0, true), START + 2);
        } else {
            m.enters(13);
            assert_eq!((m.slot(0, true), m.slot(1, true)), (0, START));
        }
    }
    // The others do not look at IOPL: INT 3, INTO, BOUND, F1h.
    for (code, vector) in [
        (&[0xcc][..], 3),
        (&[0xce], 4),
        (&[0x62, 0x06, 0x00, 0x00], 5),
        (&[0xf1], 1),
    ] {
        let mut m = virtual_machine(code, OF);
        m.b.r.gpr[gpr::EAX] = 5;
        m.gate(vector, at(3, INTERRUPT32));
        m.enters(vector);
    }
    // The level of a gate counts as for any program of level 3.
    let mut m = virtual_machine(&[0xcd, LINE], IOPL);
    m.gate(LINE, INTERRUPT32);
    m.gate(13, INTERRUPT32);
    m.enters(13);
    assert_eq!(m.slot(0, true), u32::from(LINE) * 8 + 2);
}

/// Clocks of a step that enters a handler.
fn clocks(m: &mut Machine, vector: u8) -> u32 {
    m.cpu.registers = m.b.r;
    m.cpu.warm(&mut m.b.ram);
    let mut port = Port::new(&mut m.b.ram);
    assert_eq!(m.cpu.step(&mut port, m.line), Event::Interrupt(vector));
    port.clock()
}

/// The events of the tests of the clocks: code, interrupt input, vector, and
/// the clocks of the bus cycles before the entry.
const EVENTS: [(&[u8], bool, u8, u32); 7] = [
    (&[0xcd, LINE], false, LINE, 0),
    (&[0xcc], false, 3, 0),
    (&[0xf1], false, 1, 0),
    (&[0xce], false, 4, 0),
    // BOUND AX, [0]: the reads of the bounds are in the count.
    (&[0x62, 0x06, 0, 0], false, 5, 0),
    // Two acknowledge cycles and the clocks between them.
    (&[0x90], true, LINE, 8),
    (&[0x0f, 0xff], false, 6, 0),
];

#[test]
fn clocks_of_an_entry() {
    for (code, line, vector, before) in EVENTS {
        for (level, count) in [(0, 71), (3, 111)] {
            let mut m = Machine::new(code, level);
            m.line = line;
            m.gate(vector, at(3, INTERRUPT32));
            m.b.task_stack(true, 0, INNER);
            m.b.r.eflags |= IF | OF;
            m.b.r.gpr[gpr::EAX] = 5;
            assert_eq!(clocks(&mut m, vector), before + count, "{vector}");
        }
        let mut m = virtual_machine(code, IF | OF | IOPL);
        m.line = line;
        m.gate(vector, at(3, INTERRUPT32));
        m.b.r.gpr[gpr::EAX] = 5;
        let count = if code[0] == 0xcd { 275 } else { 223 };
        assert_eq!(clocks(&mut m, vector), before + count, "{vector}");
    }
}
