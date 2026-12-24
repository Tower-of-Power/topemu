// SPDX-License-Identifier: MPL-2.0
//! Machine for the instruction tests: 128 KiB of memory and 64 KiB of ports
//! that keep what is written to them.

extern crate std;

use std::vec;
use std::vec::Vec;

use super::*;
use crate::bus::Reply;
use crate::regs::{CR0_PE, Segment, TableRegister, gpr};

/// Selectors of the machine, all apart from each other.
pub const CODE: u16 = 0x0100;
pub const DATA: u16 = 0x0800;
pub const EXTRA: u16 = 0x0c00;
/// Its segment base is `1_0000h`, so offsets up to `FFFFh` have memory.
pub const STACK: u16 = 0x1000;

/// Offset of the code.
pub const START: u32 = 0x0200;

pub struct Ram {
    pub bytes: Vec<u8>,
    /// One byte for each port.
    pub ports: Vec<u8>,
    /// Writes and data reads so far, ports included. Fetches do not count.
    pub accesses: usize,
    /// Changes of the hold state.
    pub holds: usize,
    /// Whether the processor refuses a bus hold now.
    pub kept: bool,
    /// The part of `accesses` that ran while it refused one.
    pub kept_accesses: usize,
    /// Answer at the operand port of the coprocessor.
    pub operand_port: u16,
    /// Vector that the interrupt controller gives.
    pub vector: u16,
    /// Interrupt acknowledge cycles so far.
    pub acknowledges: usize,
}

impl Ram {
    fn count(&mut self, data: bool) {
        self.accesses += usize::from(data);
        self.kept_accesses += usize::from(data && self.kept);
    }
}

impl Bus for Ram {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, _: u32) -> Reply {
        self.count(purpose != Purpose::Fetch);
        let at = address as usize;
        let high = if word { self.bytes[at + 1] } else { 0xee };
        Reply {
            value: u16::from_le_bytes([self.bytes[at], high]),
            wait: 0,
        }
    }

    fn write(&mut self, address: u32, value: u16, word: bool, _: Purpose, _: u32) -> u32 {
        self.count(true);
        let [low, high] = value.to_le_bytes();
        self.bytes[address as usize] = low;
        if word {
            self.bytes[address as usize + 1] = high;
        }
        0
    }

    fn hold_allowed(&mut self, allowed: bool, _: u32) {
        self.kept = !allowed;
        self.holds += 1;
    }

    fn port_in(&mut self, port: u32, word: bool, _: u32) -> Reply {
        self.count(true);
        if port == 0x0080_00fc {
            return Reply {
                value: self.operand_port,
                wait: 0,
            };
        }
        let at = port as usize;
        let high = if word { self.ports[at + 1] } else { 0xee };
        Reply {
            value: u16::from_le_bytes([self.ports[at], high]),
            wait: 0,
        }
    }

    fn port_out(&mut self, port: u32, value: u16, word: bool, _: u32) -> u32 {
        self.count(true);
        let [low, high] = value.to_le_bytes();
        self.ports[port as usize] = low;
        if word {
            self.ports[port as usize + 1] = high;
        }
        0
    }

    fn interrupt_acknowledge(&mut self, second: bool, _: u32) -> Reply {
        self.acknowledges += 1;
        Reply {
            value: if second { self.vector | 0xaa00 } else { 0x55 },
            wait: 0,
        }
    }
}

/// Linear addresses of the tables in protected mode.
pub const GLOBAL: u32 = 0x4000;
pub const LOCAL: u32 = 0x5000;
/// Offset of the last byte of either table: sixteen entries.
pub const TABLE_LIMIT: u16 = 0x7f;

/// Linear addresses of the task state segment and of its inner stack.
pub const TSS: u32 = 0x6000;
pub const NEW_STACK: u32 = 0x7000;
/// Stack pointer that the task gives.
pub const NEW_SP: u32 = 0x0800;

/// Access byte of a level.
pub const fn at(level: u8, access: u8) -> u8 {
    access | level << 5
}

pub struct Bench {
    pub r: Registers,
    pub ram: Ram,
    pub tlb: Tlb,
}

impl Bench {
    /// Real mode, `SP` = 1000h, the code at `CODE:START`.
    pub fn new(code: &[u8]) -> Self {
        let mut r = Registers::reset();
        r.load_real(Seg::Cs, CODE);
        r.load_real(Seg::Ds, DATA);
        r.load_real(Seg::Es, EXTRA);
        r.load_real(Seg::Ss, STACK);
        r.gpr = [0; 8];
        r.gpr[gpr::ESP] = 0x1000;
        r.eip = START;
        let mut bench = Self {
            r,
            ram: Ram {
                bytes: vec![0; 0x2_0000],
                ports: vec![0; 0x1_0000],
                operand_port: 0,
                accesses: 0,
                holds: 0,
                kept: false,
                kept_accesses: 0,
                vector: 0,
                acknowledges: 0,
            },
            tlb: Tlb::new(),
        };
        bench.code(code);
        bench
    }

