// SPDX-License-Identifier: MPL-2.0
use alloc::{vec, vec::Vec};

use top_state::MemId;

use super::*;
use crate::step::{Progress, State, Steps};

const RECORD: MemId = MemId {
    path: [1, 1, 0, 0],
    key: 1,
};
const CODE: usize = 0x1_0000;
const LINE: u16 = 0x30;
/// Ticks between two interrupts.
const PERIOD: u64 = 700_001;

/// A loop with every kind of call: odd stack and string operands, ports, a
/// locked operand, a software interrupt and an external one.
fn program() -> Vec<u8> {
    let mut code = vec![
        0x31, 0xc0, // XOR AX, AX
        0x8e, 0xd0, 0xbc, 0x01, 0x80, // MOV SS, AX; MOV SP, 8001h
        0x8e, 0xd8, 0x8e, 0xc0, 0xfb, // MOV DS, AX; MOV ES, AX; STI
    ];
    let start = code.len();
    code.extend([
        0xb9, 5, 0, 0xbe, 1, 0x40, 0xbf, 0, 0x50, // MOV CX, 5; SI, 4001h; DI, 5000h
        0xf3, 0xa5, 0xe5, 0x20, 0xe7, 0x22, // REP MOVSW; IN AX, 20h; OUT 22h, AX
        0x66, 0x50, 0x66, 0x58, 0xcd, 0x40, // PUSH EAX; POP EAX; INT 40h
        0xf0, 0xff, 0x06, 0x00, 0x60, // LOCK INC WORD [6000h]
    ]);
    code.push(0xeb);
    code.push((start as u8).wrapping_sub(code.len() as u8 + 1));
    code
}

/// Memory whose waits and ports depend on the tick, and an interrupt line that
/// rises again some time after each acknowledge.
struct Machine {
    memory: Vec<u8>,
    rises: u64,
    calls: Vec<(Access, u64)>,
    target: u64,
}

impl Machine {
    fn new() -> Self {
        let mut memory = vec![0x5a; 1 << 20];
        let mut put = |at: usize, bytes: &[u8]| {
            memory[at..at + bytes.len()].copy_from_slice(bytes);
        };
        // The reset vector jumps to 1000:0000.
        put(0xf_fff0, &[0xea, 0, 0, 0, 0x10]);
        put(CODE, &program());
        put(4 * 0x40, &[0, 1, 0, 0x10]);
        put(4 * usize::from(LINE), &[0x10, 1, 0, 0x10]);
        put(CODE + 0x100, &[0xcf]);
        // PUSH AX; IN AL, 21h; POP AX; IRET
        put(CODE + 0x110, &[0x50, 0xe4, 0x21, 0x58, 0xcf]);
        Self {
            memory,
            rises: PERIOD,
            calls: Vec::new(),
            target: 0,
        }
    }

    /// Run to a target, as a machine does.
    fn run(&mut self, steps: &mut Steps<Cpu>, target: u64) {
        let from = core::mem::replace(&mut self.target, target);
        loop {
            let boundary = steps.boundary();
            if boundary.is_some_and(|boundary| boundary >= target) {
                return;
            }
            let level = boundary.is_some_and(|boundary| boundary >= self.rises);
            match steps.run(level, from, target, self).unwrap() {
                Progress::Open => return,
                Progress::Complete(event) => {
                    assert!(matches!(event, Event::Instruction | Event::Interrupt(_)));
                }
            }
        }
    }
}

impl Board<Access> for Machine {
    fn call(&mut self, access: Access, at: u64) -> Answer {
        assert!(at < self.target);
        assert!(self.calls.last().is_none_or(|(_, last)| *last <= at));
        self.calls.push((access, at));
        let place = |address: u32| address as usize & 0xf_ffff;
        let wait = (at / clock::CPU % 7 / 4) as u32;
        match access {
            Access::Read { address, word, .. } => {
                let low = self.memory[place(address)];
                let high = if word {
                    self.memory[place(address + 1)]
                } else {
                    0
                };
                let value = u16::from_le_bytes([low, high]);
                Answer { value, wait }
            }
            Access::Write {
                address,
                value,
                word,
                ..
            } => {
                let [low, high] = value.to_le_bytes();
                self.memory[place(address)] = low;
                if word {
                    self.memory[place(address + 1)] = high;
                }
                Answer { value: 0, wait }
            }
            Access::PortIn { .. } => Answer {
                value: (at / clock::CPU) as u16,
                wait: 3,
            },
            Access::PortOut { .. } => Answer { value: 0, wait: 3 },
            Access::Hold { .. } => Answer::default(),
            Access::Acknowledge { second } => {
                if second {
                    self.rises = at + PERIOD;
                }
                Answer {
                    value: LINE,
                    wait: 1,
                }
            }
        }
    }
}

const END: u64 = 6_000_000;

fn machine() -> (Machine, Steps<Cpu>) {
    (Machine::new(), Steps::new(Cpu::reset(), 0, RECORD))
}

fn assert_same(found: &(Machine, Steps<Cpu>), wanted: &(Machine, Steps<Cpu>)) {
    assert_eq!(found.0.calls, wanted.0.calls);
    assert_eq!(found.0.memory, wanted.0.memory);
    assert_eq!(found.1.state(), wanted.1.state());
    assert_eq!(found.1.processor(), wanted.1.processor());
    assert_eq!(found.1.record().bytes(), wanted.1.record().bytes());
}

#[test]
fn the_program_makes_every_kind_of_call() {
    let (mut machine, mut steps) = machine();
    machine.run(&mut steps, END);
    let kinds: Vec<u32> = machine
        .calls
        .iter()
        .map(|(access, _)| step::Access::kind(*access).into())
        .collect();
    let count = |kind| kinds.iter().filter(|k| **k == kind).count();
    // Methods 1 to 6, with their purposes and widths.
    for kind in [
        0x11, 0x12, 0x13, 0x15, 0x22, 0x23, 0x30, 0x31, 0x41, 0x50, 0x51, 0x60, 0x61,
    ] {
        assert!(count(kind) >= 5, "{kind:x}");
    }
}

#[test]
fn a_run_in_parts_is_the_same_as_one_run() {
    let mut wanted = machine();
    wanted.0.run(&mut wanted.1, END);
    // Less than a clock, less than a cycle, and more than an instruction.
    for part in [997, 2_160, 6_481, 50_021, 1_000_003] {
        let mut found = machine();
        let mut open = 0;
        let mut target = 0;
        while target < END {
            target = END.min(target + part);
            found.0.run(&mut found.1, target);
            open += u32::from(found.1.boundary().is_none());
        }
        assert!(open > 0);
        assert_same(&found, &wanted);
    }
}

#[test]
fn a_state_at_any_tick_goes_on_the_same_way() {
    let mut wanted = machine();
    wanted.0.run(&mut wanted.1, END);
    let mut found = machine();
    let mut target = 0;
    while target < END {
        target = END.min(target + 7_919);
        found.0.run(&mut found.1, target);
        // Move to another processor, by its state only.
        let mut other = Steps::new(Cpu::reset(), 0, RECORD);
        let state: State = found.1.state();
        assert_eq!(state.validate::<Cpu>(), Ok(()));
        other.restore(*found.1.processor(), state);
        assert!(other.record_mut().write(0, found.1.record().bytes()));
        found.1 = other;
    }
    assert_same(&found, &wanted);
}
