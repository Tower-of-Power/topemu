// SPDX-License-Identifier: MPL-2.0
//! Instruction execution.
//!
//! One call of [`Cpu::step`] runs one instruction, one element of a repeated
//! string instruction, or one interrupt entry. Clock counts are the totals of
//! \[4] plus the penalties measured by \[7]. Counts that \[4] does not list are
//! named constants or carry a comment that points at U-4360.

use top_state::Pod;

use crate::{
    alu,
    bus::Bus,
    regs::{AF, CF, DF, IF, OF, PF, Registers, SF, Seg, TF, ZF, gpr},
};

/// Vector of the non-maskable interrupt \[3].
pub const NMI_VECTOR: u8 = 2;

/// Clocks charged for entering an interrupt that was not started by an `INT`
/// instruction. \[4] leaves the figure open; this is the count of `INT n`,
/// used as a stand-in (U-4360).
pub const INTERRUPT_ENTRY_CLOCKS: u32 = 10;

/// Clocks charged for a segment, `LOCK` or repeat prefix. \[4] says "0 or 1"
/// without the rule (U-4374).
pub const PREFIX_CLOCKS: u32 = 0;

/// Clocks charged for opcodes with no documented count: the undefined
/// opcodes, the coprocessor escapes and `SALC` (U-4360, U-4361).
pub const UNLISTED_CLOCKS: u32 = 1;

/// Shift counts are taken modulo 32, the 80186 rule. `inferred` from the
/// statement of \[1] that the core follows the 80186.
pub const SHIFT_COUNT_MASK: u8 = 0x1f;

/// The system chips whose processors differ in undefined results \[6].
/// SPHINX2 behaves as SPHINX in every case \[6] reports.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Chip {
    #[default]
    Aswan = 0,
    Sphinx = 1,
}

/// What a step did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// An instruction, or one element of a repeated string instruction.
    Executed,
    /// The processor is halted and no interrupt was taken.
    Halted,
    /// An interrupt entry through this vector: external, NMI, single step or
    /// an exception. `INT` instructions report [`Event::Executed`].
    Interrupt(u8),
}

/// Result of [`Cpu::step`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    /// Processor clocks consumed, wait states included.
    pub clocks: u32,
    pub event: Event,
}

/// Processor state. Everything here is architectural or a latch that
/// survives an instruction boundary, so a snapshot can be taken between any
/// two steps.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Cpu {
    #[id(1)]
    pub regs: Registers,
    #[id(2)]
    pub chip: Chip,
    /// Set by `HLT`, cleared by an accepted interrupt or by reset.
    #[id(3)]
    pub halted: bool,
    /// The previous instruction delays interrupt recognition by one
    /// instruction \[3].
    #[id(4)]
    pub defer: bool,
    /// Latched non-maskable interrupt request.
    #[id(5)]
    pub nmi: bool,
}

impl Cpu {
    #[must_use]
    pub const fn new(chip: Chip) -> Self {
        Self {
            regs: Registers::RESET,
            chip,
            halted: false,
            defer: false,
            nmi: false,
        }
    }

    pub const fn reset(&mut self) {
        *self = Self::new(self.chip);
    }

    /// Latch a non-maskable interrupt request (edge).
    pub const fn request_nmi(&mut self) {
        self.nmi = true;
    }

    /// Run one step. `irq` is the level of the maskable interrupt input at
    /// this instruction boundary.
    pub fn step<B: Bus>(&mut self, bus: &mut B, irq: bool) -> Step {
        let deferred = self.defer;
        self.defer = false;
        let mut run = Run {
            cpu: self,
            bus,
            clocks: 0,
            seg: None,
            rep: Rep::None,
            defer: false,
        };
        let mut event = Event::Executed;
        let mut entered = false;
        if !deferred {
            if run.cpu.nmi {
                run.cpu.nmi = false;
                run.enter(NMI_VECTOR);
                event = Event::Interrupt(NMI_VECTOR);
                entered = true;
            } else if irq && run.cpu.regs.flag(IF) {
                let vector = run.bus.interrupt_acknowledge();
                run.enter(vector);
                event = Event::Interrupt(vector);
                entered = true;
            }
        }
        if entered {
            run.cpu.halted = false;
            run.clocks += INTERRUPT_ENTRY_CLOCKS;
        } else if run.cpu.halted {
            return Step {
                clocks: 1,
                event: Event::Halted,
            };
        } else {
            let trap = run.cpu.regs.flag(TF);
            let start = run.cpu.regs.ip;
            // A stream made only of prefixes never ends here, as on the chip.
            let opcode = loop {
                let byte = run.fetch8();
                match byte {
                    0x26 | 0x2e | 0x36 | 0x3e => run.seg = Some(Seg::from_bits(byte >> 3)),
                    0xf0 => {}
                    0xf2 => run.rep = Rep::NotEqual,
                    0xf3 => run.rep = Rep::Equal,
                    _ => break byte,
                }
                run.clocks += PREFIX_CLOCKS;
            };
            if let Some(vector) = run.execute(opcode, start) {
                event = Event::Interrupt(vector);
            } else if trap {
                run.enter(1);
                run.clocks += INTERRUPT_ENTRY_CLOCKS;
                event = Event::Interrupt(1);
            }
        }
        let clocks = run.clocks + run.bus.take_wait();
        let defer = run.defer;
        self.defer = defer;
        Step { clocks, event }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Rep {
    None,
    Equal,
    NotEqual,
}

/// Where a `ModRM` operand lives.
#[derive(Clone, Copy, Debug)]
enum Place {
    Reg(u8),
    Mem(Seg, u16),
}

#[derive(Clone, Copy, Debug)]
struct ModRm {
    reg: u8,
    place: Place,
}

/// Scratch of one step.
struct Run<'a, B: Bus> {
    cpu: &'a mut Cpu,
    bus: &'a mut B,
    clocks: u32,
    seg: Option<Seg>,
    rep: Rep,
    defer: bool,
}

impl<B: Bus> Run<'_, B> {
    fn fetch8(&mut self) -> u8 {
        let ip = self.cpu.regs.ip;
        self.cpu.regs.ip = ip.wrapping_add(1);
        let address = Registers::physical(self.cpu.regs.seg(Seg::Cs), ip);
        self.bus.read(address, self.clocks)
    }