    /// Protected mode at a privilege level, with the segments of real mode and
    /// two empty tables. The stack segment is of the same level.
    pub fn protected(code: &[u8], level: u8) -> Self {
        let mut bench = Self::new(code);
        let r = &mut bench.r;
        r.cr0 |= CR0_PE;
        r.level = level;
        r.gdtr = TableRegister {
            base: GLOBAL,
            limit: TABLE_LIMIT,
        };
        r.ldtr = Segment {
            base: LOCAL,
            limit: TABLE_LIMIT.into(),
            selector: 0x78,
            access: 0x82,
            big: false,
        };
        bench
    }

    /// Fill the table entry of a selector: base `12_3456h`, limit `6789h`.
    pub fn describe(&mut self, selector: u16, access: u8) {
        self.poke(0, Self::entry(selector), 0x3456_6789, Width::Dword);
        let high = 0x12 | u32::from(access) << 8;
        self.poke(0, Self::entry(selector) + 4, high, Width::Dword);
    }

    /// Fill the table entry of a selector with a segment of up to 64 KiB.
    pub fn segment(&mut self, selector: u16, base: u32, limit: u16, access: u8) {
        let at = Self::entry(selector);
        let low = base << 16 | u32::from(limit);
        self.poke(0, at, low, Width::Dword);
        let high = base >> 16 & 0xff | u32::from(access) << 8;
        self.poke(0, at + 4, high, Width::Dword);
    }

    /// Fill the eight bytes at a linear address with a gate.
    pub fn gate(&mut self, at: u32, selector: u16, offset: u32, access: u8, parameters: u8) {
        let low = u32::from(selector) << 16 | offset & 0xffff;
        self.poke(0, at, low, Width::Dword);
        let high = offset & 0xffff_0000 | u32::from(access) << 8 | u32::from(parameters);
        self.poke(0, at + 4, high, Width::Dword);
    }

    /// Give the task a stack for a level: a new stack segment at base 7000h
    /// with limit `FFFh`, and the pointer 800h. The task state segment is at
    /// 6000h.
    pub fn task_stack(&mut self, wide: bool, level: u8, selector: u16) {
        self.segment(selector, NEW_STACK, 0x0fff, at(level, 0x92));
        self.r.tr = Segment {
            base: TSS,
            limit: if wide { 0x67 } else { 0x2b },
            selector: 0x48,
            access: if wide { 0x8b } else { 0x83 },
            big: false,
        };
        let size = if wide { 4 } else { 2 };
        let field = TSS + size * (1 + 2 * u32::from(level));
        self.poke(0, field, NEW_SP, Width::Word);
        let selector = u32::from(selector) | u32::from(level);
        self.poke(0, field + size, selector, Width::Word);
    }

    /// Access byte in the table.
    pub fn access(&self, selector: u16) -> u8 {
        self.peek(0, Self::entry(selector) + 5, Width::Byte) as u8
    }

    fn entry(selector: u16) -> u32 {
        let table = if selector & 4 == 0 { GLOBAL } else { LOCAL };
        table + u32::from(selector & !7)
    }

    /// Put code at `CS:EIP`.
    pub fn code(&mut self, code: &[u8]) {
        let at = (self.r.seg[Seg::Cs as usize].base + self.r.eip) as usize;
        self.ram.bytes[at..at + code.len()].copy_from_slice(code);
    }

    pub fn step(&mut self) -> Step {
        step(&mut self.r, &mut self.tlb, &mut Port::new(&mut self.ram)).0
    }

    /// Run one instruction that must complete, and give its clocks.
    pub fn clocks(&mut self) -> u32 {
        let mut port = Port::new(&mut self.ram);
        let step = step(&mut self.r, &mut self.tlb, &mut port).0;
        assert_eq!(step, Step::Done);
        port.clock()
    }

    /// Run one instruction that must complete.
    pub fn done(&mut self) {
        assert_eq!(self.step(), Step::Done);
    }

    /// Run one instruction that must fault, and check that no register changed.
    pub fn faults(&mut self, exception: Exception) {
        self.faults_with(exception, 0);
    }

    /// The same with an error code.
    pub fn faults_with(&mut self, exception: Exception, code: u16) {
        let before = self.r;
        assert_eq!(self.step(), Step::Fault(Fault { exception, code }));
        assert_eq!(self.r, before);
    }

    fn at(selector: u16, offset: u32) -> usize {
        (usize::from(selector) << 4) + offset as usize
    }

    /// Little-endian value in memory.
    pub fn peek(&self, selector: u16, offset: u32, width: Width) -> u32 {
        let at = Self::at(selector, offset);
        let bytes = &self.ram.bytes[at..at + width.bytes() as usize];
        bytes.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b))
    }

    pub fn poke(&mut self, selector: u16, offset: u32, value: u32, width: Width) {
        let at = Self::at(selector, offset);
        let count = width.bytes() as usize;
        self.ram.bytes[at..at + count].copy_from_slice(&value.to_le_bytes()[..count]);
    }
}
