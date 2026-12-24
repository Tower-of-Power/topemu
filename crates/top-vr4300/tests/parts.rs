// SPDX-License-Identifier: MPL-2.0
//! Instructions cut between their requests on the bus.

use top_state::file::{assert_locked_layout, layout};
use top_vr4300::cp0::status;
use top_vr4300::{Access, Bus, CPU_CHUNK, CPU_VERSION, Cpu, Delay, Exception, Part, Step};

const CACHED: u64 = 0xffff_ffff_8000_0000;
const UNCACHED: u64 = 0xffff_ffff_a000_0000;

/// Memory that notes its requests. Each one takes ten clocks.
struct Ram {
    bytes: Vec<u8>,
    seen: Vec<(Access, u32)>,
}

impl Bus for Ram {
    fn read(&mut self, physical: u32, bytes: u32) -> u64 {
        let at = physical as usize;
        self.bytes[at..at + bytes as usize]
            .iter()
            .fold(0, |value, byte| value << 8 | u64::from(*byte))
    }

    fn write(&mut self, physical: u32, bytes: u32, value: u64) {
        let (at, count) = (physical as usize, bytes as usize);
        self.bytes[at..at + count].copy_from_slice(&value.to_be_bytes()[8 - count..]);
    }

    fn clocks(&mut self, access: Access, physical: u32) -> u32 {
        self.seen.push((access, physical));
        10
    }
}

const fn imm(row: u32, s: u32, t: u32, value: u16) -> u32 {
    row << 26 | s << 21 | t << 16 | value as u32
}

fn machine(start: u64, program: &[u32]) -> (Cpu, Ram) {
    let mut cpu = Cpu::new(0x0b22);
    cpu.cp0.status = 0;
    cpu.registers.pc = start;
    let mut ram = Ram {
        bytes: vec![0; 0x1_0000],
        seen: Vec::new(),
    };
    for (index, word) in program.iter().enumerate() {
        ram.bytes[4 * index..4 * index + 4].copy_from_slice(&word.to_be_bytes());
    }
    (cpu, ram)
}

/// A store to one line, a branch, and in its delay slot a load from another
/// line in the same place of the cache.
fn program() -> (Cpu, Ram) {
    let (mut cpu, ram) = machine(
        CACHED,
        &[
            imm(43, 2, 6, 0),
            imm(4, 0, 0, 2),
            imm(35, 3, 5, 0),
            0,
            imm(13, 0, 7, 9),
        ],
    );
    cpu.registers.set(2, CACHED + 0x3450);
    cpu.registers.set(3, CACHED + 0x5450);
    cpu.registers.set(6, 0x1234_5678);
    (cpu, ram)
}

#[test]
fn a_part_makes_one_request() {
    let (mut cpu, mut ram) = program();
    ram.bytes[0x5450..0x5454].copy_from_slice(&[9, 8, 7, 6]);
    // The store: a line for the instruction, then one for the data.
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    assert_eq!(ram.seen, [(Access::InstructionFill, 0)]);
    assert!(!cpu.between_instructions());
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(11)));
    assert_eq!(ram.seen[1..], [(Access::DataFill, 0x3450)]);
    assert!(cpu.between_instructions());
    // The branch needs no request.
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(1)));
    assert_eq!(cpu.registers.delay, Delay::Taken);

    // The load in the delay slot, cut between write-back and fill.
    ram.seen.clear();
    let before = cpu.registers;
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    assert_eq!(ram.seen, [(Access::DataWriteBack, 0x3450)]);
    assert_eq!(ram.bytes[0x3450..0x3454], [0x12, 0x34, 0x56, 0x78]);
    assert_eq!(cpu.registers, before);
    assert!(!cpu.between_instructions());
    // Another device writes the line that comes next.
    ram.bytes[0x5450] = 1;
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(11)));
    assert_eq!(ram.seen[1..], [(Access::DataFill, 0x5450)]);
    assert_eq!(cpu.registers.get(5), 0x0108_0706);
    assert_eq!(cpu.registers.pc, CACHED + 0x10);
    assert_eq!(cpu.registers.delay, Delay::None);
}

#[test]
fn an_uncached_access_waits_for_its_fetch() {
    let (mut cpu, mut ram) = machine(UNCACHED, &[imm(35, 2, 5, 0)]);
    cpu.registers.set(2, UNCACHED + 0x100);
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    // The device answers what it holds when the request comes.
    ram.bytes[0x103] = 7;
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(11)));
    assert_eq!(cpu.registers.get(5), 7);
    let seen = [(Access::Fetch, 0), (Access::Read(4), 0x100)];
    assert_eq!(ram.seen, seen);
}

#[test]
fn parts_and_steps_agree() {
    let (mut whole, mut first) = program();
    let (mut cut, mut second) = program();
    for _ in 0..5 {
        let Step::Done(expected) = whole.step(&mut first) else {
            panic!("an instruction completes");
        };
        let mut clocks = 0;
        loop {
            // A saved state is a copy at the end of any part.
            let mut copy = cut;
            match copy.part(&mut second) {
                Part::Wait(wait) => clocks += wait,
                Part::End(Step::Done(rest)) => {
                    clocks += rest;
                    cut = copy;
                    break;
                }
                Part::End(other) => panic!("{other:?}"),
            }
            cut = copy;
        }
        assert_eq!(clocks, expected);
        assert_eq!(cut, whole);
    }
    assert_eq!(first.bytes, second.bytes);
    assert_eq!(first.seen, second.seen);
    assert_eq!(cut.registers.get(7), 9);
}

#[test]
fn an_interrupt_waits_for_the_end_of_the_instruction() {
    let (mut cpu, mut ram) = machine(CACHED, &[imm(13, 0, 7, 9)]);
    cpu.cp0.status = status::IE | 0xff00;
    assert_eq!(cpu.part(&mut ram), Part::Wait(10));
    cpu.cp0.cause = 1 << 10;
    assert_eq!(cpu.part(&mut ram), Part::End(Step::Done(1)));
    assert_eq!(cpu.registers.get(7), 9);
    let interrupt = Part::End(Step::Exception(Exception::Interrupt));
    assert_eq!(cpu.part(&mut ram), interrupt);
}

#[test]
fn a_reset_drops_the_rest_of_the_instruction() {
    for enter in [Cpu::soft_reset, Cpu::non_maskable_interrupt] {
        let (mut cpu, mut ram) = machine(CACHED, &[imm(13, 0, 7, 9)]);
        assert_eq!(cpu.part(&mut ram), Part::Wait(10));
        enter(&mut cpu);
        assert!(cpu.between_instructions());
        assert_eq!(cpu.registers.get(7), 0);
    }
}

#[test]
fn the_layout_is_registered() {
    assert_locked_layout(CPU_CHUNK, CPU_VERSION, layout::<Cpu>());
}
