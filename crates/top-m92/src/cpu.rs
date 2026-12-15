// SPDX-License-Identifier: MPL-2.0
//! NEC V33 native-mode interpreter.
//!
//! # Used in
//! Irem M92 main processor.
//!
//! # Overview
//! One call completes an instruction or one interruptible string iteration.
//! Instruction costs are scheduling estimates, not measured bus timings.
//!
//! # Register / port map
//! GPR encodings 0..7 are AX CX DX BX SP BP SI DI. Byte codes 4..7
//! address the high halves of the first four words. ES CS SS DS select
//! segments. The board owns the memory and I/O address decoders.
//!
//! # Behaviour and quirks
//! 1. Reset fetches from FFFF:0000. Native addressing wraps at 20 bits \[1].
//! 2. A segment override replaces the source segment for string operations.
//!    The destination remains ES:DI. REP can resume from its first prefix \[1].
//! 3. Software faults save the faulting address, and native interrupt entry
//!    pushes FLAGS, CS, IP. A masked INT can still wake HALT \[1].
//!
//! # Known unknowns
//! Bus wait states, prefetch, undefined flags and instruction timing have
//! not been verified on silicon. Extended addressing is not implemented.
//!
//! # References
//! 1. [V33 contract](../../../docs/specs/m92-v33.md), NEC `μPD70136`
//!    datasheet, pp. 3E-7, 3E-28–3E-42, official.

use alloc::{format, string::String};

mod alu;
mod execute;
mod extended;
mod strings;
#[cfg(test)]
mod tests;

pub(crate) trait Bus {
    fn read(&mut self, addr: u32) -> u8;
    fn write(&mut self, addr: u32, value: u8);
    fn input(&mut self, port: u16) -> u8;
    fn output(&mut self, port: u16, value: u8);
}

const AX: usize = 0;
const CX: usize = 1;
const DX: usize = 2;
const BX: usize = 3;
const SP: usize = 4;
const BP: usize = 5;
const SI: usize = 6;
const DI: usize = 7;

const ES: usize = 0;
const CS: usize = 1;
const SS: usize = 2;
const DS: usize = 3;

const CF: u16 = 1;
const PF: u16 = 4;
const AF: u16 = 16;
const ZF: u16 = 64;
const SF: u16 = 128;
const TF: u16 = 256;
const IF: u16 = 512;
const DF: u16 = 1024;
const OF: u16 = 2048;
const WRITABLE: u16 = CF | PF | AF | ZF | SF | TF | IF | DF | OF;
const FIXED: u16 = 0xf002;
const ADDRESS_MASK: u32 = 0xf_ffff;

#[derive(Clone, Debug)]
pub(crate) struct Cpu {
    regs: [u16; 8],
    seg: [u16; 4],
    ip: u16,
    flags: u16,
    halted: bool,
    block_irq: bool,
    repeating: bool,
}

#[derive(Clone, Copy)]
enum Operand {
    Reg(usize),
    Mem { addr: u32, offset: u16 },
}

impl Operand {
    fn address(self) -> Result<u32, String> {
        match self {
            Self::Mem { addr, .. } => Ok(addr),
            Self::Reg(_) => Err(String::from("V33 expected memory operand")),
        }
    }

    fn cost(self) -> u32 {
        if matches!(self, Self::Reg(_)) { 0 } else { 3 }
    }
}

#[derive(Default, Clone, Copy)]
struct Prefix {
    segment: Option<usize>,
    repeat: Option<u8>,
    start: u16,
}

fn linear(segment: u16, offset: u16) -> u32 {
    ((u32::from(segment) << 4) + u32::from(offset)) & ADDRESS_MASK
}

fn read(bus: &mut impl Bus, addr: u32, wide: bool) -> u16 {
    let low = bus.read(addr & ADDRESS_MASK);
    let high = if wide {
        bus.read((addr + 1) & ADDRESS_MASK)
    } else {
        0
    };
    u16::from_le_bytes([low, high])
}

fn write(bus: &mut impl Bus, addr: u32, wide: bool, value: u16) {
    let [low, high] = value.to_le_bytes();
    bus.write(addr & ADDRESS_MASK, low);
    if wide {
        bus.write((addr + 1) & ADDRESS_MASK, high);
    }
}

fn input(bus: &mut impl Bus, port: u16, wide: bool) -> u16 {
    let low = bus.input(port);
    let high = if wide {
        bus.input(port.wrapping_add(1))
    } else {
        0
    };
    u16::from_le_bytes([low, high])
}

fn output(bus: &mut impl Bus, port: u16, wide: bool, value: u16) {
    let [low, high] = value.to_le_bytes();
    bus.output(port, low);
    if wide {
        bus.output(port.wrapping_add(1), high);
    }
}

fn signed_byte(value: u8) -> u16 {
    u16::from_le_bytes(i16::from(i8::from_le_bytes([value])).to_le_bytes())
}

