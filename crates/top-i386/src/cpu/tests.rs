// SPDX-License-Identifier: MPL-2.0
use top_x86::OF;

use super::*;
use crate::bus::Reply;
use crate::execute::bench::{Bench, CODE, DATA, Ram, STACK, START};
use crate::regs::{RF, gpr};

/// Segment of the handlers. The one of vector `v` is at offset `16 * v`.
const HANDLERS: u16 = 0x0400;
const DEBUG: Event = Event::Interrupt(1);
const NMI: Event = Event::Interrupt(2);
/// What the interrupt controller of the machine requests.
const LINE: u8 = 0x48;
const REQUEST: Event = Event::Interrupt(LINE);

struct Machine {
    cpu: Cpu,
    ram: Ram,
    /// Maskable interrupt input.
    line: bool,
}

impl Machine {
    fn new(code: &[u8]) -> Self {
        let mut bench = Bench::new(code);
        for vector in 0..256 {
            let entry = (u32::from(HANDLERS) << 16) | (16 * vector);
            bench.poke(0, 4 * vector, entry, Width::Dword);
            // IRET
            bench.poke(HANDLERS, 16 * vector, 0xcf, Width::Byte);
        }
        bench.ram.vector = LINE.into();
        let mut cpu = Cpu::reset();
        cpu.registers = bench.r;
        Self {
            cpu,
            ram: bench.ram,
            line: false,
        }
    }

    fn with_flags(code: &[u8], flags: u32) -> Self {
        let mut m = Self::new(code);
        m.cpu.registers.eflags |= flags;
        m
    }

    fn step(&mut self) -> Event {
        let event = self.cpu.step(&mut Port::new(&mut self.ram), self.line);
        assert!(self.cpu.valid());
        event
    }

    /// Run one step for each expected event.
    fn runs(&mut self, events: &[Event]) {
        for (index, event) in events.iter().enumerate() {
            assert_eq!(self.step(), *event, "step {index}");
        }
    }

    /// Word `index` of the stack: `IP`, `CS`, `FLAGS` after an entry.
    fn stacked(&self, index: u32) -> u32 {
        let r = &self.cpu.registers;
        let at = r.seg[Seg::Ss as usize].base + r.stack_pointer() + 2 * index;
        let at = at as usize;
        u16::from_le_bytes([self.ram.bytes[at], self.ram.bytes[at + 1]]).into()
    }
}

const NOPS: &[u8] = &[0x90; 8];
const I: Event = Event::Instruction;

#[test]
fn entry_saves_the_flags_and_the_return_address() {
    let mut m = Machine::with_flags(&[0xcd, 0x21], IF | TF | OF);
    m.cpu.registers.gpr[gpr::ESP] = 0x5678_1000;
    let flags = m.cpu.registers.eflags;
    m.runs(&[Event::Interrupt(0x21)]);
    let r = m.cpu.registers;
    assert_eq!(r.gpr[gpr::ESP], 0x5678_0ffa);
    assert_eq!(m.stacked(0), START + 2);
    assert_eq!(m.stacked(1), CODE.into());
    assert_eq!(m.stacked(2), flags);
    assert_eq!(r.eflags, flags & !(IF | TF));
    let code = r.seg[Seg::Cs as usize];
    assert_eq!((code.selector, code.base), (HANDLERS, 0x4000));
    assert_eq!(r.eip, 0x210);
    // IRET undoes it all. It ran with TF clear, so no trap follows.
    m.runs(&[I]);
    let r = m.cpu.registers;
    assert_eq!((r.eip, r.eflags), (START + 2, flags));
    assert_eq!(r.gpr[gpr::ESP], 0x5678_1000);
    m.runs(&[I, DEBUG]);
}

#[test]
fn the_table_can_be_elsewhere_and_the_operand_size_does_not_count() {
    let mut m = Machine::new(&[0x66, 0xcd, 0x03]);
    m.cpu.registers.idtr.base = 0x8100;
    m.ram.bytes[0x810c..0x8110].copy_from_slice(&[0x34, 0x12, 0x00, 0x05]);
    m.runs(&[Event::Interrupt(3)]);
    let r = m.cpu.registers;
    assert_eq!((r.eip, r.seg[Seg::Cs as usize].selector), (0x1234, 0x0500));
    assert_eq!((r.gpr[gpr::ESP], m.stacked(0)), (0x0ffa, START + 3));
}