    fn fetch16(&mut self) -> u16 {
        let low = self.fetch8();
        let high = self.fetch8();
        u16::from_le_bytes([low, high])
    }

    /// An 8-bit displacement or immediate, sign-extended.
    fn fetch_signed(&mut self) -> u16 {
        self.fetch8() as i8 as u16
    }

    fn immediate(&mut self, wide: bool) -> u16 {
        if wide {
            self.fetch16()
        } else {
            u16::from(self.fetch8())
        }
    }

    fn read8(&mut self, seg: Seg, offset: u16) -> u8 {
        let address = Registers::physical(self.cpu.regs.seg(seg), offset);
        self.bus.read(address, self.clocks)
    }

    fn write8(&mut self, seg: Seg, offset: u16, value: u8) {
        let address = Registers::physical(self.cpu.regs.seg(seg), offset);
        self.bus.write(address, value, self.clocks);
    }

    /// A word access at an odd offset costs one more clock \[7]. The second
    /// byte wraps inside the segment.
    fn read16(&mut self, seg: Seg, offset: u16) -> u16 {
        self.clocks += u32::from(offset & 1);
        let low = self.read8(seg, offset);
        let high = self.read8(seg, offset.wrapping_add(1));
        u16::from_le_bytes([low, high])
    }

    fn write16(&mut self, seg: Seg, offset: u16, value: u16) {
        self.clocks += u32::from(offset & 1);
        let [low, high] = value.to_le_bytes();
        self.write8(seg, offset, low);
        self.write8(seg, offset.wrapping_add(1), high);
    }

    fn read(&mut self, seg: Seg, offset: u16, wide: bool) -> u16 {
        if wide {
            self.read16(seg, offset)
        } else {
            u16::from(self.read8(seg, offset))
        }
    }

    fn write(&mut self, seg: Seg, offset: u16, value: u16, wide: bool) {
        if wide {
            self.write16(seg, offset, value);
        } else {
            self.write8(seg, offset, value as u8);
        }
    }

    fn port_read(&mut self, port: u16, wide: bool) -> u16 {
        let low = self.bus.port_in(port, self.clocks);
        if wide {
            let high = self.bus.port_in(port.wrapping_add(1), self.clocks);
            u16::from_le_bytes([low, high])
        } else {
            u16::from(low)
        }
    }

    fn port_write(&mut self, port: u16, value: u16, wide: bool) {
        let [low, high] = value.to_le_bytes();
        self.bus.port_out(port, low, self.clocks);
        if wide {
            self.bus.port_out(port.wrapping_add(1), high, self.clocks);
        }
    }

    fn reg(&self, index: u8, wide: bool) -> u16 {
        if wide {
            self.cpu.regs.reg16(index)
        } else {
            u16::from(self.cpu.regs.reg8(index))
        }
    }

    fn set_reg(&mut self, index: u8, value: u16, wide: bool) {
        if wide {
            self.cpu.regs.set_reg16(index, value);
        } else {
            self.cpu.regs.set_reg8(index, value as u8);
        }
    }

    fn get(&mut self, place: Place, wide: bool) -> u16 {
        match place {
            Place::Reg(index) => self.reg(index, wide),
            Place::Mem(seg, offset) => self.read(seg, offset, wide),
        }
    }

    fn set(&mut self, place: Place, value: u16, wide: bool) {
        match place {
            Place::Reg(index) => self.set_reg(index, value, wide),
            Place::Mem(seg, offset) => self.write(seg, offset, value, wide),
        }
    }

    /// Decode a `ModRM` byte and its displacement. An address formed from two
    /// registers costs two more clocks \[7].
    fn modrm(&mut self) -> ModRm {
        let byte = self.fetch8();
        let reg = (byte >> 3) & 7;
        let rm = byte & 7;
        let mode = byte >> 6;
        if mode == 3 {
            return ModRm {
                reg,
                place: Place::Reg(rm),
            };
        }
        let bx = self.cpu.regs.gpr[gpr::BX];
        let bp = self.cpu.regs.gpr[gpr::BP];
        let si = self.cpu.regs.gpr[gpr::SI];
        let di = self.cpu.regs.gpr[gpr::DI];
        let (mut offset, mut seg, pair) = match rm {
            0 => (bx.wrapping_add(si), Seg::Ds, true),
            1 => (bx.wrapping_add(di), Seg::Ds, true),
            2 => (bp.wrapping_add(si), Seg::Ss, true),
            3 => (bp.wrapping_add(di), Seg::Ss, true),
            4 => (si, Seg::Ds, false),
            5 => (di, Seg::Ds, false),
            6 => (bp, Seg::Ss, false),
            _ => (bx, Seg::Ds, false),
        };
        match mode {
            0 => {
                if rm == 6 {
                    offset = self.fetch16();
                    seg = Seg::Ds;
                }
            }
            1 => offset = offset.wrapping_add(self.fetch_signed()),
            _ => offset = offset.wrapping_add(self.fetch16()),
        }
        if pair {
            self.clocks += 2;
        }
        ModRm {
            reg,
            place: Place::Mem(self.seg.unwrap_or(seg), offset),
        }
    }

    fn push(&mut self, value: u16) {
        let sp = self.cpu.regs.gpr[gpr::SP].wrapping_sub(2);
        self.cpu.regs.gpr[gpr::SP] = sp;
        self.write16(Seg::Ss, sp, value);
    }

