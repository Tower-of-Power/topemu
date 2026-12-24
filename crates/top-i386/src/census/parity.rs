// SPDX-License-Identifier: MPL-2.0
//! The same program and CPU digest in both feature configurations.

extern crate std;

use std::vec::Vec;

use top_x86::Width;

use crate::execute::bench::{Bench, GLOBAL, Ram, at};
use crate::{Bus, Cpu, Event, Port, Purpose, Reply};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cycle {
    Read(u32, bool, Purpose, u32),
    Write(u32, u16, bool, Purpose, u32),
    Hold(bool, u32),
    /// End of a step: its clocks and its wait states.
    End(u32, u32),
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

/// Real mode, a switch to protected mode with paging, a visit to level 3, and
/// a page fault that ends at `HLT`.
pub(super) fn program() -> (Cpu, Trace) {
    let mut b = Bench::new(&[
        0xcd, 0x20, // INT 20h
        0xf6, 0xe0, // MUL AL
        0x74, 0x00, // JZ, on an undefined flag
        0x0f, 0x01, 0x16, 0x00, 0x02, // LGDT [0200h]
        0x0f, 0x01, 0x1e, 0x06, 0x02, // LIDT [0206h]
        0xb8, 0x00, 0x30, // MOV AX, 3000h
        0x0f, 0x22, 0xd8, // MOV CR3, EAX
        0x0f, 0x22, 0xd8, // reload the same CR3
        0x66, 0xb8, 0x0f, 0, 0, 0x80, // MOV EAX, 8000000Fh
        0x0f, 0x22, 0xc0, // MOV CR0, EAX
        0xea, 0, 3, 8, 0, // JMP 0008:0300h
    ]);
    b.poke(0, 0x20 * 4, 0x0100_0100, Width::Dword);
    b.ram.bytes[0x8200..0x820c].copy_from_slice(&[0x7f, 0, 0, 0x40, 0, 0, 0xff, 0, 0, 0x60, 0, 0]);
    b.segment(0x08, 0x1000, 0xffff, 0x9b);
    b.segment(0x10, 0x1_0000, 0xffff, 0x92);
    b.segment(0x18, 0x1000, 0xffff, at(3, 0x9a));
    b.segment(0x20, 0x1_0000, 0xffff, at(3, 0x92));
    for selector in [0x08, 0x18] {
        let at = GLOBAL + selector + 6;
        b.poke(0, at, 0x40, Width::Byte);
    }
    b.gate(GLOBAL + 0x28, 0x08, 0x3c0, at(3, 0x8c), 0);
    b.segment(0x48, 0x6100, 0x67, 0x89);
    b.poke(0, 0x6104, 0x0c00, Width::Dword);
    b.poke(0, 0x6108, 0x10, Width::Dword);
    for (vector, offset, access) in [
        (0x0d, 0x3e0, 0x8e),
        (0x0e, 0x3f0, 0x8e),
        (0x10, 0x3d0, at(3, 0x8f)),
        (0x11, 0x3d0, 0x8e),
    ] {
        b.gate(0x6000 + vector * 8, 0x08, offset, access, 0);
    }
    b.poke(0, 0x3000, 0x5007, Width::Dword);
    for (page, entry) in [(1, 0x1007), (4, 0x4003), (6, 0x6003), (16, 0x1_0007)] {
        b.poke(0, 0x5000 + 4 * page, entry, Width::Dword);
    }
    for (offset, code) in [
        (0x100, &[0xcf][..]), // IRET in real mode
        (
            0x300,
            &[
                0x66, 0xb8, 0x10, 0, // MOV AX, 10h
                0x8e, 0xd0, // MOV SS, AX
                0x66, 0xb8, 0x48, 0, // MOV AX, 48h
                0x0f, 0x00, 0xd8, // LTR AX
                0x6a, 0x23, // PUSH 23h
                0x68, 0, 8, 0, 0, // PUSH 800h
                0x6a, 0x1b, // PUSH 1Bh
                0x68, 0x80, 3, 0, 0,    // PUSH 380h
                0xcb, // RETF to level 3
            ],
        ),
        (
            0x380,
            &[
                0x66, 0xb8, 0x23, 0, // MOV AX, 23h
                0x8e, 0xd8, // MOV DS, AX
                0x9a, 0, 0, 0, 0, 0x2b, 0, // CALL gate 002Bh
                0xcd, 0x10, // INT 10h, a trap gate of level 3
                0xcd, 0x11, // INT 11h, a gate of level 0
                0xf0, 0xfe, 0x05, 0, 1, 0, 0, // LOCK INC byte [0100h]
                0xa0, 0, 0x10, 0, 0, // MOV AL, [1000h], on an absent page
            ],
        ),
        (0x3c0, &[0xcb]), // RETF to level 3
        (0x3d0, &[0xcf]), // IRETD
        (
            0x3e0,
            &[
                0x83, 0xc4, 0x04, // ADD ESP, 4
                0x83, 0x04, 0x24, 0x02, // ADD dword [ESP], 2
                0xcf, // IRETD behind the INT
            ],
        ),
        (0x3f0, &[0xf4]), // HLT
    ] {
        b.ram.bytes[0x1000 + offset..][..code.len()].copy_from_slice(code);
    }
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

/// Run to the end and check every event that is not a plain instruction.
pub(super) fn run(mut step: impl FnMut() -> Event) {
    let events: Vec<_> = (0..35)
        .map(|_| step())
        .filter(|event| *event != Event::Instruction)
        .collect();
    assert_eq!(
        events,
        [
            Event::Interrupt(0x20),
            Event::Interrupt(0x10),
            Event::Interrupt(13),
            Event::Interrupt(14),
            Event::Halted,
        ]
    );
}

/// FNV-1a of the text of every cycle.
fn digest(log: &[Cycle]) -> u64 {
    log.iter()
        .flat_map(|cycle| std::format!("{cycle:?}").into_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

#[test]
fn state_and_bus_log_digests() {
    let (mut cpu, mut bus) = program();
    run(|| {
        let mut port = Port::new(&mut bus);
        let event = cpu.step(&mut port, false);
        let end = Cycle::End(port.clock(), port.waits());
        bus.log.push(end);
        assert!(cpu.valid());
        event
    });
    assert_eq!(cpu.registers.cr2, 0x1_1000);
    assert_eq!(cpu.registers.cpl(), 0);
    assert_eq!(
        (
            top_state::scalar_hash(*b"I386", *b"CPU ", &cpu),
            digest(&bus.log)
        ),
        (5_941_316_509_243_939_976, 3_306_102_033_246_568_311)
    );
}
