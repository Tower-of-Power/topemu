// SPDX-License-Identifier: MPL-2.0
//! Synthetic vectors. Each test can start at an acquired instruction or
//! run the entire power-on sequence. No firmware or wall time is involved.

extern crate std;

mod arithmetic;
mod control;
mod io;
mod timing;

use super::Run;
use crate::{
    Access, Boundary, Config, Control, Cycle, Interrupt, Lines, Phase, Registers, Reply, Tms9995,
    Width,
};
use std::vec;
use std::vec::Vec;

const WORK: u16 = 0xf000;
const CODE: u16 = 0x0200;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Board {
    memory: Vec<u8>,
    bits: Vec<bool>,
    trace: Vec<Cycle>,
    strap: bool,
    ready: bool,
}

impl Board {
    fn respond(&mut self, cycle: Cycle) -> Reply {
        self.trace.push(cycle);
        let mut reply = Reply {
            ready: self.ready,
            data: 0,
        };
        match cycle {
            Cycle::Release => reply.ready = self.strap,
            Cycle::Bus { access, phase } => match access {
                Access::Read { address, .. } => reply.data = self.memory[usize::from(address)],
                Access::Write { address, data } if phase == Phase::Start => {
                    self.memory[usize::from(address)] = data;
                }
                Access::Cru {
                    bit,
                    output,
                    internal: false,
                } => {
                    let line = &mut self.bits[usize::from(bit)];
                    if let Some(value) = output.filter(|_| phase == Phase::Start) {
                        *line = value;
                    }
                    reply.data = u8::from(*line);
                }
                _ => {}
            },
            _ => {}
        }
        reply
    }

    fn starts(&self) -> Vec<Access> {
        self.trace
            .iter()
            .filter_map(|cycle| match cycle {
                Cycle::Bus {
                    access,
                    phase: Phase::Start,
                } => Some(*access),
                _ => None,
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Rig {
    cpu: Tms9995,
    board: Board,
    lines: Lines,
}

impl Rig {
    fn cold() -> Self {
        Self {
            cpu: Tms9995::power_on(Config::default()),
            board: Board {
                memory: vec![0; 65536],
                bits: vec![false; 32768],
                trace: Vec::new(),
                strap: false,
                ready: true,
            },
            lines: Lines::default(),
        }
    }

    fn at(wp: u16, pc: u16, st: u16, words: &[u16]) -> Self {
        let mut rig = Self::cold();
        rig.program(pc, words);
        rig.cpu.regs = Registers { wp, pc, st };
        rig.cpu.prefetched = Some(words[0]);
        rig.cpu.run = Run::Start(None);
        rig
    }

    fn new(words: &[u16]) -> Self {
        Self::at(WORK, CODE, 0, words)
    }

    fn program(&mut self, mut address: u16, words: &[u16]) {
        for &word in words {
            self.put(address, word);
            address = address.wrapping_add(2);
        }
    }

    fn put(&mut self, address: u16, word: u16) {
        if self.cpu.peek(address, Width::Word).is_some() {
            self.cpu.chip.store(address & !1, Width::Word, word);
        } else {
            let index = usize::from(address & !1);
            self.board.memory[index..=index + 1].copy_from_slice(&word.to_be_bytes());
        }
    }

    fn word(&self, address: u16) -> u16 {
        self.cpu.peek(address, Width::Word).unwrap_or_else(|| {
            let index = usize::from(address & !1);
            u16::from_be_bytes([self.board.memory[index], self.board.memory[index + 1]])
        })
    }

    fn set(&mut self, reg: u16, word: u16) {
        self.put(self.cpu.registers().workspace(reg), word);
    }

    fn reg(&self, reg: u16) -> u16 {
        self.word(self.cpu.registers().workspace(reg))
    }

    fn tick(&mut self) -> Option<Boundary> {
        self.cpu
            .clock(self.lines, |cycle| self.board.respond(cycle))
    }

    fn next(&mut self) -> (Boundary, usize) {
        for clocks in 1..=512 {
            if let Some(boundary) = self.tick() {
                return (boundary, clocks);
            }
        }
        panic!(
            "no instruction or interrupt completed at {:?}",
            self.cpu.registers()
        );
    }

    fn instruction(&mut self, word: u16) -> usize {
        let (boundary, clocks) = self.next();
        assert_eq!(boundary, Boundary::Instruction(word));
        clocks
    }

    fn interrupt(&mut self, interrupt: Interrupt) -> usize {
        let (boundary, clocks) = self.next();
        assert_eq!(boundary, Boundary::Interrupt(interrupt));
        clocks
    }

    fn trace(&self, expected: &[Cycle]) {
        for (tick, pair) in self.board.trace.iter().zip(expected).enumerate() {
            assert_eq!(pair.0, pair.1, "first divergent CLKOUT {tick}");
        }
        assert_eq!(self.board.trace.len(), expected.len());
    }
}

fn read(address: u16, iaq: bool) -> Access {
    Access::Read { address, iaq }
}

fn write(address: u16, data: u8) -> Access {
    Access::Write { address, data }
}

fn start(access: Access) -> Cycle {
    Cycle::Bus {
        access,
        phase: Phase::Start,
    }
}

fn held(access: Access) -> Cycle {
    Cycle::Bus {
        access,
        phase: Phase::Continue,
    }
}