    fn pop(&mut self) -> u16 {
        let sp = self.cpu.regs.gpr[gpr::SP];
        let value = self.read16(Seg::Ss, sp);
        self.cpu.regs.gpr[gpr::SP] = sp.wrapping_add(2);
        value
    }

    /// A transfer to an odd address costs one more clock \[7].
    fn jump(&mut self, ip: u16) {
        self.clocks += u32::from(ip & 1);
        self.cpu.regs.ip = ip;
    }

    fn jump_far(&mut self, segment: u16, ip: u16) {
        self.cpu.regs.set_seg(Seg::Cs, segment);
        self.jump(ip);
    }

    /// Interrupt entry: push flags, `CS` and `IP`, clear `IF` and `TF`, load
    /// the far pointer at `vector * 4` \[3].
    fn enter(&mut self, vector: u8) {
        let flags = self.cpu.regs.flags;
        let cs = self.cpu.regs.seg(Seg::Cs);
        let ip = self.cpu.regs.ip;
        self.push(flags);
        self.cpu.regs.set_flag(IF | TF, false);
        self.push(cs);
        self.push(ip);
        let table = u32::from(vector) * 4;
        let mut pointer = [0u8; 4];
        for (index, byte) in (0u32..).zip(pointer.iter_mut()) {
            *byte = self.bus.read(table + index, self.clocks);
        }
        self.cpu
            .regs
            .set_seg(Seg::Cs, u16::from_le_bytes([pointer[2], pointer[3]]));
        self.cpu.regs.ip = u16::from_le_bytes([pointer[0], pointer[1]]);
    }

    fn condition(&self, code: u8) -> bool {
        let r = &self.cpu.regs;
        let sign = r.flag(SF);
        let base = match (code >> 1) & 7 {
            0 => r.flag(OF),
            1 => r.flag(CF),
            2 => r.flag(ZF),
            3 => r.flag(CF) || r.flag(ZF),
            4 => sign,
            5 => r.flag(PF),
            6 => sign != r.flag(OF),
            _ => r.flag(ZF) || sign != r.flag(OF),
        };
        base != (code & 1 != 0)
    }

    /// Conditional short jump. Returns whether it was taken.
    fn branch(&mut self, taken: bool) -> bool {
        let target = self.fetch_signed();
        if taken {
            let ip = self.cpu.regs.ip.wrapping_add(target);
            self.jump(ip);
        }
        taken
    }

