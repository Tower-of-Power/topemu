// SPDX-License-Identifier: MPL-2.0
//! Steps with many bus calls, against the bound of the crate.
#![allow(
    clippy::cast_possible_truncation,
    reason = "every address and selector of the test memory fits"
)]

use top_i386::regs::{CR0_PE, CR0_PG, IF, gpr};
use top_i386::{Bus, Cpu, Event, LONGEST_STEP, Port, Purpose, Reply, Seg, Segment};

const MEMORY: usize = 1 << 20;
const PAGE: usize = 0x1000;

/// Odd bases: every field of more than a byte takes the most cycles.
const GLOBAL: usize = 0x1_0001;
const IDT: usize = 0x3_0001;
const CODE: usize = 0x5_0000;
const STACK: usize = 0x6_0001;
const LINE: usize = 0x30;

/// Task 0 runs, and the others are entered one after the other.
const TASKS: usize = 5;

/// Memory that counts the calls and checks the order of their clocks.
struct Board {
    memory: Vec<u8>,
    calls: usize,
    clock: u32,
}

impl Board {
    fn count(&mut self, clock: u32) {
        assert!(clock >= self.clock, "{clock} after {}", self.clock);
        self.clock = clock;
        self.calls += 1;
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.memory[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn descriptor(&mut self, at: usize, base: usize, limit: u16, access: u8) {
        let [l0, l1] = limit.to_le_bytes();
        let [b0, b1, b2, b3] = (base as u32).to_le_bytes();
        self.put(at, &[l0, l1, b0, b1, b2, access, 0, b3]);
    }

    /// One step, from clock zero. Returns the number of its calls.
    fn step(&mut self, cpu: &mut Cpu, line: bool) -> (Event, usize) {
        (self.calls, self.clock) = (0, 0);
        let event = cpu.step(&mut Port::new(self), line);
        assert!(cpu.valid());
        (event, self.calls)
    }
}

impl Bus for Board {
    fn read(&mut self, address: u32, word: bool, _: Purpose, clock: u32) -> Reply {
        self.count(clock);
        let at = address as usize;
        let high = if word { self.memory[at + 1] } else { 0 };
        Reply {
            value: u16::from_le_bytes([self.memory[at], high]),
            wait: 0,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, clock: u32) -> u32 {
        self.count(clock);
        let bytes = value.to_le_bytes();
        self.put(address as usize, &bytes[..if word { 2 } else { 1 }]);
        0
    }

    fn port_in(&mut self, _: u32, _: bool, clock: u32) -> Reply {
        self.count(clock);
        Reply::default()
    }

    fn port_out(&mut self, _: u32, _: u16, _: bool, clock: u32) -> u32 {
        self.count(clock);
        0
    }

    fn hold_allowed(&mut self, _: bool, clock: u32) {
        self.count(clock);
    }

    fn interrupt_acknowledge(&mut self, _: bool, clock: u32) -> Reply {
        self.count(clock);
        Reply {
            value: LINE as u16,
            wait: 0,
        }
    }
}

const fn directory(task: usize) -> usize {
    0x4_0000 + 2 * PAGE * task
}

/// A state segment that crosses a page.
const fn state(task: usize) -> usize {
    0x2_0fd1 + 2 * PAGE * task
}

const fn state_selector(task: usize) -> usize {
    8 + 8 * task
}

const fn table_selector(task: usize) -> usize {
    0x40 + 8 * task
}

/// Each segment register has a page of the table to itself.
const fn selector(task: usize, seg: Seg) -> usize {
    0x1100 + PAGE * seg as usize + 8 * task
}

/// Paging with a directory for each task and no entry used yet, and a processor
/// in task 0 at level 0.
fn world() -> (Board, Cpu) {
    let mut b = Board {
        memory: vec![0x90; MEMORY],
        calls: 0,
        clock: 0,
    };
    b.memory[..CODE].fill(0);
    for task in 0..TASKS {
        let table = directory(task) + PAGE;
        b.put(directory(task), &(table as u32 | 3).to_le_bytes());
        for page in 0..MEMORY / PAGE {
            let entry = (page * PAGE) as u32 | 3;
            b.put(table + 4 * page, &entry.to_le_bytes());
        }
        let busy = if task == 0 { 0x8b } else { 0x89 };
        b.descriptor(GLOBAL + state_selector(task), state(task), 0x67, busy);
        b.descriptor(GLOBAL + table_selector(task), 0, 7, 0x82);
        b.put(state(task) + 0x1c, &(directory(task) as u32).to_le_bytes());
        b.put(
            state(task) + 0x60,
            &(table_selector(task) as u32).to_le_bytes(),
        );
        for seg in [Seg::Es, Seg::Cs, Seg::Ss, Seg::Ds, Seg::Fs, Seg::Gs] {
            let selector = selector(task, seg);
            let access = if seg == Seg::Cs { 0x9a } else { 0x92 };
            b.descriptor(GLOBAL + selector, STACK, 0xffff, access);
            let slot = state(task) + 0x48 + 4 * seg as usize;
            b.put(slot, &(selector as u32).to_le_bytes());
        }
    }

    let mut cpu = Cpu::reset();
    let r = &mut cpu.registers;
    r.cr0 |= CR0_PE | CR0_PG;
    r.cr3 = directory(0) as u32;
    r.eflags |= IF;
    r.eip = 0;
    r.gdtr.base = GLOBAL as u32;
    r.gdtr.limit = 0x7fff;
    r.idtr.base = IDT as u32;
    r.idtr.limit = 0x07ff;
    r.tr = Segment {
        base: state(0) as u32,
        limit: 0x67,
        selector: state_selector(0) as u16,
        access: 0x8b,
        big: false,
    };
    for (seg, base, access) in [(Seg::Cs, CODE, 0x9b), (Seg::Ss, STACK, 0x93)] {
        r.seg[seg as usize] = Segment {
            base: base as u32,
            limit: 0xffff,
            selector: 8,
            access,
            big: true,
        };
    }
    (b, cpu)
}

#[test]
fn four_task_switches_fit_in_one_step() {
    let (mut b, mut cpu) = world();
    // The interrupt, then the exceptions that follow from each other: invalid
    // task, page fault and double fault. Each has a task.
    for (task, vector) in [(1, LINE), (2, 10), (3, 14), (4, 8)] {
        let gate = IDT + 8 * vector;
        b.put(gate, &[0, 0, state_selector(task) as u8, 0, 0, 0x85, 0, 0]);
    }
    // The last segment of each task cannot be loaded. In the second its
    // descriptor has no page.
    for task in [1, 3, 4] {
        b.descriptor(GLOBAL + selector(task, Seg::Gs), 0, 0, 0x98);
    }
    let page = (GLOBAL + selector(2, Seg::Gs)) / PAGE;
    b.put(directory(2) + PAGE + 4 * page, &[0; 4]);

    let (event, calls) = b.step(&mut cpu, true);
    assert_eq!(event, Event::Shutdown);
    assert_eq!(cpu.registers.tr.selector, state_selector(4) as u16);
    assert!(calls <= LONGEST_STEP, "{calls}");
    // The bound is not far off.
    assert!(calls * 3 > LONGEST_STEP * 2, "{calls} of {LONGEST_STEP}");
}

#[test]
fn the_longest_other_instruction_is_shorter_than_a_delivery() {
    let (mut b, mut cpu) = world();
    // ENTER 0, 31. Both frames cross a page.
    b.put(CODE, &[0xc8, 0, 0, 31]);
    cpu.registers.gpr[gpr::ESP] = 0x3040;
    cpu.registers.gpr[gpr::EBP] = 0x5040;
    let (event, calls) = b.step(&mut cpu, false);
    assert_eq!(event, Event::Instruction);
    assert!(calls > 62 * 5, "{calls}");
    assert!(calls < LONGEST_STEP / 4, "{calls}");
}
