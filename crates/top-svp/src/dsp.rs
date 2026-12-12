// SPDX-License-Identifier: MPL-2.0
use top_bus::CycleKind;
use top_time::Time;

use crate::board::{admit, low};
use crate::state::Phase;
use crate::{ConditionZero, Event, Request, Resource, Scalars, Svp, word};

const L: u16 = 0x1000;
const Z: u16 = 0x2000;
const OV: u16 = 0x4000;
const N: u16 = 0x8000;
const OP: u16 = 0x0100;
pub(crate) const IE: u16 = 0x0080;

// tablegen: selector
#[derive(Clone, Copy)]
enum Alu {
    Sub,
    Cmp,
    Add,
    And,
    Or,
    Xor,
}

// tablegen: selector
#[derive(Clone, Copy)]
enum Mac {
    Sub,
    Add,
    Clear,
}

// tablegen: selector
#[derive(Clone, Copy)]
enum Modify {
    Asr,
    Shl,
    Neg,
    Abs,
}

// tablegen: data
#[derive(Clone, Copy)]
enum Operand {
    Reg(u8),
    Pointer(usize),
    Indirect(u8),
    Ram(usize),
    Extension,
    Program(u8),
    AtAh,
    Imm(u8),
}

// tablegen: data
#[derive(Clone, Copy)]
enum Destination {
    Reg(u8),
    Pointer(usize),
    Indirect(u8),
    Ram(usize),
}

// tablegen: selector
#[derive(Clone, Copy)]
enum Op {
    Load(Operand, Destination),
    LoadProduct,
    Alu(Alu, Operand),
    Mac(Mac),
    Branch { call: bool },
    Modify(Modify),
    Flags { mask: u16, set: bool },
    Unresolved,
}

impl Op {
    #[allow(clippy::verbose_bit_mask)] // Fixed instruction fields follow the encoding table.
    fn decode(opcode: u16) -> Self {
        let [hi, lo] = opcode.to_be_bytes();
        let bank = usize::from(hi & 1);
        let pointer = usize::from(lo & 3) + bank * 4;
        let indirect = (lo & 15) | ((hi & 1) << 4);
        let reg = lo >> 4;
        let ram = bank * 256 + usize::from(lo);
        match hi {
            0 if lo == 0x37 => Self::LoadProduct,
            0 => Self::Load(Operand::Reg(lo & 15), Destination::Reg(reg)),
            2..=3 => Self::Load(Operand::Indirect(indirect), Destination::Reg(reg)),
            4..=5 => Self::Load(Operand::Reg(reg), Destination::Indirect(indirect)),
            6..=7 => Self::Load(Operand::Ram(ram), Destination::Reg(3)),
            8 if lo & 15 == 0 => Self::Load(Operand::Extension, Destination::Reg(reg)),
            0x0a..=0x0b if valid_double(indirect) => {
                Self::Load(Operand::Program(indirect), Destination::Reg(reg))
            }
            0x0c..=0x0d if reg == 0 => {
                Self::Load(Operand::Extension, Destination::Indirect(indirect))
            }
            0x0e..=0x0f => Self::Load(Operand::Reg(3), Destination::Ram(ram)),
            0x12..=0x13 if lo & 0xc == 0 => {
                Self::Load(Operand::Pointer(pointer), Destination::Reg(reg))
            }
            0x14..=0x15 if lo & 0xc == 0 => {
                Self::Load(Operand::Reg(reg), Destination::Pointer(pointer))
            }
            0x18..=0x1f => Self::Load(Operand::Imm(lo), Destination::Pointer(usize::from(hi & 7))),
            0x37 => Self::Mac(Mac::Sub),
            0x48..=0x49 if lo & 15 == 0 => Self::Branch { call: true },
            0x4a if lo & 15 == 0 => Self::Load(Operand::AtAh, Destination::Reg(reg)),
            0x4c..=0x4d if lo & 15 == 0 => Self::Branch { call: false },
            0x90..=0x91 => match lo & 15 {
                2 => Self::Modify(Modify::Asr),
                3 => Self::Modify(Modify::Shl),
                6 => Self::Modify(Modify::Neg),
                7 => Self::Modify(Modify::Abs),
                _ => Self::Unresolved,
            },
            0x94 => {
                let mask = match lo {
                    2 | 3 => L,
                    4 | 5 => IE,
                    8 | 9 => OP,
                    14 | 15 => L | IE | OP,
                    _ => return Self::Unresolved,
                };
                Self::Flags {
                    mask,
                    set: lo & 1 != 0,
                }
            }
            0x97 => Self::Mac(Mac::Add),
            0xb7 => Self::Mac(Mac::Clear),
            _ => {
                let alu = match hi & 0xe0 {
                    0x20 => Alu::Sub,
                    0x60 => Alu::Cmp,
                    0x80 => Alu::Add,
                    0xa0 => Alu::And,
                    0xc0 => Alu::Or,
                    0xe0 => Alu::Xor,
                    _ => return Self::Unresolved,
                };
                let operand = match hi & 0x1f {
                    0 if reg == 0 => Operand::Reg(lo),
                    2..=3 if reg == 0 => Operand::Indirect(indirect),
                    6..=7 => Operand::Ram(ram),
                    8 if lo == 0 => Operand::Extension,
                    0x0a..=0x0b if reg == 0 && valid_double(indirect) => Operand::Program(indirect),
                    0x12..=0x13 if lo & 0xfc == 0 => Operand::Pointer(pointer),
                    0x18 => Operand::Imm(lo),
                    _ => return Self::Unresolved,
                };
                Self::Alu(alu, operand)
            }
        }
    }