    /// Execute one opcode. Returns the vector when the instruction ended in
    /// an exception.
    fn execute(&mut self, opcode: u8, start: u16) -> Option<u8> {
        let wide = opcode & 1 != 0;
        match opcode {
            // ADD OR ADC SBB AND SUB XOR CMP: rm,reg / reg,rm / acc,imm.
            0x00..=0x3f if opcode & 7 < 6 => {
                let op = opcode >> 3;
                match opcode & 6 {
                    0 => {
                        let m = self.modrm();
                        let a = self.get(m.place, wide);
                        let b = self.reg(m.reg, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set(m.place, value, wide);
                        }
                        self.clocks += match m.place {
                            Place::Reg(_) => 1,
                            Place::Mem(..) if store => 3,
                            Place::Mem(..) => 2,
                        };
                    }
                    2 => {
                        let m = self.modrm();
                        let a = self.reg(m.reg, wide);
                        let b = self.get(m.place, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set_reg(m.reg, value, wide);
                        }
                        self.clocks += match m.place {
                            Place::Reg(_) => 1,
                            Place::Mem(..) => 2,
                        };
                    }
                    _ => {
                        let b = self.immediate(wide);
                        let a = self.reg(0, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set_reg(0, value, wide);
                        }
                        self.clocks += 1;
                    }
                }
            }
            // PUSH segment.
            0x06 | 0x0e | 0x16 | 0x1e => {
                let value = self.cpu.regs.seg(Seg::from_bits(opcode >> 3));
                self.push(value);
                self.clocks += 2;
            }
            // POP segment. A load of SS delays interrupts by one instruction.
            0x07 | 0x17 | 0x1f => {
                let seg = Seg::from_bits(opcode >> 3);
                let value = self.pop();
                self.cpu.regs.set_seg(seg, value);
                self.defer |= seg == Seg::Ss;
                self.clocks += 3;
            }
            0x27 => self.decimal_adjust(false),
            0x2f => self.decimal_adjust(true),
            0x37 => self.ascii_adjust(false),
            0x3f => self.ascii_adjust(true),
            // INC / DEC register.
            0x40..=0x4f => {
                let index = opcode & 7;
                let value = self.cpu.regs.reg16(index);
                let value = alu::step(&mut self.cpu.regs, value, opcode & 8 != 0, true);
                self.cpu.regs.set_reg16(index, value);
                self.clocks += 1;
            }
            // PUSH register. PUSH SP stores the decremented value, the 80186
            // rule: `inferred` from \[1], to be confirmed by \[6].
            0x50..=0x57 => {
                let index = opcode & 7;
                let value = if usize::from(index) == gpr::SP {
                    self.cpu.regs.gpr[gpr::SP].wrapping_sub(2)
                } else {
                    self.cpu.regs.reg16(index)
                };
                self.push(value);
                self.clocks += 1;
            }
            0x58..=0x5f => {
                let value = self.pop();
                self.cpu.regs.set_reg16(opcode & 7, value);
                self.clocks += 1;
            }
            // PUSHA: AX CX DX BX, the original SP, BP SI DI.
            0x60 => {
                let saved = self.cpu.regs.gpr;
                for value in saved {
                    self.push(value);
                }
                self.clocks += 9;
            }
            // POPA: DI SI BP, a discarded word, BX DX CX AX.
            0x61 => {
                for index in (0..8u8).rev() {
                    let value = self.pop();
                    if usize::from(index) != gpr::SP {
                        self.cpu.regs.set_reg16(index, value);
                    }
                }
                self.clocks += 8;
            }
            // BOUND: exception 5 when the register is outside the signed pair.
            0x62 => {
                let m = self.modrm();
                if let Place::Mem(seg, offset) = m.place {
                    let low = self.read16(seg, offset) as i16;
                    let high = self.read16(seg, offset.wrapping_add(2)) as i16;
                    let value = self.cpu.regs.reg16(m.reg) as i16;
                    if !(low..=high).contains(&value) {
                        self.clocks += 20;
                        self.enter(5);
                        return Some(5);
                    }
                }
                self.clocks += 13;
            }
            0x68 => {
                let value = self.fetch16();
                self.push(value);
                self.clocks += 1;
            }
            0x6a => {
                let value = self.fetch_signed();
                self.push(value);
                self.clocks += 1;
            }
            // IMUL reg, rm, imm.
            0x69 | 0x6b => {
                let m = self.modrm();
                let a = self.get(m.place, true) as i16;
                let operand = if opcode == 0x69 {
                    self.fetch16()
                } else {
                    self.fetch_signed()
                };
                let b = operand as i16;
                let product = i32::from(a) * i32::from(b);
                let fits = product == i32::from(product as i16);
                self.cpu.regs.set_flag(CF | OF, !fits);
                self.cpu.regs.set_reg16(m.reg, product as u16);
                self.clocks += match m.place {
                    Place::Reg(_) => 3,
                    Place::Mem(..) => 4,
                };
            }
            0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf => self.string(opcode, start),
            0x70..=0x7f => {
                let taken = self.condition(opcode & 0x0f);
                self.clocks += if self.branch(taken) { 4 } else { 1 };
            }
            // Group 1: operation by the register field, immediate operand.
            // 0x82 is the same as 0x80.
            0x80..=0x83 => {
                let m = self.modrm();
                let a = self.get(m.place, wide);
                let b = match opcode {
                    0x81 => self.fetch16(),
                    0x83 => self.fetch_signed(),
                    _ => u16::from(self.fetch8()),
                };
                let (value, store) = alu::binary(&mut self.cpu.regs, m.reg, a, b, wide);
                if store {
                    self.set(m.place, value, wide);
                }
                // Memory forms: by analogy with the register-operand forms.
                self.clocks += match m.place {
                    Place::Reg(_) => 1,
                    Place::Mem(..) if store => 3,
                    Place::Mem(..) => 2,
                };
            }
            0x84 | 0x85 => {
                let m = self.modrm();
                let a = self.get(m.place, wide);
                let b = self.reg(m.reg, wide);
                alu::logic(&mut self.cpu.regs, a & b, wide);
                self.clocks += match m.place {
                    Place::Reg(_) => 1,
                    Place::Mem(..) => 2,
                };
            }
            0x86 | 0x87 => {
                let m = self.modrm();
                let a = self.get(m.place, wide);
                let b = self.reg(m.reg, wide);
                self.set(m.place, b, wide);
                self.set_reg(m.reg, a, wide);
                self.clocks += match m.place {
                    Place::Reg(_) => 3,
                    Place::Mem(..) => 5,
                };
            }
            0x88 | 0x89 => {
                let m = self.modrm();
                let value = self.reg(m.reg, wide);
                self.set(m.place, value, wide);
                self.clocks += 1;
            }
            0x8a | 0x8b => {
                let m = self.modrm();
                let value = self.get(m.place, wide);
                self.set_reg(m.reg, value, wide);
                self.clocks += 1;
            }
            0x8c => {
                let m = self.modrm();
                let value = self.cpu.regs.seg(Seg::from_bits(m.reg));
                self.set(m.place, value, true);
                self.clocks += match m.place {
                    Place::Reg(_) => 1,
                    Place::Mem(..) => 3,
                };
            }
            // LEA. A register operand has no address; the register is left
            // unchanged (U-4361).
            0x8d => {
                let m = self.modrm();
                if let Place::Mem(_, offset) = m.place {
                    self.cpu.regs.set_reg16(m.reg, offset);
                }
                self.clocks += 1;
            }
            0x8e => {
                let m = self.modrm();
                let value = self.get(m.place, true);
                let seg = Seg::from_bits(m.reg);
                self.cpu.regs.set_seg(seg, value);
                self.defer |= seg == Seg::Ss;
                self.clocks += match m.place {
                    Place::Reg(_) => 2,
                    Place::Mem(..) => 3,
                };
            }
            0x8f => {
                let m = self.modrm();
                let value = self.pop();
                self.set(m.place, value, true);
                self.clocks += match m.place {
                    Place::Reg(_) => 1,
                    Place::Mem(..) => 3,
                };
            }
            0x90 => self.clocks += 1,
            0x91..=0x97 => {
                let index = opcode & 7;
                let value = self.cpu.regs.reg16(index);
                let ax = self.cpu.regs.gpr[gpr::AX];
                self.cpu.regs.set_reg16(index, ax);
                self.cpu.regs.gpr[gpr::AX] = value;
                self.clocks += 3;
            }
            // CBW.
            0x98 => {
                let value = self.cpu.regs.reg8(0) as i8 as u16;
                self.cpu.regs.gpr[gpr::AX] = value;
                self.clocks += 1;
            }
            // CWD.
            0x99 => {
                let negative = self.cpu.regs.gpr[gpr::AX] & 0x8000 != 0;
                self.cpu.regs.gpr[gpr::DX] = if negative { 0xffff } else { 0 };
                self.clocks += 1;
            }
            0x9a => {
                let ip = self.fetch16();
                let segment = self.fetch16();
                let cs = self.cpu.regs.seg(Seg::Cs);
                let ret = self.cpu.regs.ip;
                self.push(cs);
                self.push(ret);
                self.jump_far(segment, ip);
                self.clocks += 10;
            }
            // WAIT: the poll input is tied, so it always completes \[4].
            0x9b => self.clocks += 10,
            0x9c => {
                let flags = self.cpu.regs.flags;
                self.push(flags);
                self.clocks += 2;
            }
            0x9d => {
                let enabled = self.cpu.regs.flag(IF);
                let value = self.pop();
                self.cpu.regs.set_flags(value);
                self.defer |= !enabled && self.cpu.regs.flag(IF);
                self.clocks += 3;
            }
            // SAHF.
            0x9e => {
                let ah = u16::from(self.cpu.regs.reg8(4));
                let flags = (self.cpu.regs.flags & 0xff00) | ah;
                self.cpu.regs.set_flags(flags);
                self.clocks += 4;
            }
            // LAHF.
            0x9f => {
                let low = self.cpu.regs.flags as u8;
                self.cpu.regs.set_reg8(4, low);
                self.clocks += 2;
            }
            // MOV between the accumulator and a direct address. The count is
            // not listed separately in \[4]; taken as the MOV reg,mem count.
            0xa0..=0xa3 => {
                let offset = self.fetch16();
                let seg = self.seg.unwrap_or(Seg::Ds);
                if opcode & 2 == 0 {
                    let value = self.read(seg, offset, wide);
                    self.set_reg(0, value, wide);
                } else {
                    let value = self.reg(0, wide);
                    self.write(seg, offset, value, wide);
                }
                self.clocks += 1;
            }
            0xa8 | 0xa9 => {
                let b = self.immediate(wide);
                let a = self.reg(0, wide);
                alu::logic(&mut self.cpu.regs, a & b, wide);
                self.clocks += 1;
            }
            0xb0..=0xb7 => {
                let value = self.fetch8();
                self.cpu.regs.set_reg8(opcode & 7, value);
                self.clocks += 1;
            }
            0xb8..=0xbf => {
                let value = self.fetch16();
                self.cpu.regs.set_reg16(opcode & 7, value);
                self.clocks += 1;
            }
            // Shift group: count from an immediate, one, or CL.
            0xc0 | 0xc1 | 0xd0..=0xd3 => {
                let m = self.modrm();
                let (count, single) = match opcode {
                    0xc0 | 0xc1 => (self.fetch8(), false),
                    0xd0 | 0xd1 => (1, true),
                    _ => (self.cpu.regs.reg8(1), false),
                };
                let value = self.get(m.place, wide);
                let count = count & SHIFT_COUNT_MASK;
                let value = alu::shift(&mut self.cpu.regs, m.reg, value, count, wide);
                self.set(m.place, value, wide);
                self.clocks += match (m.place, single) {
                    (Place::Reg(_), true) => 1,
                    (Place::Mem(..), true) | (Place::Reg(_), false) => 3,
                    (Place::Mem(..), false) => 5,
                };
            }
            0xc2 | 0xc3 => {
                let extra = if opcode == 0xc2 { self.fetch16() } else { 0 };
                let ip = self.pop();
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_add(extra);
                self.cpu.regs.gpr[gpr::SP] = sp;
                self.jump(ip);
                self.clocks += 6;
            }
            // LES / LDS.
            0xc4 | 0xc5 => {
                let m = self.modrm();
                if let Place::Mem(seg, offset) = m.place {
                    let value = self.read16(seg, offset);
                    let segment = self.read16(seg, offset.wrapping_add(2));
                    self.cpu.regs.set_reg16(m.reg, value);
                    let target = if opcode == 0xc4 { Seg::Es } else { Seg::Ds };
                    self.cpu.regs.set_seg(target, segment);
                }
                self.clocks += 6;
            }
            0xc6 | 0xc7 => {
                let m = self.modrm();
                let value = self.immediate(wide);
                self.set(m.place, value, wide);
                self.clocks += 1;
            }
            // ENTER.
            0xc8 => {
                let size = self.fetch16();
                let level = self.fetch8() & 0x1f;
                let bp = self.cpu.regs.gpr[gpr::BP];
                self.push(bp);
                let frame = self.cpu.regs.gpr[gpr::SP];
                if level > 0 {
                    let mut link = bp;
                    for _ in 1..level {
                        link = link.wrapping_sub(2);
                        let value = self.read16(Seg::Ss, link);
                        self.push(value);
                    }
                    self.push(frame);
                }
                self.cpu.regs.gpr[gpr::BP] = frame;
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_sub(size);
                self.cpu.regs.gpr[gpr::SP] = sp;
                self.clocks += match level {
                    0 => 8,
                    1 => 14,
                    n => 15 + 4 * u32::from(n),
                };
            }
            // LEAVE.
            0xc9 => {
                let bp = self.cpu.regs.gpr[gpr::BP];
                self.cpu.regs.gpr[gpr::SP] = bp;
                let value = self.pop();
                self.cpu.regs.gpr[gpr::BP] = value;
                self.clocks += 2;
            }
            0xca | 0xcb => {
                let extra = if opcode == 0xca { self.fetch16() } else { 0 };
                let ip = self.pop();
                let segment = self.pop();
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_add(extra);
                self.cpu.regs.gpr[gpr::SP] = sp;
                self.jump_far(segment, ip);
                self.clocks += if opcode == 0xca { 9 } else { 8 };
            }
            0xcc => {
                self.enter(3);
                self.clocks += 9;
            }
            0xcd => {
                let vector = self.fetch8();
                self.enter(vector);
                self.clocks += 10;
            }
            0xce => {
                if self.cpu.regs.flag(OF) {
                    self.enter(4);
                    self.clocks += 13;
                } else {
                    self.clocks += 6;
                }
            }
            // IRET.
            0xcf => {
                let ip = self.pop();
                let segment = self.pop();
                let flags = self.pop();
                self.cpu.regs.set_flags(flags);
                self.jump_far(segment, ip);
                self.clocks += 10;
            }
            // AAM: divide AL by the operand; a zero operand is a divide error.
            0xd4 => {
                let base = self.fetch8();
                self.clocks += 16;
                if base == 0 {
                    self.enter(0);
                    return Some(0);
                }
                let al = self.cpu.regs.reg8(0);
                self.cpu.regs.set_reg8(4, al / base);
                self.cpu.regs.set_reg8(0, al % base);
                alu::set_szp(&mut self.cpu.regs, u32::from(al % base), false);
            }
            // AAD: AL = AH * operand + AL, AH = 0. Using the operand rather
            // than a fixed ten is the 80186 rule (`inferred` from \[1]).
            0xd5 => {
                let base = self.fetch8();
                let ah = self.cpu.regs.reg8(4);
                let al = self.cpu.regs.reg8(0);
                let product = u16::from(ah.wrapping_mul(base));
                let value = alu::add(&mut self.cpu.regs, u16::from(al), product, false, false);
                self.cpu.regs.gpr[gpr::AX] = value;
                self.clocks += 6;
            }
            // SALC: AL = 0xFF when the carry is set, else 0 \[1].
            0xd6 => {
                let value = if self.cpu.regs.flag(CF) { 0xff } else { 0 };
                self.cpu.regs.set_reg8(0, value);
                self.clocks += UNLISTED_CLOCKS;
            }
            // XLAT.
            0xd7 => {
                let al = u16::from(self.cpu.regs.reg8(0));
                let offset = self.cpu.regs.gpr[gpr::BX].wrapping_add(al);
                let value = self.read8(self.seg.unwrap_or(Seg::Ds), offset);
                self.cpu.regs.set_reg8(0, value);
                self.clocks += 5;
            }
            // Coprocessor escapes: no operation, the `ModRM` bytes are consumed
            // \[3]. Whether the operand is read is not documented (U-4361).
            0xd8..=0xdf => {
                let _ = self.modrm();
                self.clocks += UNLISTED_CLOCKS;
            }
            // LOOPNE, LOOPE, LOOP.
            0xe0..=0xe2 => {
                let cx = self.cpu.regs.gpr[gpr::CX].wrapping_sub(1);
                self.cpu.regs.gpr[gpr::CX] = cx;
                let zero = self.cpu.regs.flag(ZF);
                let taken = cx != 0
                    && match opcode {
                        0xe0 => !zero,
                        0xe1 => zero,
                        _ => true,
                    };
                let base = if opcode == 0xe2 { 2 } else { 3 };
                self.clocks += if self.branch(taken) { base + 3 } else { base };
            }
            // JCXZ.
            0xe3 => {
                let taken = self.cpu.regs.gpr[gpr::CX] == 0;
                self.clocks += if self.branch(taken) { 4 } else { 1 };
            }
            0xe4 | 0xe5 => {
                let port = u16::from(self.fetch8());
                let value = self.port_read(port, wide);
                self.set_reg(0, value, wide);
                self.clocks += 7;
            }
            0xe6 | 0xe7 => {
                let port = u16::from(self.fetch8());
                let value = self.reg(0, wide);
                self.port_write(port, value, wide);
                self.clocks += 7;
            }
            0xe8 => {
                let offset = self.fetch16();
                let ret = self.cpu.regs.ip;
                self.push(ret);
                self.jump(ret.wrapping_add(offset));
                self.clocks += 5;
            }
            0xe9 => {
                let offset = self.fetch16();
                let ip = self.cpu.regs.ip.wrapping_add(offset);
                self.jump(ip);
                self.clocks += 4;
            }
            0xea => {
                let ip = self.fetch16();
                let segment = self.fetch16();
                self.jump_far(segment, ip);
                self.clocks += 7;
            }
            0xeb => {
                self.branch(true);
                self.clocks += 4;
            }
            0xec | 0xed => {
                let port = self.cpu.regs.gpr[gpr::DX];
                let value = self.port_read(port, wide);
                self.set_reg(0, value, wide);
                self.clocks += 5;
            }
            0xee | 0xef => {
                let port = self.cpu.regs.gpr[gpr::DX];
                let value = self.reg(0, wide);
                self.port_write(port, value, wide);
                self.clocks += 5;
            }
            0xf4 => {
                self.cpu.halted = true;
                self.clocks += 9;
            }
            0xf5 => {
                let carry = self.cpu.regs.flag(CF);
                self.cpu.regs.set_flag(CF, !carry);
                self.clocks += 4;
            }
            0xf6 | 0xf7 => return self.group3(wide),
            0xf8 | 0xf9 => {
                self.cpu.regs.set_flag(CF, wide);
                self.clocks += 4;
            }
            // CLI, STI. STI delays interrupts by one instruction when it
            // turns them on \[3].
            0xfa | 0xfb => {
                self.defer |= wide && !self.cpu.regs.flag(IF);
                self.cpu.regs.set_flag(IF, wide);
                self.clocks += 4;
            }
            0xfc | 0xfd => {
                self.cpu.regs.set_flag(DF, wide);
                self.clocks += 4;
            }
            0xfe | 0xff => self.group45(wide),
            // Undefined opcodes act as no-operations \[3]\[6]: 0x0F,
            // 0x63-0x67 and 0xF1. Their lengths and 0xF1's behaviour are not
            // documented (U-4361); one byte is consumed.
            _ => self.clocks += UNLISTED_CLOCKS,
        }
        None
    }