#[test]
fn faults_return_to_the_instruction_with_its_prefixes() {
    // A word at FFFFh in DS, through a prefix.
    let mut m = Machine::with_flags(&[0x90, 0x3e, 0xa1, 0xff, 0xff], TF);
    m.cpu.registers.eflags &= !TF;
    m.runs(&[I, Event::Interrupt(13)]);
    assert_eq!(m.stacked(0), START + 1);
    // An undefined opcode.
    let mut m = Machine::new(&[0x0f, 0xff]);
    m.runs(&[Event::Interrupt(6)]);
    assert_eq!(m.stacked(0), START);
    // A bound fault.
    let mut m = Machine::new(&[0x62, 0x06, 0x00, 0x00]);
    m.cpu.registers.gpr[gpr::EAX] = 1;
    m.runs(&[Event::Interrupt(5)]);
    assert_eq!(m.stacked(0), START);
}

#[test]
fn maskable_interrupt_needs_the_flag() {
    let mut m = Machine::new(&[0x90, 0x90, 0xfa, 0x90]);
    m.line = true;
    m.runs(&[I, I]);
    assert_eq!(m.ram.acknowledges, 0);
    m.cpu.registers.eflags |= IF;
    m.runs(&[REQUEST]);
    assert_eq!((m.ram.acknowledges, m.stacked(0)), (2, START + 2));
    // The handler runs with IF clear; the line, still active, comes in again
    // after its IRET.
    m.runs(&[I, REQUEST, I]);
    m.line = false;
    // After CLI it stays out.
    m.runs(&[I]);
    m.line = true;
    m.runs(&[I]);
}

#[test]
fn acknowledge_is_locked_with_four_clocks_between_the_cycles() {
    /// What the board sees, with its clock.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Seen {
        Hold(bool, u32),
        Acknowledge(bool, u32),
    }
    struct Board([Option<Seen>; 4], usize);
    impl Board {
        fn see(&mut self, seen: Seen) {
            self.0[self.1] = Some(seen);
            self.1 += 1;
        }
    }
    impl Bus for Board {
        fn read(&mut self, _: u32, _: bool, _: Purpose, _: u32) -> Reply {
            unreachable!()
        }
        fn write(&mut self, _: u32, _: u16, _: bool, _: Purpose, _: u32) -> u32 {
            unreachable!()
        }
        fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
            unreachable!()
        }
        fn port_out(&mut self, _: u32, _: u16, _: bool, _: u32) -> u32 {
            unreachable!()
        }
        fn hold_allowed(&mut self, allowed: bool, clock: u32) {
            self.see(Seen::Hold(allowed, clock));
        }
        fn interrupt_acknowledge(&mut self, second: bool, clock: u32) -> Reply {
            self.see(Seen::Acknowledge(second, clock));
            // The first value does not count, nor does the high byte.
            let value = if second { 0xff48 } else { 0x99 };
            Reply { value, wait: 1 }
        }
    }
    let mut board = Board([None; 4], 0);
    let mut port = Port::new(&mut board);
    assert_eq!((port.acknowledge(), port.clock()), (0x48, 10));
    let expected = [
        Seen::Hold(false, 0),
        Seen::Acknowledge(false, 0),
        Seen::Acknowledge(true, 7),
        Seen::Hold(true, 10),
    ];
    assert_eq!(board.0, expected.map(Some));
}