    const fn form(self) -> Operand {
        match self {
            Self::Load(source, _) | Self::Alu(_, source) => source,
            Self::Branch { .. } => Operand::Extension,
            Self::LoadProduct
            | Self::Mac(_)
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => Operand::Imm(0),
        }
    }

    fn uses_short(self, opcode: u16) -> bool {
        let [_, lo] = opcode.to_be_bytes();
        let short = |p| p & 3 == 3;
        match self {
            Self::Load(Operand::Indirect(p) | Operand::Program(p), _)
            | Self::Load(_, Destination::Indirect(p))
            | Self::Alu(_, Operand::Indirect(p) | Operand::Program(p)) => short(p),
            Self::Mac(_) => short(lo) || short(lo >> 4),
            Self::Load(_, _)
            | Self::Alu(_, _)
            | Self::LoadProduct
            | Self::Branch { .. }
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => false,
        }
    }

    const fn slots(self) -> u8 {
        let read = match self.form() {
            Operand::Extension => 2,
            Operand::Program(_) | Operand::AtAh => 3,
            _ => 1,
        };
        match self {
            Self::Load(_, Destination::Reg(6)) => read + 1,
            Self::Load(_, _)
            | Self::Alu(_, _)
            | Self::Branch { .. }
            | Self::Mac(_)
            | Self::LoadProduct
            | Self::Modify(_)
            | Self::Flags { .. }
            | Self::Unresolved => read,
        }
    }
}

const fn valid_double(encoded: u8) -> bool {
    encoded & 3 == 3 || encoded & 0xc == 0
}