    /// `DAA` (`subtract` false) and `DAS`: documented 8086 rules. The
    /// overflow flag is undefined and left unchanged (U-4372).
    fn decimal_adjust(&mut self, subtract: bool) {
        let al = self.cpu.regs.reg8(0);
        let low = al & 0x0f > 9 || self.cpu.regs.flag(AF);
        let high = al > 0x99 || self.cpu.regs.flag(CF);
        let mut value = al;
        if low {
            value = if subtract {
                value.wrapping_sub(6)
            } else {
                value.wrapping_add(6)
            };
        }
        if high {
            value = if subtract {
                value.wrapping_sub(0x60)
            } else {
                value.wrapping_add(0x60)
            };
        }
        self.cpu.regs.set_reg8(0, value);
        self.cpu.regs.set_flag(AF, low);
        self.cpu.regs.set_flag(CF, high);
        alu::set_szp(&mut self.cpu.regs, u32::from(value), false);
        self.clocks += if subtract { 11 } else { 10 };
    }

    /// `AAA` (`subtract` false) and `AAS`: documented 8086 rules. Sign, zero,
    /// parity and overflow are undefined and left unchanged (U-4372).
    fn ascii_adjust(&mut self, subtract: bool) {
        let al = self.cpu.regs.reg8(0);
        let ah = self.cpu.regs.reg8(4);
        let adjust = al & 0x0f > 9 || self.cpu.regs.flag(AF);
        let (mut al, mut ah) = (al, ah);
        if adjust {
            if subtract {
                al = al.wrapping_sub(6);
                ah = ah.wrapping_sub(1);
            } else {
                al = al.wrapping_add(6);
                ah = ah.wrapping_add(1);
            }
        }
        self.cpu.regs.set_reg8(0, al & 0x0f);
        self.cpu.regs.set_reg8(4, ah);
        self.cpu.regs.set_flag(AF | CF, adjust);
        self.clocks += 9;
    }