impl Cpu {
    pub(crate) const fn new() -> Self {
        Self {
            regs: [0; 8],
            seg: [0, 0xffff, 0, 0],
            ip: 0,
            flags: FIXED,
            halted: false,
            block_irq: false,
            repeating: false,
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self {
            regs: self.regs,
            ..Self::new()
        };
    }

    fn fetch(&mut self, bus: &mut impl Bus) -> u8 {
        let value = bus.read(linear(self.seg[CS], self.ip));
        self.ip = self.ip.wrapping_add(1);
        value
    }

    fn immediate(&mut self, bus: &mut impl Bus, wide: bool) -> u16 {
        let low = self.fetch(bus);
        let high = if wide { self.fetch(bus) } else { 0 };
        u16::from_le_bytes([low, high])
    }

    fn word(&mut self, bus: &mut impl Bus) -> u16 {
        self.immediate(bus, true)
    }

    fn reg(&self, n: usize, wide: bool) -> u16 {
        if wide {
            self.regs[n]
        } else {
            u16::from(self.regs[n & 3].to_le_bytes()[n >> 2])
        }
    }

    fn set_reg(&mut self, n: usize, wide: bool, value: u16) {
        if wide {
            self.regs[n] = value;
        } else {
            let mut bytes = self.regs[n & 3].to_le_bytes();
            bytes[n >> 2] = value.to_le_bytes()[0];
            self.regs[n & 3] = u16::from_le_bytes(bytes);
        }
    }

    fn load(&self, bus: &mut impl Bus, operand: Operand, wide: bool) -> u16 {
        match operand {
            Operand::Reg(n) => self.reg(n, wide),
            Operand::Mem { addr, .. } => read(bus, addr, wide),
        }
    }

    fn store(&mut self, bus: &mut impl Bus, operand: Operand, wide: bool, value: u16) {
        match operand {
            Operand::Reg(n) => self.set_reg(n, wide, value),
            Operand::Mem { addr, .. } => write(bus, addr, wide, value),
        }
    }

    /// The reg field also serves as a group selector.
    fn modrm(&mut self, bus: &mut impl Bus, p: Prefix) -> (Operand, usize) {
        let byte = self.fetch(bus);
        let mode = byte >> 6;
        let rm = usize::from(byte & 7);
        let reg = usize::from((byte >> 3) & 7);
        if mode == 3 {
            return (Operand::Reg(rm), reg);
        }
        let r = &self.regs;
        let (base, segment) = match rm {
            0 => (r[BX].wrapping_add(r[SI]), DS),
            1 => (r[BX].wrapping_add(r[DI]), DS),
            2 => (r[BP].wrapping_add(r[SI]), SS),
            3 => (r[BP].wrapping_add(r[DI]), SS),
            4 => (r[SI], DS),
            5 => (r[DI], DS),
            6 if mode == 0 => (self.word(bus), DS),
            6 => (r[BP], SS),
            _ => (r[BX], DS),
        };
        let displacement = match mode {
            1 => signed_byte(self.fetch(bus)),
            2 => self.word(bus),
            _ => 0,
        };
        let offset = base.wrapping_add(displacement);
        let addr = linear(self.seg[p.segment.unwrap_or(segment)], offset);
        (Operand::Mem { addr, offset }, reg)
    }

    fn push(&mut self, bus: &mut impl Bus, value: u16) {
        self.regs[SP] = self.regs[SP].wrapping_sub(2);
        write(bus, linear(self.seg[SS], self.regs[SP]), true, value);
    }

    fn pop(&mut self, bus: &mut impl Bus) -> u16 {
        let value = read(bus, linear(self.seg[SS], self.regs[SP]), true);
        self.regs[SP] = self.regs[SP].wrapping_add(2);
        value
    }

    fn trap(&mut self, bus: &mut impl Bus, vector: u8) {
        self.halted = false;
        self.repeating = false;
        self.push(bus, self.flags);
        self.flags &= !(IF | TF);
        self.push(bus, self.seg[CS]);
        self.push(bus, self.ip);
        let pointer = u32::from(vector) * 4;
        self.ip = read(bus, pointer, true);
        self.seg[CS] = read(bus, pointer + 2, true);
    }

    pub(crate) fn pc(&self) -> u32 {
        linear(self.seg[CS], self.ip)
    }

    pub(crate) fn interrupt(&mut self, bus: &mut impl Bus, vector: u8) -> bool {
        self.halted = false;
        if self.flags & IF == 0 || self.block_irq {
            return false;
        }
        self.trap(bus, vector);
        true
    }

    pub(crate) fn step(&mut self, bus: &mut impl Bus) -> Result<u32, String> {
        if self.halted {
            return Ok(2);
        }
        self.block_irq = false;
        let mut p = Prefix {
            start: self.ip,
            ..Prefix::default()
        };
        let continuing = core::mem::take(&mut self.repeating);
        let trace = self.flags & TF != 0;
        let start_cs = self.seg[CS];
        for extra in 0..16 {
            let op = self.fetch(bus);
            match op {
                0x26 | 0x2e | 0x36 | 0x3e => p.segment = Some(usize::from((op >> 3) & 3)),
                0x64 | 0x65 | 0xf2 | 0xf3 => p.repeat = Some(op),
                0xf0 => {} // LOCK does not change order on this single-master bus.
                _ => {
                    let cycles = self.execute(bus, p, op).map_err(|why| {
                        format!("V33 {start_cs:04x}:{:04x} opcode {op:02x}: {why}", p.start)
                    })?;
                    let segment_load = matches!(op, 0x07 | 0x17 | 0x1f | 0x8e);
                    if trace && self.flags & TF != 0 && !segment_load {
                        self.trap(bus, 1);
                    }
                    // A suspended REP resumes at its original prefixes.
                    // Within one uninterrupted REP charge setup only once.
                    let setup = if continuing {
                        0
                    } else if p.repeat.is_some() {
                        extra + 2
                    } else {
                        extra
                    };
                    return Ok(cycles + setup);
                }
            }
        }
        Err(format!(
            "V33 prefix sequence too long at {start_cs:04x}:{:04x}",
            p.start
        ))
    }
}