const fn high(value: u32) -> u16 {
    (value >> 16) as u16
}
const fn wide(value: u16) -> u32 {
    (value as u32) << 16
}
const fn byte(value: u16) -> u8 {
    value.to_le_bytes()[0]
}
const fn signed(value: u32) -> i32 {
    i32::from_ne_bytes(value.to_ne_bytes())
}
const fn bits(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

enum Blocked {
    Bus(Request),
    MissingIrom { address: u16, kind: CycleKind },
}

impl From<Request> for Blocked {
    fn from(request: Request) -> Self {
        Self::Bus(request)
    }
}

fn fetch_clocks(address: u16, cartridge_boot: bool) -> u8 {
    if address < 0x0400 || (address >= 0xfc00 && !cartridge_boot) {
        1
    } else {
        5
    }
}

impl Svp<'_> {
    /// Service the next DSP edge only if it is before the exclusive MD tick
    /// bound. The grant function arbitrates a physical ROM/DRAM effect on
    /// that edge. On denial the phase retries at the next DSP edge with no
    /// repeated effects. The caller orders same-edge host beats and inputs.
    pub fn clock(&mut self, before: u64, grant: impl FnMut(Request) -> bool) -> Event {
        self.clock_with_irom_overlay(before, false, grant)
    }

    /// The cartridge can answer missing IROM reads only when the caller
    /// allows HACK-0010's external overlay at this edge.
    pub fn clock_with_irom_overlay(
        &mut self,
        before: u64,
        overlay: bool,
        mut grant: impl FnMut(Request) -> bool,
    ) -> Event {
        if self.s.next >= before {
            return Event::Outside;
        }
        let at = self.next_edge();
        self.s.next = self.config.clock_multiplier.after(self.s.next);
        if self.s.halted {
            return Event::Halted;
        }
        match self.clock_edge(at, overlay, &mut grant) {
            Ok(event) => event,
            Err(Blocked::Bus(request)) => Event::Waiting(request),
            Err(Blocked::MissingIrom { address, kind }) => {
                self.s.next = at.edge;
                Event::MissingIrom { address, kind }
            }
        }
    }

    fn clock_edge(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<Event, Blocked> {
        if self.s.pipe.left > 1 {
            self.s.pipe.left -= 1;
            return Ok(Event::Running);
        }
        match self.s.pipe.phase {
            Phase::Reset => {
                self.s.pc = if self.using_cartridge_boot() {
                    0x0400
                } else {
                    self.program(0xfffc, CycleKind::Read, at, overlay, grant)?
                };
                self.boundary();
                Ok(Event::Reset)
            }
            Phase::Boundary => {
                if let Some(event) = self.take_interrupt(at, overlay, grant)? {
                    return Ok(event);
                }
                // This is the first clock of the fetch. The remaining clocks
                // count from the next edge, including any later grant wait.
                let clocks = fetch_clocks(self.s.pc, self.config.cartridge_boot);
                if clocks > 1 {
                    self.arm(Phase::Opcode, clocks - 1);
                    return Ok(Event::Running);
                }
                self.arm(Phase::Opcode, 1);
                self.opcode(at, overlay, grant)
            }
            Phase::Opcode => self.opcode(at, overlay, grant),
            Phase::Extension => {
                self.s.pipe.operand = self.fetch_pc(at, overlay, grant)?;
                self.arm(Phase::Execute, 1);
                self.execute(Op::decode(self.s.pipe.opcode), at, grant)
                    .map_err(Blocked::from)
            }
            Phase::Speculate => {
                self.program(self.s.pc, CycleKind::Fetch, at, overlay, grant)?;
                let address = match Op::decode(self.s.pipe.opcode).form() {
                    Operand::Program(pointer) => {
                        let index = self.indirect(pointer, false);
                        let address = self.data_word(index);
                        self.put_data(index, address.wrapping_add(1));
                        address
                    }
                    _ => high(self.s.a),
                };
                self.s.pipe.program_address = address;
                self.arm(
                    Phase::ProgramData,
                    fetch_clocks(address, self.config.cartridge_boot),
                );
                Ok(Event::Running)
            }
            Phase::ProgramData => {
                self.s.pipe.operand = self.program(
                    self.s.pipe.program_address,
                    CycleKind::Read,
                    at,
                    overlay,
                    grant,
                )?;
                self.arm(Phase::Execute, 1);
                self.execute(Op::decode(self.s.pipe.opcode), at, grant)
                    .map_err(Blocked::from)
            }
            Phase::Execute => self
                .execute(Op::decode(self.s.pipe.opcode), at, grant)
                .map_err(Blocked::from),
            Phase::Write => self
                .complete_load(Op::decode(self.s.pipe.opcode), at, grant)
                .map_err(Blocked::from),
            Phase::Delay => Ok(self.retire(Op::decode(self.s.pipe.opcode))),
        }
    }

    /// Opcode fetch, decode and, for one-slot forms, execution.
    fn opcode(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<Event, Blocked> {
        let opcode = self.fetch_pc(at, overlay, grant)?;
        self.s.pipe.opcode = opcode;
        let op = Op::decode(opcode);
        if self.s.st & 0x18 != 0 && !self.config.ignore_rb && op.uses_short(opcode) {
            return Ok(self.unresolved());
        }
        match op.form() {
            Operand::Extension => self.arm(
                Phase::Extension,
                fetch_clocks(self.s.pc, self.config.cartridge_boot),
            ),
            Operand::Program(_) | Operand::AtAh => {
                self.arm(
                    Phase::Speculate,
                    fetch_clocks(self.s.pc, self.config.cartridge_boot),
                );
            }
            _ => {
                self.arm(Phase::Execute, 1);
                return self.execute(op, at, grant).map_err(Blocked::from);
            }
        }
        Ok(Event::Running)
    }

    fn arm(&mut self, phase: Phase, clocks: u8) {
        self.s.pipe.phase = phase;
        self.s.pipe.left = clocks;
    }

    fn boundary(&mut self) {
        self.s.pipe = crate::Pipeline::at(Phase::Boundary);
    }

    fn take_interrupt(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<Option<Event>, Blocked> {
        let pending = self.s.pending & 7;
        if self.s.st & IE == 0 || pending == 0 {
            return Ok(None);
        }
        // U-0196 hypothesis: lowest numbered pending line first.
        let line = pending.trailing_zeros().to_le_bytes()[0];
        let target = self.program(
            0xfffd + u16::from(line),
            CycleKind::Read,
            at,
            overlay,
            grant,
        )?;
        self.s.pending &= !(1 << line);
        self.s.st &= !IE;
        self.push(self.s.pc);
        self.s.pc = target;
        Ok(Some(Event::Interrupt(line)))
    }

    fn fetch_pc(
        &mut self,
        at: Time,
        overlay: bool,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<u16, Blocked> {
        let value = self.program(self.s.pc, CycleKind::Fetch, at, overlay, grant)?;
        self.s.pc = self.s.pc.wrapping_add(1);
        Ok(value)
    }

    fn program(
        &self,
        addr: u16,
        kind: CycleKind,
        at: Time,
        overlay: bool,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<u16, Blocked> {
        let address = usize::from(addr);
        if addr < 0x0400 {
            return Ok(word(self.iram.bytes(), address));
        }
        if addr >= 0xfc00 {
            if let Some(irom) = self.irom.as_deref() {
                return Ok(word(irom, address - 0xfc00));
            }
            if !overlay {
                return Err(Blocked::MissingIrom {
                    address: addr,
                    kind,
                });
            }
        }
        admit(
            grant,
            Request {
                resource: if addr < 0xfc00 {
                    Resource::Rom
                } else {
                    Resource::RomOverlay
                },
                kind,
                word: u32::from(addr),
                data: 0,
                at,
            },
        )?;
        Ok(word(&self.rom, address))
    }

    fn execute(
        &mut self,
        op: Op,
        at: Time,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<Event, Request> {
        match op {
            Op::Load(source, destination) => {
                let blind = matches!(destination, Destination::Reg(0));
                self.s.pipe.operand = self.read_operand(source, blind, at, grant)?;
                self.arm(Phase::Write, 1);
                return self.complete_load(op, at, grant);
            }
            Op::LoadProduct => self.s.a = self.product(),
            Op::Alu(alu, source) => {
                let rhs = match source {
                    Operand::Reg(3) => self.s.a,
                    Operand::Reg(7) => self.product(),
                    _ => wide(self.read_operand(source, false, at, grant)?),
                };
                self.alu(alu, rhs);
            }
            Op::Mac(mac) => self.mac(mac),
            Op::Branch { call } => {
                if let Some(taken) = self.condition() {
                    if taken {
                        if call {
                            self.push(self.s.pc);
                        }
                        self.s.pc = self.s.pipe.operand;
                    }
                } else {
                    return Ok(self.unresolved());
                }
            }
            Op::Modify(modify) => match self.condition() {
                Some(true) => self.modify(modify),
                Some(false) => {}
                None => return Ok(self.unresolved()),
            },
            Op::Flags { mask, set } => {
                if set {
                    self.s.st |= mask;
                } else {
                    self.s.st &= !mask;
                }
            }
            Op::Unresolved => return Ok(self.unresolved()),
        }
        Ok(self.retire(op))
    }

    fn complete_load(
        &mut self,
        op: Op,
        at: Time,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<Event, Request> {
        let (source, destination) = match op {
            Op::Load(source, destination) => (source, destination),
            Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return Ok(self.unresolved()),
        };
        let value = self.s.pipe.operand;
        match destination {
            Destination::Reg(reg) => {
                self.write_reg(reg, matches!(source, Operand::Reg(0)), value, at, grant)?;
            }
            Destination::Pointer(index) => self.put_pointer(index, value),
            Destination::Indirect(pointer) => {
                let index = self.indirect(pointer, true);
                self.put_data(index, value);
            }
            Destination::Ram(index) => self.put_data(index, value),
        }
        if matches!(destination, Destination::Reg(6)) {
            self.arm(Phase::Delay, 1);
            return Ok(Event::Running);
        }
        Ok(self.retire(op))
    }

    fn retire(&mut self, op: Op) -> Event {
        let opcode = self.s.pipe.opcode;
        self.boundary();
        Event::Instruction {
            opcode,
            slots: op.slots(),
        }
    }

    fn unresolved(&mut self) -> Event {
        let opcode = self.s.pipe.opcode;
        self.boundary();
        Event::Unresolved(opcode)
    }

    fn read_operand(
        &mut self,
        source: Operand,
        blind: bool,
        at: Time,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<u16, Request> {
        Ok(match source {
            Operand::Reg(reg) => self.read_reg(reg, blind, at, grant)?,
            Operand::Pointer(index) => self.pointer(index),
            Operand::Indirect(pointer) => {
                let index = self.indirect(pointer, false);
                self.data_word(index)
            }
            Operand::Ram(index) => self.data_word(index),
            Operand::Extension | Operand::Program(_) | Operand::AtAh => self.s.pipe.operand,
            Operand::Imm(value) => u16::from(value),
        })
    }

    fn read_reg(
        &mut self,
        reg: u8,
        blind: bool,
        at: Time,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<u16, Request> {
        Ok(match reg {
            1 => self.s.x,
            2 => self.s.y,
            3 => high(self.s.a),
            4 => (self.s.st & !IE) | (u16::from(self.s.inputs) << 10),
            5 => self.pop(),
            6 => self.s.pc,
            7 => high(self.product()),
            8..=15 => return self.ext_read(usize::from(reg - 8), blind, at, grant),
            _ => 0xffff,
        })
    }

    fn write_reg(
        &mut self,
        reg: u8,
        blind: bool,
        value: u16,
        at: Time,
        grant: &mut impl FnMut(Request) -> bool,
    ) -> Result<(), Request> {
        match reg {
            1 => self.s.x = value,
            2 => self.s.y = value,
            3 => self.s.a = wide(value) | u32::from(low(self.s.a)),
            4 => self.s.st = value & !0x0c00,
            5 => self.push(value),
            6 => self.s.pc = value,
            8..=15 => self.ext_write(usize::from(reg - 8), blind, value, at, grant)?,
            _ => {}
        }
        Ok(())
    }

    fn push(&mut self, value: u16) {
        let index = self.s.depth % 6;
        self.s.stack[usize::from(index)] = value;
        self.s.depth = index + 1;
    }

    fn pop(&mut self) -> u16 {
        let index = (self.s.depth % 6 + 5) % 6;
        self.s.depth = index;
        self.s.stack[usize::from(index)]
    }

    fn product(&self) -> u32 {
        let widen = |v: u16| i32::from(i16::from_ne_bytes(v.to_ne_bytes()));
        let product = bits(widen(self.s.x) * widen(self.s.y));
        if self.s.st & 0x0200 == 0 {
            product << 1
        } else {
            product
        }
    }

    fn data_word(&self, index: usize) -> u16 {
        word(self.data.bytes(), index)
    }

    fn put_data(&mut self, index: usize, value: u16) {
        let _ = self.data.set16w(index, value);
    }

    fn pointer(&self, index: usize) -> u16 {
        if index & 3 == 3 && !self.config.direct_short_storage {
            0
        } else {
            u16::from(self.s.pointers[index])
        }
    }

    fn put_pointer(&mut self, index: usize, value: u16) {
        if index & 3 != 3 || self.config.direct_short_storage {
            self.s.pointers[index] = byte(value);
        }
    }

    fn indirect(&mut self, encoded: u8, store: bool) -> usize {
        let pointer = usize::from((encoded & 3) | ((encoded & 16) >> 2));
        let modifier = (encoded >> 2) & 3;
        let bank = (pointer & 4) * 64;
        if pointer & 3 == 3 {
            return bank + usize::from(modifier);
        }
        let offset = self.s.pointers[pointer];
        let rpl = self.s.st & 7;
        let mask = if rpl == 0 || modifier == 1 || (store && !self.config.store_rpl) {
            0xff
        } else {
            (1 << rpl) - 1
        };
        let advanced = match modifier {
            0 => offset,
            2 => offset.wrapping_sub(1),
            _ => offset.wrapping_add(1),
        };
        self.s.pointers[pointer] = (offset & !mask) | (advanced & mask);
        bank + usize::from(offset)
    }

    fn condition(&self) -> Option<bool> {
        let [hi, lo] = self.s.pipe.opcode.to_be_bytes();
        let expected = hi & 1 != 0;
        let selected = match lo >> 4 {
            0 => {
                return if expected {
                    match self.config.condition_zero {
                        ConditionZero::Never => Some(false),
                        ConditionZero::Always => Some(true),
                        ConditionZero::Unresolved => None,
                    }
                } else {
                    Some(true)
                };
            }
            1 => return Some(false),
            2 => self.s.inputs & 1 != 0,
            3 => self.s.inputs & 2 != 0,
            4 => self.s.st & L != 0,
            5 => self.s.st & Z != 0,
            6 => self.s.st & OV != 0,
            7 => self.s.st & N != 0,
            _ => return None,
        };
        Some(selected == expected)
    }

    fn nz(&mut self, result: u32) {
        self.s.st = (self.s.st & !(N | Z)) | (high(result) & N) | if result == 0 { Z } else { 0 };
    }

    fn alu(&mut self, alu: Alu, rhs: u32) {
        let a = self.s.a;
        let result = match alu {
            Alu::Add => {
                let (result, carry) = a.overflowing_add(rhs);
                let (_, overflow) = signed(a).overflowing_add(signed(rhs));
                self.arithmetic_flags(carry, overflow);
                self.protect(a, result, overflow)
            }
            Alu::Sub | Alu::Cmp => {
                let (result, borrow) = a.overflowing_sub(rhs);
                let (_, overflow) = signed(a).overflowing_sub(signed(rhs));
                self.arithmetic_flags(borrow, overflow);
                match alu {
                    Alu::Sub => self.protect(a, result, overflow),
                    Alu::Cmp | Alu::Add | Alu::And | Alu::Or | Alu::Xor => result,
                }
            }
            Alu::And => a & rhs,
            Alu::Or => a | rhs,
            Alu::Xor => a ^ rhs,
        };
        self.nz(result);
        match alu {
            Alu::Cmp => {}
            Alu::Sub | Alu::Add | Alu::And | Alu::Or | Alu::Xor => self.s.a = result,
        }
    }

    fn protect(&self, original: u32, result: u32, overflow: bool) -> u32 {
        if !overflow || self.s.st & OP == 0 {
            result
        } else if self.config.suppress_overflow {
            original
        } else if signed(original) < 0 {
            0x8000_0000
        } else {
            0x7fff_ffff
        }
    }

    fn arithmetic_flags(&mut self, carry: bool, overflow: bool) {
        self.s.st &= !(L | OV);
        if carry {
            self.s.st |= L;
        }
        if overflow {
            self.s.st |= OV;
        }
    }

    fn modify(&mut self, modify: Modify) {
        self.s.a = match modify {
            Modify::Asr => bits(signed(self.s.a) >> 1),
            Modify::Shl => self.s.a << 1,
            Modify::Neg => self.s.a.wrapping_neg(),
            Modify::Abs => signed(self.s.a).unsigned_abs(),
        };
        self.nz(self.s.a);
    }

    fn mac(&mut self, mac: Mac) {
        let old = self.product();
        self.s.a = match mac {
            Mac::Add => self.s.a.wrapping_add(old),
            Mac::Sub => self.s.a.wrapping_sub(old),
            Mac::Clear => 0,
        };
        self.s.st &= !(L | OV);
        self.nz(self.s.a);
        let [_, lo] = self.s.pipe.opcode.to_be_bytes();
        let x = self.indirect(lo & 15, false);
        let y = self.indirect((lo >> 4) | 16, false);
        self.s.x = self.data_word(x);
        self.s.y = self.data_word(y);
    }
}

pub(crate) fn valid_pipeline(s: &Scalars, cartridge_boot: bool) -> bool {
    let op = Op::decode(s.pipe.opcode);
    let max = match s.pipe.phase {
        Phase::Reset | Phase::Boundary | Phase::Execute => 1,
        Phase::Opcode => fetch_clocks(s.pc, cartridge_boot),
        Phase::Extension => {
            if !matches!(op.form(), Operand::Extension) {
                return false;
            }
            fetch_clocks(s.pc, cartridge_boot)
        }
        Phase::Speculate => {
            if !matches!(op.form(), Operand::Program(_) | Operand::AtAh) {
                return false;
            }
            fetch_clocks(s.pc, cartridge_boot)
        }
        Phase::ProgramData => {
            if !matches!(op.form(), Operand::Program(_) | Operand::AtAh) {
                return false;
            }
            fetch_clocks(s.pipe.program_address, cartridge_boot)
        }
        Phase::Write => match op {
            Op::Load(_, _) => 1,
            Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return false,
        },
        Phase::Delay => match op {
            Op::Load(_, Destination::Reg(6)) => 1,
            Op::Load(_, _)
            | Op::LoadProduct
            | Op::Alu(_, _)
            | Op::Mac(_)
            | Op::Branch { .. }
            | Op::Modify(_)
            | Op::Flags { .. }
            | Op::Unresolved => return false,
        },
    };
    (1..=max).contains(&s.pipe.left)
}