    /// Group 3 (`0xF6`, `0xF7`): `TEST`, `TEST`, `NOT`, `NEG`, `MUL`, `IMUL`,
    /// `DIV`, `IDIV` by the register field.
    fn group3(&mut self, wide: bool) -> Option<u8> {
        let m = self.modrm();
        let memory = matches!(m.place, Place::Mem(..));
        let value = self.get(m.place, wide);
        match m.reg {
            0 | 1 => {
                let b = self.immediate(wide);
                alu::logic(&mut self.cpu.regs, value & b, wide);
                self.clocks += if memory { 2 } else { 1 };
            }
            2 => {
                let mask = alu::mask(wide) as u16;
                self.set(m.place, !value & mask, wide);
                self.clocks += if memory { 3 } else { 1 };
            }
            3 => {
                let result = alu::sub(&mut self.cpu.regs, 0, value, false, wide);
                self.set(m.place, result, wide);
                self.clocks += if memory { 3 } else { 1 };
            }
            4 => {
                // Unsigned multiply. Carry and overflow tell whether the high
                // half is used. The zero flag is cleared on ASWAN and set on
                // SPHINX \[6]; the other undefined flags are left unchanged
                // (U-4372).
                let high = if wide {
                    let product = u32::from(self.cpu.regs.gpr[gpr::AX]) * u32::from(value);
                    self.cpu.regs.gpr[gpr::AX] = product as u16;
                    self.cpu.regs.gpr[gpr::DX] = (product >> 16) as u16;
                    product >> 16 != 0
                } else {
                    let product = u16::from(self.cpu.regs.reg8(0)) * value;
                    self.cpu.regs.gpr[gpr::AX] = product;
                    product >> 8 != 0
                };
                self.cpu.regs.set_flag(CF | OF, high);
                self.cpu.regs.set_flag(ZF, self.cpu.chip == Chip::Sphinx);
                self.clocks += if memory { 4 } else { 3 };
            }
            5 => {
                // Signed multiply. Carry and overflow tell whether the result
                // needs the high half. Other flags are left unchanged
                // (U-4372).
                let spill = if wide {
                    let a = i32::from(self.cpu.regs.gpr[gpr::AX] as i16);
                    let product = a * i32::from(value as i16);
                    self.cpu.regs.gpr[gpr::AX] = product as u16;
                    self.cpu.regs.gpr[gpr::DX] = (product >> 16) as u16;
                    product != i32::from(product as i16)
                } else {
                    let a = i16::from(self.cpu.regs.reg8(0) as i8);
                    let product = a * i16::from(value as u8 as i8);
                    self.cpu.regs.gpr[gpr::AX] = product as u16;
                    product != i16::from(product as i8)
                };
                self.cpu.regs.set_flag(CF | OF, spill);
                self.clocks += if memory { 4 } else { 3 };
            }
            signed => {
                // Divide. The memory forms are charged as the register forms
                // plus one clock, by analogy with multiply (U-4360).
                let signed = signed == 7;
                self.clocks += match (signed, wide) {
                    (false, false) => 15,
                    (false, true) => 23,
                    (true, false) => 17,
                    (true, true) => 24,
                } + u32::from(memory);
                if !self.divide(value, wide, signed) {
                    // The saved address is the next instruction, the 8086 and
                    // V30 rule; flags after a divide error are per chip
                    // (U-4372).
                    self.enter(0);
                    return Some(0);
                }
            }
        }
        None
    }