#[test]
fn a_complete_instruction_clears_the_restart_flag() {
    // IRETD loads RF, POPFD keeps it, the NOP clears it.
    let mut m = Machine::new(&[0x66, 0xcf]);
    let code = (usize::from(CODE) << 4) + 0x300;
    m.ram.bytes[code..code + 3].copy_from_slice(&[0x66, 0x9d, 0x90]);
    let frame = [0x300, u32::from(CODE), RF, 0];
    for (value, at) in frame.into_iter().zip((0x1000..).step_by(4)) {
        let at = (usize::from(STACK) << 4) + at;
        m.ram.bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for kept in [true, true, false] {
        m.runs(&[I]);
        assert_eq!(m.cpu.registers.flag(RF), kept);
    }
    // A fault does not complete its instruction; a software interrupt does.
    for (code, vector, kept) in [(&[0x0f, 0xff], 6, true), (&[0xcd, 0x21], 0x21, false)] {
        let mut m = Machine::with_flags(code, RF);
        m.runs(&[Event::Interrupt(vector)]);
        assert_eq!(m.cpu.registers.flag(RF), kept);
    }
}

#[test]
fn sti_holds_maskable_interrupts_for_one_instruction() {
    let mut m = Machine::new(&[0xfb, 0x90, 0x90]);
    m.line = true;
    m.runs(&[I, I, REQUEST]);
    assert_eq!(m.stacked(0), START + 2);
    // STI, CLI lets none in.
    let mut m = Machine::new(&[0xfb, 0xfa, 0x90]);
    m.line = true;
    m.runs(&[I, I, I]);
    // With IF set already, STI holds nothing.
    let mut m = Machine::new(&[0xfb, 0xfb, 0x90]);
    m.line = true;
    m.runs(&[I, I, REQUEST]);
    // A non-maskable interrupt does not wait.
    let mut m = Machine::new(&[0xfb, 0x90]);
    m.cpu.nmi();
    m.cpu.hold = Hold::Maskable;
    m.runs(&[NMI]);
}

/// `MOV SS, AX` and `POP SS`.
const STACK_LOADS: [&[u8]; 2] = [&[0x8e, 0xd0, 0x90, 0x90], &[0x17, 0x90, 0x90]];

fn stack_load(code: &[u8], flags: u32) -> Machine {
    let mut m = Machine::with_flags(code, flags);
    m.cpu.registers.gpr[gpr::EAX] = STACK.into();
    let at = (usize::from(STACK) << 4) + 0x1000;
    m.ram.bytes[at..at + 2].copy_from_slice(&STACK.to_le_bytes());
    m
}

#[test]
fn a_stack_segment_load_holds_everything_for_one_instruction() {
    for code in STACK_LOADS {
        let after = START + code.len() as u32 - 1;
        // The line and an edge arrive during the load.
        let mut m = stack_load(code, IF);
        m.runs(&[I]);
        m.line = true;
        m.runs(&[I, REQUEST]);
        assert_eq!(m.stacked(0), after);

        let mut m = stack_load(code, 0);
        m.runs(&[I]);
        m.cpu.nmi();
        m.runs(&[I, NMI]);
        assert_eq!(m.stacked(0), after);

        // One trap, after the second instruction.
        let mut m = stack_load(code, TF);
        m.runs(&[I, I, DEBUG]);
        assert_eq!(m.stacked(0), after);
    }
}

#[test]
fn other_segment_loads_and_lss_hold_nothing() {
    // MOV DS, AX; POP DS; LSS SP, [0].
    for code in [
        &[0x8e, 0xd8, 0x90][..],
        &[0x1f, 0x90],
        &[0x0f, 0xb2, 0x26, 0x00, 0x00, 0x90],
    ] {
        let mut m = Machine::with_flags(code, IF);
        let at = usize::from(DATA) << 4;
        m.ram.bytes[at..at + 4].copy_from_slice(&[0x00, 0x10, 0x00, 0x10]);
        m.runs(&[I]);
        m.line = true;
        m.runs(&[REQUEST]);
    }
}

#[test]
fn a_fault_after_a_stack_segment_load_is_delivered() {
    let mut m = Machine::new(&[0x8e, 0xd0, 0x0f, 0xff]);
    m.cpu.registers.gpr[gpr::EAX] = STACK.into();
    m.runs(&[I, Event::Interrupt(6)]);
}

#[test]
fn single_step_uses_the_flag_at_the_start() {
    // POPF sets TF: the trap comes after the next instruction.
    let mut m = Machine::new(&[0x9d, 0x90, 0x90]);
    let at = (usize::from(STACK) << 4) + 0x1000;
    m.ram.bytes[at + 1] = 1;
    m.runs(&[I, I, DEBUG]);
    assert_eq!((m.stacked(0), m.cpu.registers.dr6), (START + 2, DR6_BS));
    assert!(!m.cpu.registers.flag(TF));
    // IRET sets it again: one more instruction, one more trap.
    m.runs(&[I, I, DEBUG]);
    assert_eq!(m.stacked(0), START + 3);

    // POPF clears TF: a last trap.
    let mut m = Machine::with_flags(&[0x9d, 0x90, 0x90], TF);
    m.runs(&[I, DEBUG, I, I]);
}

#[test]
fn single_step_skips_software_interrupts_and_faults() {
    for (code, vector) in [(&[0xcd, 0x21][..], 0x21), (&[0xcc], 3), (&[0x0f, 0xff], 6)] {
        let mut m = Machine::with_flags(code, TF);
        m.runs(&[Event::Interrupt(vector), I]);
        assert_eq!(m.cpu.registers.dr6, 0);
    }
    // INTO that is not taken is a plain instruction.
    Machine::with_flags(&[0xce], TF).runs(&[I, DEBUG]);
}

#[test]
fn a_second_edge_waits_for_the_return() {
    let mut m = Machine::new(NOPS);
    m.cpu.nmi();
    m.runs(&[NMI]);
    // Two more edges during the handler count as one.
    m.cpu.nmi();
    m.cpu.nmi();
    m.runs(&[I, NMI, I, I, I]);
}

#[test]
fn the_return_of_a_nested_handler_lets_the_next_edge_in() {
    let mut m = Machine::new(NOPS);
    // INT 21h as the handler of vector 2.
    let at = (usize::from(HANDLERS) << 4) + 0x20;
    m.ram.bytes[at..at + 2].copy_from_slice(&[0xcd, 0x21]);
    m.cpu.nmi();
    m.runs(&[NMI, Event::Interrupt(0x21)]);
    m.cpu.nmi();
    m.runs(&[I, NMI]);
    assert_eq!((m.stacked(0), m.stacked(1)), (0x22, HANDLERS.into()));
}

#[test]
fn an_nmi_handler_can_enable_maskable_interrupts() {
    let mut m = Machine::new(NOPS);
    // STI, NOP, IRET as the handler of vector 2.
    let at = (usize::from(HANDLERS) << 4) + 0x20;
    m.ram.bytes[at..at + 3].copy_from_slice(&[0xfb, 0x90, 0xcf]);
    m.cpu.nmi();
    m.line = true;
    m.runs(&[NMI, I, I, REQUEST]);
}

// One test for each pair of the order: trap, NMI, INTR, fault of the next
// instruction. The first instruction is a NOP, the second is undefined.

const PAIR: &[u8] = &[0x90, 0x0f, 0xff];
const FAULT: Event = Event::Interrupt(6);

#[test]
fn trap_before_nmi() {
    let mut m = Machine::with_flags(PAIR, TF);
    m.runs(&[I]);
    m.cpu.nmi();
    m.runs(&[DEBUG, NMI]);
    // The NMI interrupts the first instruction of the debug handler.
    assert_eq!((m.stacked(0), m.stacked(1)), (0x10, HANDLERS.into()));
}

#[test]
fn trap_before_maskable() {
    let mut m = Machine::with_flags(PAIR, TF | IF);
    m.runs(&[I]);
    m.line = true;
    // The debug handler runs with IF clear, and its IRET sets IF again.
    m.runs(&[DEBUG, I, REQUEST]);
    assert_eq!(m.stacked(0), START + 1);
}

#[test]
fn trap_before_fault() {
    let mut m = Machine::with_flags(PAIR, TF);
    m.runs(&[I, DEBUG, I, FAULT]);
}

#[test]
fn nmi_before_maskable() {
    let mut m = Machine::with_flags(PAIR, IF);
    m.runs(&[I]);
    m.cpu.nmi();
    m.line = true;
    m.runs(&[NMI, I, REQUEST]);
}

#[test]
fn nmi_before_fault() {
    let mut m = Machine::new(PAIR);
    m.runs(&[I]);
    m.cpu.nmi();
    m.runs(&[NMI, I, FAULT]);
}

#[test]
fn maskable_before_fault() {
    let mut m = Machine::with_flags(PAIR, IF);
    m.runs(&[I]);
    m.line = true;
    m.runs(&[REQUEST]);
    m.line = false;
    m.runs(&[I, FAULT]);
}

#[test]
fn events_come_in_between_the_elements_of_a_repeat() {
    // ES: REP MOVSB and a NOP.
    let machine = |flags| {
        let mut m = Machine::with_flags(&[0x26, 0xf3, 0xa4, 0x90], flags);
        m.cpu.registers.gpr[gpr::ECX] = 3;
        m
    };
    let mut m = machine(IF | RF);
    m.runs(&[I]);
    assert!(m.cpu.registers.flag(RF));
    m.line = true;
    m.runs(&[REQUEST]);
    m.line = false;
    // The handler returns to the first prefix, with two elements left.
    assert_eq!(m.stacked(0), START);
    assert_eq!(m.cpu.registers.gpr[gpr::ECX], 2);
    m.runs(&[I, I]);
    m.cpu.nmi();
    m.runs(&[NMI, I, I]);
    let r = m.cpu.registers;
    assert_eq!((r.eip, r.gpr[gpr::ECX]), (START + 3, 0));
    assert_eq!((r.gpr[gpr::ESI], r.gpr[gpr::EDI]), (3, 3));
    assert!(!r.flag(RF));

    // Single step traps after each element.
    let mut m = machine(TF);
    m.runs(&[I, DEBUG]);
    assert_eq!(m.stacked(0), START);
    m.runs(&[I, I, DEBUG, I, I, DEBUG]);
    assert_eq!(m.stacked(0), START + 3);
}

#[test]
fn halt_ends_with_an_event() {
    let mut m = Machine::new(&[0xf4, 0x90]);
    m.line = true;
    // IF is clear, so the line does not count.
    m.runs(&[I, Event::Halted, Event::Halted]);
    m.cpu.nmi();
    m.runs(&[NMI]);
    assert_eq!(m.stacked(0), START + 1);
    m.runs(&[I, I]);

    // The usual idle loop: STI and HLT in one piece.
    let mut m = Machine::new(&[0xfb, 0xf4, 0x90]);
    m.line = true;
    m.runs(&[I, I, REQUEST]);
    assert_eq!(m.stacked(0), START + 2);

    let mut m = Machine::with_flags(&[0xf4, 0x90], TF);
    m.runs(&[I, DEBUG]);
    assert_eq!(m.stacked(0), START + 1);
}

#[test]
fn an_entry_outside_the_table_gives_exception_8() {
    for (limit, vector) in [(0x87, 0x21), (0x86, 8)] {
        let mut m = Machine::new(&[0xcd, 0x21]);
        m.cpu.registers.idtr.limit = limit;
        m.runs(&[Event::Interrupt(vector)]);
        // Exception 8 returns to the INT itself.
        assert_eq!(m.stacked(0), START + if vector == 8 { 0 } else { 2 });
    }
    // An external request too.
    let mut m = Machine::with_flags(NOPS, IF);
    m.cpu.registers.idtr.limit = 0x23;
    m.line = true;
    m.runs(&[Event::Interrupt(8)]);
    assert_eq!(m.stacked(0), START);
}

#[test]
fn shutdown_without_an_entry_for_exception_8() {
    for (limit, end) in [(0x22, NMI), (0x0f, NMI), (0x0e, Event::Shutdown)] {
        let mut m = Machine::with_flags(&[0xcd, 0x21], IF);
        m.cpu.registers.idtr.limit = limit;
        let before = m.cpu.registers;
        m.line = true;
        m.cpu.hold = Hold::Maskable;
        m.runs(&[Event::Shutdown, Event::Shutdown]);
        assert_eq!((m.cpu.registers, m.ram.accesses), (before, 0));
        m.cpu.nmi();
        m.runs(&[end]);
    }
}

#[test]
fn an_nmi_needs_a_stack_pointer_above_5_to_end_a_shutdown() {
    for (pointer, end) in [
        (0, Event::Shutdown),
        (2, Event::Shutdown),
        (4, Event::Shutdown),
        (6, NMI),
    ] {
        let mut m = Machine::new(&[0xcd, 0x21]);
        m.cpu.registers.idtr.limit = 0x0f;
        m.cpu.registers.gpr[gpr::ESP] = 0xabcd_0000 | pointer;
        m.runs(&[Event::Shutdown]);
        m.cpu.nmi();
        m.runs(&[end]);
    }
}

#[test]
fn shutdown_without_room_on_the_stack() {
    for pointer in [1, 3, 5] {
        let mut m = Machine::new(&[0xcd, 0x21]);
        m.cpu.registers.gpr[gpr::ESP] = pointer;
        let before = m.cpu.registers;
        m.runs(&[Event::Shutdown]);
        assert_eq!((m.cpu.registers, m.ram.accesses), (before, 0));
        // The NMI needs the same stack.
        m.cpu.nmi();
        m.runs(&[Event::Shutdown, Event::Shutdown]);
    }
    // PUSH AX with SP = 1 raises exception 12, which cannot push either.
    let mut m = Machine::new(&[0x50]);
    m.cpu.registers.gpr[gpr::ESP] = 1;
    m.runs(&[Event::Shutdown]);
    // An even pointer wraps.
    let mut m = Machine::new(&[0xcd, 0x21]);
    m.cpu.registers.gpr[gpr::ESP] = 2;
    m.runs(&[Event::Interrupt(0x21)]);
    assert_eq!(m.cpu.registers.gpr[gpr::ESP], 0xfffc);
}

#[test]
fn state_round_trip() {
    extern crate std;
    use std::vec::Vec;
    struct Writer(Vec<u8>);
    impl top_state::Put for Writer {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let mut cpu = Cpu::reset();
    cpu.activity = Activity::Halted;
    cpu.hold = Hold::All;
    cpu.trap = DR6_BS;
    cpu.nmi = true;
    cpu.in_nmi = true;
    cpu.registers.eip = 0x1234;
    let mut file = Writer(Vec::new());
    cpu.put_file(&mut file);
    let mut loaded = Cpu::reset();
    loaded.get_file(&mut file.0.as_slice()).unwrap();
    assert_eq!(loaded, cpu);
}

/// Linear address of offset 20h in `DS`.
const WATCHED: u32 = ((DATA as u32) << 4) + 0x20;
const FIRST: u32 = ((CODE as u32) << 4) + START;

impl Machine {
    /// Watch an address with breakpoint 0 and the use field `usage`.
    fn watch(&mut self, address: u32, usage: u32) {
        self.cpu.registers.breakpoint[0] = address;
        self.cpu.registers.dr7 |= 1 | usage << 16;
    }

    fn status(&self) -> u32 {
        self.cpu.registers.dr6
    }
}

#[test]
fn breakpoints_come_in_the_documented_order() {
    // MOV [20h], AL. Everything waits at the boundary behind it.
    let mut m = Machine::with_flags(&[0xa2, 0x20, 0, 0x90, 0x90], TF | IF);
    m.watch(WATCHED, 1);
    m.cpu.registers.breakpoint[1] = FIRST + 3;
    m.cpu.registers.dr7 |= 4;
    m.runs(&[I]);
    m.cpu.nmi();
    m.line = true;
    m.runs(&[DEBUG]);
    assert_eq!((m.stacked(0), m.status()), (START + 3, DR6_BS | 1));
    m.runs(&[NMI, I, I, REQUEST]);
    assert_eq!(m.stacked(0), START + 3);
    m.line = false;
    m.runs(&[I, DEBUG]);
    // The status only grows.
    assert_eq!((m.stacked(0), m.status()), (START + 3, DR6_BS | 3));
}

#[test]
fn an_instruction_breakpoint_comes_before_the_faults_of_the_instruction() {
    let mut m = Machine::new(&[0x3e, 0x0f, 0xff]);
    // Not at its first byte.
    m.watch(FIRST + 1, 0);
    m.runs(&[Event::Interrupt(6), I]);
    m.watch(FIRST, 0);
    m.runs(&[DEBUG, I, DEBUG, I]);
    // RF leaves it masked until the instruction completes.
    m.cpu.registers.eflags |= RF;
    m.runs(&[Event::Interrupt(6)]);
    assert!(m.cpu.registers.flag(RF));
}

#[test]
fn data_breakpoints_tell_reads_from_writes() {
    let read: &[u8] = &[0xa0, 0x20, 0, 0x90];
    let write: &[u8] = &[0xa2, 0x20, 0, 0x90];
    // ADD [20h], AL reads and writes. LEA does neither.
    let both: &[u8] = &[0x00, 0x06, 0x20, 0, 0x90];
    let neither: &[u8] = &[0x8d, 0x06, 0x20, 0, 0x90];
    for (code, uses) in [
        (read, [false, false, false, true]),
        (write, [false, true, false, true]),
        (both, [false, true, false, true]),
        (neither, [false; 4]),
    ] {
        for (usage, hit) in (0..).zip(uses) {
            let mut m = Machine::new(code);
            m.watch(WATCHED, usage);
            m.runs(&[I, if hit { DEBUG } else { I }]);
            assert_eq!(m.status(), u32::from(hit), "{code:x?} use {usage}");
        }
    }
}

#[test]
fn a_repeated_instruction_stops_behind_the_element() {
    // REP STOSB
    let mut m = Machine::new(&[0xf3, 0xaa, 0x90]);
    m.cpu.registers.gpr[gpr::ECX] = 3;
    let extra = m.cpu.registers.seg[Seg::Es as usize].base;
    m.watch(extra + 1, 1);
    m.runs(&[I, I, DEBUG]);
    assert_eq!((m.stacked(0), m.status()), (START, 1));
    assert_eq!(m.cpu.registers.gpr[gpr::ECX], 1);
    m.runs(&[I, I, I]);
    assert_eq!(m.cpu.registers.eip, START + 3);

    // RF lasts until the last element.
    let mut m = Machine::with_flags(&[0xf3, 0xaa, 0x90], RF);
    m.cpu.registers.gpr[gpr::ECX] = 3;
    m.watch(FIRST, 0);
    m.runs(&[I, I]);
    assert!(m.cpu.registers.flag(RF));
    m.runs(&[I]);
    assert!(!m.cpu.registers.flag(RF));
}

#[test]
fn a_stack_segment_load_holds_breakpoints() {
    // MOV SS, [20h]
    let mut m = Machine::new(&[0x8e, 0x16, 0x20, 0, 0x90, 0x90]);
    let at = WATCHED as usize;
    m.ram.bytes[at..at + 2].copy_from_slice(&STACK.to_le_bytes());
    m.watch(WATCHED, 3);
    m.cpu.registers.breakpoint[1] = FIRST + 4;
    m.cpu.registers.dr7 |= 4;
    m.cpu.nmi();
    m.cpu.in_nmi = true;
    m.runs(&[I]);
    m.cpu.in_nmi = false;
    m.runs(&[I, DEBUG]);
    assert_eq!((m.stacked(0), m.status()), (START + 5, 1));
    m.runs(&[NMI]);

    // The instruction behind the load faults: the trap comes in its handler.
    let faulty = || {
        let mut m = Machine::new(&[0x8e, 0x16, 0x20, 0, 0x0f, 0xff]);
        m.ram.bytes[at..at + 2].copy_from_slice(&STACK.to_le_bytes());
        m.watch(WATCHED, 3);
        m.runs(&[I]);
        m
    };
    let mut m = faulty();
    m.runs(&[Event::Interrupt(6), DEBUG]);
    assert_eq!((m.stacked(0), m.status()), (0x60, 1));
    m.runs(&[I, I]);
    // A shutdown loses it.
    let mut m = faulty();
    let limit = m.cpu.registers.idtr.limit;
    m.cpu.registers.idtr.limit = 0;
    m.runs(&[Event::Shutdown]);
    m.cpu.registers.idtr.limit = limit;
    m.cpu.nmi();
    m.runs(&[NMI, I]);
    assert_eq!(m.status(), 0);
}

#[test]
fn an_instruction_that_faults_reports_no_access() {
    // BOUND AX, [20h] with both bounds 0.
    let mut m = Machine::new(&[0x62, 0x06, 0x20, 0]);
    m.cpu.registers.gpr[gpr::EAX] = 1;
    m.watch(WATCHED, 3);
    m.runs(&[Event::Interrupt(5), I]);
    assert_eq!(m.status(), 0);
    m.cpu.registers.gpr[gpr::EAX] = 0;
    m.runs(&[I, DEBUG]);
}

#[test]
fn only_the_frame_of_a_software_interrupt_counts() {
    let flags = (u32::from(STACK) << 4) + 0x0ffe;
    let mut m = Machine::new(&[0xcd, 0x21]);
    m.watch(flags, 1);
    m.runs(&[Event::Interrupt(0x21), DEBUG]);
    assert_eq!((m.stacked(0), m.status()), (0x210, 1));
    // The frame of an external one, and of the debug trap itself.
    let mut m = Machine::with_flags(NOPS, IF);
    m.watch(flags, 1);
    m.line = true;
    m.runs(&[REQUEST, I]);
    m.line = false;
    m.cpu.registers.eflags |= TF;
    m.runs(&[I, DEBUG, I]);
    assert_eq!(m.status(), DR6_BS);
}

#[test]
fn general_detect_guards_the_debug_registers() {
    // MOV EAX, DR0 and MOV DR0, EAX
    for opcode in [0x21, 0x23] {
        let mut m = Machine::new(&[0x0f, opcode, 0xc0, 0x90]);
        m.cpu.registers.dr7 = DR7_GD | 0x0400_0300;
        m.runs(&[DEBUG]);
        assert_eq!((m.stacked(0), m.status()), (START, DR6_BD));
        assert_eq!(m.cpu.registers.dr7, 0x0400_0300);
        // The handler has cleared GD, so the instruction runs.
        m.runs(&[I, I]);
        assert_eq!(m.cpu.registers.eip, START + 3);
    }
    // RF masks it.
    let mut m = Machine::with_flags(&[0x0f, 0x21, 0xc0], RF);
    m.cpu.registers.dr7 = DR7_GD;
    m.runs(&[I]);
    assert_eq!((m.status(), m.cpu.registers.dr7), (0, DR7_GD));
    // Any debug exception clears it, INT 1 does not.
    let mut m = Machine::with_flags(&[0xcd, 1, 0x90], TF);
    m.cpu.registers.dr7 = DR7_GD;
    m.runs(&[DEBUG]);
    assert_eq!(m.cpu.registers.dr7, DR7_GD);
    m.runs(&[I, I, DEBUG]);
    assert_eq!(m.cpu.registers.dr7, 0);
}

/// Clocks of a step.
fn clocks(m: &mut Machine) -> u32 {
    let mut port = Port::new(&mut m.ram);
    m.cpu.step(&mut port, m.line);
    port.clock()
}

#[test]
fn clocks_of_a_real_mode_entry() {
    for (code, line, count) in [
        (&[0xcd, 0x40][..], false, 37),
        (&[0xcc], false, 33),
        (&[0xf1], false, 33),
        (&[0xce], false, 35),
        // BOUND AX, [0]: the reads of the bounds are in the count.
        (&[0x62, 0x06, 0, 0], false, 44),
        // The acknowledge cycles come before the entry.
        (NOPS, true, 8 + 33),
        // An undefined opcode.
        (&[0x0f, 0xff], false, 33),
    ] {
        let mut m = Machine::with_flags(code, IF | OF);
        m.cpu.registers.gpr[gpr::EAX] = 5;
        m.line = line;
        m.cpu.warm(&mut m.ram);
        assert_eq!(clocks(&mut m), count, "{code:x?}");
    }
}

#[test]
fn a_transfer_pays_for_the_components_of_the_next_instruction() {
    // JMP $+2; ADD word [100h], 1234h with opcode, ModRM, address, immediate.
    // The bus brings the sixth byte one clock too late for the `m` of 4.
    let code = &[0xeb, 0, 0x81, 0x06, 0, 1, 0x34, 0x12, 0x90];
    let mut m = Machine::new(code);
    m.cpu.warm(&mut m.ram);
    assert_eq!([(); 3].map(|()| clocks(&mut m)), [7, 5 + 7, 3]);
    // An interrupt behind the jump does not pay, nor does the handler. Its
    // IRET has no `m`, but the queue is empty behind it.
    let mut m = Machine::with_flags(code, IF);
    m.cpu.warm(&mut m.ram);
    assert_eq!(clocks(&mut m), 7);
    // The acknowledge waits one clock for a fetch that has begun.
    m.line = true;
    assert_eq!(clocks(&mut m), 1 + 8 + 33);
    m.line = false;
    assert_eq!([(); 2].map(|()| clocks(&mut m)), [24, 8 + 7]);
}

#[test]
fn a_look_at_the_interrupt_line_does_not_change_a_halted_processor() {
    let mut m = Machine::with_flags(&[0xf4], IF);
    m.cpu.warm(&mut m.ram);
    clocks(&mut m);
    let mut whole = m.cpu;
    whole.rest(100);
    for part in [1, 60, 39] {
        assert_eq!(clocks(&mut m), 0);
        m.cpu.rest(part);
    }
    assert_eq!(m.cpu, whole);
}

#[test]
fn a_rest_ends_the_last_bus_cycle() {
    // As in the test above, but with time between the jump and the interrupt.
    let mut m = Machine::with_flags(&[0xeb, 0, 0x81, 0x06, 0, 1, 0x34, 0x12, 0x90], IF);
    m.cpu.warm(&mut m.ram);
    assert_eq!(clocks(&mut m), 7);
    let mut parts = m.cpu;
    m.cpu.rest(100);
    for clocks in [1, 60, 39] {
        parts.rest(clocks);
    }
    assert_eq!(parts, m.cpu);
    m.line = true;
    assert_eq!(clocks(&mut m), 8 + 33);
}

#[test]
fn an_impossible_processor_is_refused() {
    let good = Cpu::reset();
    assert!(good.valid());
    let changes: [fn(&mut Cpu); 3] = [
        |cpu| cpu.registers.level = 4,
        |cpu| cpu.trap = 0x10,
        |cpu| cpu.spent = FAR,
    ];
    for (index, change) in changes.into_iter().enumerate() {
        let mut cpu = good;
        change(&mut cpu);
        assert!(!cpu.valid(), "{index}");
    }
}
