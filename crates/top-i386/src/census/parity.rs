// SPDX-License-Identifier: MPL-2.0
//! The same program and CPU digest in both feature configurations.

extern crate std;

use std::vec::Vec;

use top_x86::Width;

use crate::execute::bench::{Bench, GLOBAL, Ram};
use crate::{Bus, Cpu, Event, Port, Purpose, Reply};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cycle {
    Read(u32, bool, Purpose, u32),
    Write(u32, u16, bool, Purpose, u32),
    Hold(bool, u32),
}

pub(super) struct Trace {
    pub ram: Ram,
    pub log: Vec<Cycle>,
}

impl Bus for Trace {
    fn read(&mut self, at: u32, word: bool, use_: Purpose, clock: u32) -> Reply {
        self.log.push(Cycle::Read(at, word, use_, clock));
        let mut reply = self.ram.read(at, word, use_, clock);
        reply.wait = 1;
        reply
    }

    fn write(&mut self, at: u32, value: u16, word: bool, use_: Purpose, clock: u32) -> u32 {
        self.log.push(Cycle::Write(at, value, word, use_, clock));
        self.ram.write(at, value, word, use_, clock);
        2
    }

    fn hold_allowed(&mut self, allowed: bool, clock: u32) {
        self.log.push(Cycle::Hold(allowed, clock));
        self.ram.hold_allowed(allowed, clock);
    }

    fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
        panic!("the program has no port reads");
    }

    fn port_out(&mut self, _: u32, _: u16, _: bool, _: u32) -> u32 {
        panic!("the program has no port writes");
    }

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        panic!("the program has no external interrupts");
    }
}

pub(super) fn program() -> (Cpu, Trace) {
    let mut b = Bench::new(&[
        0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x0f, 0x01, 0x16, 0x00,
        0x02, // LGDT [0200h]
        0x0f, 0x01, 0x1e, 0x06, 0x02, // LIDT [0206h]
        0xb8, 0x00, 0x30, // MOV AX, 3000h
        0x0f, 0x22, 0xd8, // MOV CR3, EAX
        0x0f, 0x22, 0xd8, // reload the same CR3
        0x66, 0xb8, 0x0f, 0, 0, 0x80, // MOV EAX, 8000000Fh
        0x0f, 0x22, 0xc0, // MOV CR0, EAX
        0xea, 0, 3, 8, 0, // JMP 0008:0300h
    ]);
    b.ram.bytes[0x8200..0x820c].copy_from_slice(&[0x7f, 0, 0, 0x40, 0, 0, 0x7f, 0, 0, 0x60, 0, 0]);
    b.segment(8, 0x1000, 0xffff, 0x9b);
    b.poke(0, GLOBAL + 12, 0x0040_9b00, Width::Dword);
    b.gate(0x6000 + 14 * 8, 8, 0x400, 0x8e, 0);
    b.poke(0, 0x3000, 0x5007, Width::Dword);
    for (page, entry) in [
        (1, 0x1007),
        (4, 0x4003),
        (6, 0x6003),
        (8, 0x8003),
        (16, 0x10003),
    ] {
        b.poke(0, 0x5000 + 4 * page, entry, Width::Dword);
    }
    b.ram.bytes[0x1300..0x130c].fill(0x90);
    b.ram.bytes[0x130c..0x1318].copy_from_slice(&[
        0xf0, 0xfe, 0x05, 0, 1, 0, 0, // LOCK INC byte [0100h]
        0xa0, 0, 0x10, 0, 0, // MOV AL, [1000h], on an absent page
    ]);
    b.ram.bytes[0x1400] = 0xf4;
    let mut cpu = Cpu::reset();
    cpu.registers = b.r;
    (
        cpu,
        Trace {
            ram: b.ram,
            log: Vec::new(),
        },
    )
}

pub(super) fn run(mut step: impl FnMut() -> Event) {
    for index in 0..34 {
        let expected = match index {
            31 => Event::Interrupt(14),
            33 => Event::Halted,
            _ => Event::Instruction,
        };
        assert_eq!(step(), expected, "step {index}");
    }
}

#[test]
fn final_cpu_digest() {
    let (mut cpu, mut bus) = program();
    run(|| cpu.step(&mut Port::new(&mut bus), false));
    assert_eq!(cpu.registers.cr2, 0x9000);
    assert_eq!(
        top_state::scalar_hash(*b"I386", *b"CPU ", &cpu),
        2_506_378_343_159_887_420
    );
}