    /// Divide the accumulator pair by `divisor`. Returns false on a divide
    /// error. The accepted range of a signed quotient is the full two's
    /// complement range (U-4372).
    fn divide(&mut self, divisor: u16, wide: bool, signed: bool) -> bool {
        if divisor == 0 {
            return false;
        }
        let ax = self.cpu.regs.gpr[gpr::AX];
        let dx = self.cpu.regs.gpr[gpr::DX];
        if signed {
            let (dividend, divisor, low, high) = if wide {
                let pair = (u32::from(dx) << 16) | u32::from(ax);
                (
                    i64::from(pair as i32),
                    i64::from(divisor as i16),
                    i64::from(i16::MIN),
                    i64::from(i16::MAX),
                )
            } else {
                (
                    i64::from(ax as i16),
                    i64::from(divisor as u8 as i8),
                    i64::from(i8::MIN),
                    i64::from(i8::MAX),
                )
            };
            let quotient = dividend / divisor;
            let remainder = dividend % divisor;
            if !(low..=high).contains(&quotient) {
                return false;
            }
            if wide {
                self.cpu.regs.gpr[gpr::AX] = quotient as u16;
                self.cpu.regs.gpr[gpr::DX] = remainder as u16;
            } else {
                self.cpu.regs.set_reg8(0, quotient as u8);
                self.cpu.regs.set_reg8(4, remainder as u8);
            }
        } else {
            let dividend = if wide {
                (u32::from(dx) << 16) | u32::from(ax)
            } else {
                u32::from(ax)
            };
            let divisor = u32::from(divisor);
            let quotient = dividend / divisor;
            let remainder = dividend % divisor;
            if quotient > alu::mask(wide) {
                return false;
            }
            if wide {
                self.cpu.regs.gpr[gpr::AX] = quotient as u16;
                self.cpu.regs.gpr[gpr::DX] = remainder as u16;
            } else {
                self.cpu.regs.set_reg8(0, quotient as u8);
                self.cpu.regs.set_reg8(4, remainder as u8);
            }
        }
        true
    }

    /// Groups 4 and 5 (`0xFE`, `0xFF`): `INC`, `DEC`, and for the word form
    /// `CALL`, `CALL` far, `JMP`, `JMP` far, `PUSH`.
    fn group45(&mut self, wide: bool) {
        let m = self.modrm();
        let memory = matches!(m.place, Place::Mem(..));
        match (m.reg, wide) {
            (0 | 1, _) => {
                let value = self.get(m.place, wide);
                let value = alu::step(&mut self.cpu.regs, value, m.reg == 1, wide);
                self.set(m.place, value, wide);
                self.clocks += if memory { 3 } else { 1 };
            }
            (2, true) => {
                let target = self.get(m.place, true);
                let ret = self.cpu.regs.ip;
                self.push(ret);
                self.jump(target);
                self.clocks += if memory { 6 } else { 5 };
            }
            (4, true) => {
                let target = self.get(m.place, true);
                self.jump(target);
                self.clocks += if memory { 5 } else { 4 };
            }
            (3 | 5, true) => {
                // Far forms need a memory operand; with a register operand
                // the result is not documented (U-4361) and nothing is done.
                if let Place::Mem(seg, offset) = m.place {
                    let ip = self.read16(seg, offset);
                    let segment = self.read16(seg, offset.wrapping_add(2));
                    if m.reg == 3 {
                        let cs = self.cpu.regs.seg(Seg::Cs);
                        let ret = self.cpu.regs.ip;
                        self.push(cs);
                        self.push(ret);
                    }
                    self.jump_far(segment, ip);
                }
                self.clocks += if m.reg == 3 { 12 } else { 10 };
            }
            (6, true) => {
                let value = self.get(m.place, true);
                self.push(value);
                self.clocks += if memory { 2 } else { 1 };
            }
            // Undefined encodings: no operation (U-4361).
            _ => self.clocks += UNLISTED_CLOCKS,
        }
    }

    /// One element of a string instruction. With a repeat prefix the count in
    /// `CX` is checked first and `IP` is put back to `start` while elements
    /// remain, so interrupts are taken between elements. The per-element
    /// counts are those of \[4]; the cost of the prefix and of a zero count is
    /// not documented (U-4374).
    fn string(&mut self, opcode: u8, start: u16) {
        let wide = opcode & 1 != 0;
        if self.rep != Rep::None && self.cpu.regs.gpr[gpr::CX] == 0 {
            self.clocks += UNLISTED_CLOCKS;
            return;
        }
        let size: u16 = if wide { 2 } else { 1 };
        let delta = if self.cpu.regs.flag(DF) {
            size.wrapping_neg()
        } else {
            size
        };
        let source = self.seg.unwrap_or(Seg::Ds);
        let si = self.cpu.regs.gpr[gpr::SI];
        let di = self.cpu.regs.gpr[gpr::DI];
        let dx = self.cpu.regs.gpr[gpr::DX];
        let (mut uses_si, mut uses_di, mut compare) = (false, false, false);
        match opcode & 0xfe {
            // INS.
            0x6c => {
                let value = self.port_read(dx, wide);
                self.write(Seg::Es, di, value, wide);
                uses_di = true;
                self.clocks += 5;
            }
            // OUTS.
            0x6e => {
                let value = self.read(source, si, wide);
                self.port_write(dx, value, wide);
                uses_si = true;
                self.clocks += 5;
            }
            // MOVS.
            0xa4 => {
                let value = self.read(source, si, wide);
                self.write(Seg::Es, di, value, wide);
                uses_si = true;
                uses_di = true;
                self.clocks += 5;
            }
            // CMPS.
            0xa6 => {
                let a = self.read(source, si, wide);
                let b = self.read(Seg::Es, di, wide);
                alu::sub(&mut self.cpu.regs, a, b, false, wide);
                uses_si = true;
                uses_di = true;
                compare = true;
                self.clocks += 6;
            }
            // STOS.
            0xaa => {
                let value = self.reg(0, wide);
                self.write(Seg::Es, di, value, wide);
                uses_di = true;
                self.clocks += 3;
            }
            // LODS.
            0xac => {
                let value = self.read(source, si, wide);
                self.set_reg(0, value, wide);
                uses_si = true;
                self.clocks += 3;
            }
            // SCAS.
            _ => {
                let a = self.reg(0, wide);
                let b = self.read(Seg::Es, di, wide);
                alu::sub(&mut self.cpu.regs, a, b, false, wide);
                uses_di = true;
                compare = true;
                self.clocks += 4;
            }
        }
        if uses_si {
            self.cpu.regs.gpr[gpr::SI] = si.wrapping_add(delta);
        }
        if uses_di {
            self.cpu.regs.gpr[gpr::DI] = di.wrapping_add(delta);
        }
        if self.rep != Rep::None {
            let cx = self.cpu.regs.gpr[gpr::CX].wrapping_sub(1);
            self.cpu.regs.gpr[gpr::CX] = cx;
            let matched = self.cpu.regs.flag(ZF) == (self.rep == Rep::Equal);
            if cx != 0 && (!compare || matched) {
                self.cpu.regs.ip = start;
            }
        }
    }
}
