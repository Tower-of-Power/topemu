// SPDX-License-Identifier: MPL-2.0
//! Instruction execution.
//!
//! One call of [`Cpu::step`] runs one instruction, one element of a repeated
//! string instruction, or one interrupt entry. Clock counts are the totals of
//! \[4] plus the penalties measured by \[7] and the clocks an instruction waits
//! for the prefetch queue. Counts that \[4] does not list are
//! named constants or carry a comment that points at U-4360.

use top_state::Pod;
use top_x86::{Disp16, ea16};

use crate::{
    alu,
    bus::Bus,
    queue::Queue,
    regs::{
        AF, CF, DF, FLAGS_ONES, FLAGS_WRITABLE, IF, MD, OF, PF, Registers, SF, Seg, TF, ZF, gpr,
    },
};

/// Vector of the non-maskable interrupt \[3].
pub const NMI_VECTOR: u8 = 2;

/// Clocks of an interrupt entry: external, non-maskable, single step or
/// exception. \[4] leaves the figure open. It is internal clocks, five bus
/// accesses and the first fetch at the handler \[9]. `test-measured` \[7] for
/// the exceptions, the single step and the software interrupts (U-4360).
pub const INTERRUPT_ENTRY_CLOCKS: u32 = 36;

/// Clocks charged for the undefined opcodes and the coprocessor escapes.
/// `test-measured` \[6].
pub const UNLISTED_CLOCKS: u32 = 1;

/// Last clocks of a transfer, part of the count of the instruction. The first
/// fetch at the target ends with them.
const TRANSFER_CLOCKS: u32 = 2;

/// Clocks of `SALC`, which \[4] does not count. `test-measured` \[6].
pub const SALC_CLOCKS: u32 = 8;

/// Clocks a repeat prefix adds before the first element, also when the count
/// is zero, and again when an interrupted instruction resumes.
/// `test-measured` \[7], the resumption `single-source (Mesen2)` \[9].
pub const REPEAT_SETUP_CLOCKS: u32 = 5;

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
#[allow(
    clippy::struct_excessive_bools,
    reason = "each is an independent latch of the processor and a savestate field"
)]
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
    /// Bytes of a repeated string instruction with elements left to do, zero
    /// otherwise. `IP` stays at its first prefix, while the prefetch queue is
    /// already behind it.
    #[id(6)]
    pub repeat_length: u16,
    /// Opcode of that instruction.
    #[id(8)]
    repeat_opcode: u8,
    /// Its prefixes: segment register in bits 0 and 1, bit 2 when there is
    /// one, bit 3 for `REPE`.
    #[id(9)]
    repeat_prefixes: u8,
    /// General registers that the last instruction named as its result, one
    /// bit each.
    #[id(10)]
    written: u8,
    #[id(11)]
    pub queue: Queue,
    /// Carry of the last multiply. Byte divides and `AAM` show it in their
    /// undefined flags \[9].
    #[id(7)]
    pub multiply_carry: bool,
}

impl Cpu {
    /// Chunk of the processor in a state file.
    pub const CHUNK: [u8; 4] = *b"V30M";
    pub const VERSION: u16 = 1;

    /// Whether a processor of this chip can be in this state.
    #[must_use]
    pub const fn valid(&self, chip: Chip) -> bool {
        self.chip as u8 == chip as u8
            && self.regs.flags & !FLAGS_WRITABLE == FLAGS_ONES
            && self.repeat_prefixes < 16
            && self.queue.valid()
    }

    #[must_use]
    pub const fn new(chip: Chip) -> Self {
        Self {
            regs: Registers::RESET,
            chip,
            halted: false,
            defer: false,
            nmi: false,
            repeat_length: 0,
            repeat_opcode: 0,
            repeat_prefixes: 0,
            written: 0,
            queue: Queue::EMPTY,
            multiply_carry: false,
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
        let deferred = core::mem::take(&mut self.defer);
        let repeat = core::mem::take(&mut self.repeat_length);
        let written = core::mem::take(&mut self.written);
        // A pending request ends a halt even with `IF` clear \[9].
        self.halted &= !irq;
        let mut run = Run {
            cpu: self,
            bus,
            clocks: 0,
            seg: None,
            rep: Rep::None,
            resumed: false,
            defer: false,
            defer_trap: false,
            changed: written,
            written: 0,
        };
        let event = run.step(deferred, irq, repeat);
        let clocks = run.clocks + run.bus.take_wait();
        let (defer, written) = (run.defer, run.written);
        self.defer = defer;
        self.written = written;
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

/// General registers of the eight address forms, one bit each.
const ADDRESS_REGISTERS: [u8; 8] = {
    const BX: u8 = 1 << gpr::BX;
    const BP: u8 = 1 << gpr::BP;
    const SI: u8 = 1 << gpr::SI;
    const DI: u8 = 1 << gpr::DI;
    [BX | SI, BX | DI, BP | SI, BP | DI, SI, DI, BP, BX]
};

/// Scratch of one step.
struct Run<'a, B: Bus> {
    cpu: &'a mut Cpu,
    bus: &'a mut B,
    clocks: u32,
    seg: Option<Seg>,
    rep: Rep,
    /// This step continues a repeated string instruction.
    resumed: bool,
    defer: bool,
    /// No single-step interrupt after this instruction.
    defer_trap: bool,
    /// General registers the instruction before named as its result.
    changed: u8,
    /// The same for this instruction.
    written: u8,
}

impl<B: Bus> Run<'_, B> {
    fn step(&mut self, deferred: bool, irq: bool, repeat: u16) -> Event {
        if !deferred {
            if self.cpu.nmi {
                self.cpu.nmi = false;
                self.enter(NMI_VECTOR);
                return Event::Interrupt(NMI_VECTOR);
            }
            if irq && self.cpu.regs.flag(IF) {
                let vector = self.bus.interrupt_acknowledge();
                self.enter(vector);
                return Event::Interrupt(vector);
            }
        }
        if self.cpu.halted {
            self.idle(1);
            return Event::Halted;
        }
        let start = self.cpu.regs.ip;
        let Some(opcode) = self.next_opcode(repeat) else {
            // Only another round of the same bytes can follow.
            self.defer = true;
            return Event::Executed;
        };
        if let Some(vector) = self.execute(opcode, start) {
            return Event::Interrupt(vector);
        }
        if self.cpu.regs.flag(TF) && !self.defer_trap {
            self.enter(1);
            return Event::Interrupt(1);
        }
        Event::Executed
    }

    /// The opcode behind the prefixes, or the one of the repeated string
    /// instruction that goes on. `None` when the whole segment is prefixes:
    /// the chip never leaves such a stream, and `IP` is back at its start.
    fn next_opcode(&mut self, repeat: u16) -> Option<u8> {
        let cs = self.cpu.regs.seg(Seg::Cs);
        if repeat != 0 {
            let end = self.cpu.regs.ip.wrapping_add(repeat);
            if self.cpu.queue.holds(cs, end) {
                self.cpu.regs.ip = end;
                self.resumed = true;
                let prefixes = self.cpu.repeat_prefixes;
                self.seg = (prefixes & 4 != 0).then(|| Seg::from_bits(prefixes & 3));
                self.rep = if prefixes & 8 != 0 {
                    Rep::Equal
                } else {
                    Rep::NotEqual
                };
                return Some(self.cpu.repeat_opcode);
            }
        }
        let ip = self.cpu.regs.ip;
        if !self.cpu.queue.holds(cs, ip) {
            self.cpu.queue.preload(self.bus, cs, ip);
        }
        for _ in 0..0x1_0000 {
            let byte = self.fetch8();
            match byte {
                0x26 | 0x2e | 0x36 | 0x3e => self.seg = Some(Seg::from_bits(byte >> 3)),
                0xf0 => {}
                0xf2 => self.rep = Rep::NotEqual,
                0xf3 => self.rep = Rep::Equal,
                _ => return Some(byte),
            }
        }
        None
    }

    /// Clocks in which the instruction leaves the bus to the prefetch queue.
    fn idle(&mut self, clocks: u32) {
        self.clocks += clocks;
        if !self.cpu.queue.is_full() {
            self.cpu.queue.fill(self.bus, clocks);
        }
    }

    /// Next instruction byte. The instruction waits while the queue is empty.
    fn fetch8(&mut self) -> u8 {
        while self.cpu.queue.is_empty() {
            self.idle(1);
        }
        #[cfg(test)]
        crate::tests::count_code_byte();
        self.cpu.regs.ip = self.cpu.regs.ip.wrapping_add(1);
        self.cpu.queue.take()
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

    /// The clock of a bus access, and after it the clocks the board adds.
    fn access<T>(&mut self, access: impl FnOnce(&mut B, u32) -> T) -> T {
        self.clocks += 1;
        let value = access(self.bus, self.clocks);
        let wait = self.bus.take_wait();
        self.clocks += wait;
        self.cpu.queue.pass(1 + wait);
        value
    }

    fn read8(&mut self, seg: Seg, offset: u16) -> u8 {
        let address = Registers::physical(self.cpu.regs.seg(seg), offset);
        self.access(|bus, clock| bus.read(address, clock))
    }

    fn write8(&mut self, seg: Seg, offset: u16, value: u8) {
        let address = Registers::physical(self.cpu.regs.seg(seg), offset);
        self.access(|bus, clock| bus.write(address, value, clock));
    }

    /// A word at an odd offset is two accesses \[7]\[9]. The second byte wraps
    /// inside the segment.
    fn read16(&mut self, seg: Seg, offset: u16) -> u16 {
        if offset & 1 == 0 {
            let address = Registers::physical(self.cpu.regs.seg(seg), offset);
            return self.access(|bus, clock| bus.read_word(address, clock));
        }
        let low = self.read8(seg, offset);
        let high = self.read8(seg, offset.wrapping_add(1));
        u16::from_le_bytes([low, high])
    }

    fn write16(&mut self, seg: Seg, offset: u16, value: u16) {
        if offset & 1 == 0 {
            let address = Registers::physical(self.cpu.regs.seg(seg), offset);
            self.access(|bus, clock| bus.write_word(address, value, clock));
            return;
        }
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
        if !wide {
            return u16::from(self.access(|bus, clock| bus.port_in(port, clock)));
        }
        if port & 1 == 0 {
            return self.access(|bus, clock| bus.port_in_word(port, clock));
        }
        let low = self.access(|bus, clock| bus.port_in(port, clock));
        let high = self.access(|bus, clock| bus.port_in(port.wrapping_add(1), clock));
        u16::from_le_bytes([low, high])
    }

    fn port_write(&mut self, port: u16, value: u16, wide: bool) {
        let [low, high] = value.to_le_bytes();
        if wide && port & 1 == 0 {
            self.access(|bus, clock| bus.port_out_word(port, value, clock));
            return;
        }
        self.access(|bus, clock| bus.port_out(port, low, clock));
        if wide {
            self.access(|bus, clock| bus.port_out(port.wrapping_add(1), high, clock));
        }
    }

    fn reg(&self, index: u8, wide: bool) -> u16 {
        if wide {
            self.cpu.regs.reg16(index)
        } else {
            u16::from(self.cpu.regs.reg8(index))
        }
    }

    /// Write the register an instruction names as its result.
    fn set_reg(&mut self, index: u8, value: u16, wide: bool) {
        self.written |= 1 << if wide { index } else { index & 3 };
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
    /// registers costs two more clocks, and one of a single register that the
    /// instruction before changed costs one \[7].
    fn modrm(&mut self) -> ModRm {
        self.modrm_pair(2)
    }

    /// [`Self::modrm`] with the clocks an address of two registers adds:
    /// `LEA`, `LES`, `LDS` and `POP` pay one instead of two \[7].
    fn modrm_pair(&mut self, pair_clocks: u32) -> ModRm {
        let byte = self.fetch8();
        let reg = (byte >> 3) & 7;
        let Some(ea) = ea16(byte) else {
            return ModRm {
                reg,
                place: Place::Reg(byte & 7),
            };
        };
        if ea.two_registers() {
            self.idle(pair_clocks);
        }
        let direct = byte & 0xc7 == 0x06;
        if !direct
            && !ea.two_registers()
            && self.changed & ADDRESS_REGISTERS[usize::from(byte & 7)] != 0
        {
            self.idle(1);
        }
        let disp = match ea.disp {
            Disp16::None => 0,
            Disp16::Byte => self.fetch_signed(),
            Disp16::Word => self.fetch16(),
        };
        let r = &self.cpu.regs.gpr;
        let offset = ea.offset(r[gpr::BX], r[gpr::BP], r[gpr::SI], r[gpr::DI], disp);
        let seg = if ea.stack { Seg::Ss } else { Seg::Ds };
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

    /// A transfer empties the prefetch queue. Its last clocks,
    /// [`TRANSFER_CLOCKS`], are part of the count of the instruction.
    fn jump(&mut self, ip: u16) {
        self.cpu.regs.ip = ip;
        let cs = self.cpu.regs.seg(Seg::Cs);
        self.clocks += TRANSFER_CLOCKS + self.cpu.queue.restart(self.bus, cs, ip);
    }

    fn jump_far(&mut self, segment: u16, ip: u16) {
        self.cpu.regs.set_seg(Seg::Cs, segment);
        self.jump(ip);
    }

    /// Interrupt entry: push flags, `CS` and `IP`, clear `IF` and `TF`, load
    /// the far pointer at `vector * 4` \[3]. The mode flag is set \[9].
    fn enter(&mut self, vector: u8) {
        const ACCESSES: u32 = 5;
        self.cpu.halted = false;
        self.cpu.repeat_length = 0;
        self.idle(INTERRUPT_ENTRY_CLOCKS - ACCESSES - TRANSFER_CLOCKS);
        let flags = self.cpu.regs.flags;
        let cs = self.cpu.regs.seg(Seg::Cs);
        let ip = self.cpu.regs.ip;
        self.push(flags);
        self.cpu.regs.set_flag(IF | TF, false);
        self.cpu.regs.set_flag(MD, true);
        self.push(cs);
        self.push(ip);
        let table = u32::from(vector) * 4;
        let ip = self.access(|bus, clock| bus.read_word(table, clock));
        let segment = self.access(|bus, clock| bus.read_word(table + 2, clock));
        self.jump_far(segment, ip);
    }

    /// Load the flag word from the stack. Turning `IF` or `TF` on puts the
    /// interrupt it allows off by one instruction \[3]\[9].
    fn pop_flags(&mut self) {
        let before = self.cpu.regs.flags;
        let value = self.pop();
        self.cpu.regs.set_flags(value);
        let raised = self.cpu.regs.flags & !before;
        self.defer |= raised & (IF | TF) != 0;
        self.defer_trap |= raised & TF != 0;
    }

    /// Address operand of the instructions that need one: `LEA`, `LDS`,
    /// `LES`, `BOUND` and the far forms of `0xFF`. The manuals do not define their
    /// register encodings; the chip still forms an address, from another set
    /// of register pairs. `test-measured` for `LEA`, `LDS` and `LES` \[6]\[9]
    /// (U-4361).
    fn pointer(&self, place: Place) -> (Seg, u16) {
        let index = match place {
            Place::Mem(seg, offset) => return (seg, offset),
            Place::Reg(index) => index,
        };
        let (a, b, seg) = match index {
            0 => (gpr::BX, gpr::AX, Seg::Ds),
            1 => (gpr::BX, gpr::CX, Seg::Ds),
            2 => (gpr::BP, gpr::DX, Seg::Ss),
            3 => (gpr::BP, gpr::BX, Seg::Ss),
            4 => (gpr::SP, gpr::SI, Seg::Ds),
            5 => (gpr::BP, gpr::DI, Seg::Ds),
            6 => (gpr::BP, gpr::SI, Seg::Ss),
            _ => (gpr::BX, gpr::DI, Seg::Ds),
        };
        let r = &self.cpu.regs.gpr;
        (self.seg.unwrap_or(seg), r[a].wrapping_add(r[b]))
    }

    /// Read a far pointer: offset word, then segment word.
    fn read_far(&mut self, place: Place) -> (u16, u16) {
        let (seg, offset) = self.pointer(place);
        let ip = self.read16(seg, offset);
        (self.read16(seg, offset.wrapping_add(2)), ip)
    }

    /// Flags after a multiply. Carry and overflow tell whether the high half
    /// is used; the manuals leave the others undefined and \[9] clears them,
    /// the zero flag apart.
    fn multiply_flags(&mut self, spill: bool, zero: bool) {
        self.cpu.multiply_carry = spill;
        self.cpu.regs.set_flag(AF | PF | SF, false);
        self.cpu.regs.set_flag(CF | OF, spill);
        self.cpu.regs.set_flag(ZF, zero);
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

    /// Conditional short jump: `clocks`, and three more when taken. A taken one
    /// reads its displacement one clock later.
    fn branch(&mut self, clocks: u32, taken: bool) {
        self.idle(clocks + u32::from(taken));
        let target = self.fetch_signed();
        if taken {
            let ip = self.cpu.regs.ip.wrapping_add(target);
            self.jump(ip);
        }
    }

    /// Execute one opcode. Returns the vector when the instruction ended in
    /// an exception.
    fn execute(&mut self, opcode: u8, start: u16) -> Option<u8> {
        let wide = opcode & 1 != 0;
        match opcode {
            // ADD OR ADC SBB AND SUB XOR CMP: rm,reg / reg,rm / acc,imm.
            0x00..=0x3f if opcode & 7 < 6 => {
                let op = opcode >> 3;
                self.idle(1);
                match opcode & 6 {
                    0 => {
                        let m = self.modrm();
                        let a = self.get(m.place, wide);
                        let b = self.reg(m.reg, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set(m.place, value, wide);
                        }
                    }
                    2 => {
                        let m = self.modrm();
                        let a = self.reg(m.reg, wide);
                        let b = self.get(m.place, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set_reg(m.reg, value, wide);
                        }
                    }
                    _ => {
                        let b = self.immediate(wide);
                        let a = self.reg(0, wide);
                        let (value, store) = alu::binary(&mut self.cpu.regs, op, a, b, wide);
                        if store {
                            self.set_reg(0, value, wide);
                        }
                    }
                }
            }
            // PUSH segment.
            0x06 | 0x0e | 0x16 | 0x1e => {
                let value = self.cpu.regs.seg(Seg::from_bits(opcode >> 3));
                self.idle(1);
                self.push(value);
            }
            // POP segment. A load of SS delays interrupts by one instruction.
            0x07 | 0x17 | 0x1f => {
                let seg = Seg::from_bits(opcode >> 3);
                self.idle(2);
                let value = self.pop();
                self.cpu.regs.set_seg(seg, value);
                self.load_stack_segment(seg);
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
                self.set_reg(index, value, true);
                self.idle(1);
            }
            // PUSH register. PUSH SP stores the decremented value, the 80186
            // rule \[1]\[9].
            0x50..=0x57 => {
                let index = opcode & 7;
                let value = if usize::from(index) == gpr::SP {
                    self.cpu.regs.gpr[gpr::SP].wrapping_sub(2)
                } else {
                    self.cpu.regs.reg16(index)
                };
                self.push(value);
            }
            0x58..=0x5f => {
                let value = self.pop();
                self.set_reg(opcode & 7, value, true);
            }
            // PUSHA: AX CX DX BX, the original SP, BP SI DI.
            0x60 => {
                self.idle(1);
                let saved = self.cpu.regs.gpr;
                for value in saved {
                    self.push(value);
                }
            }
            // POPA: DI SI BP, a discarded word, BX DX CX AX.
            0x61 => {
                self.idle(1);
                for index in (0..8u8).rev() {
                    let value = self.pop();
                    if usize::from(index) != gpr::SP {
                        self.cpu.regs.set_reg16(index, value);
                    }
                }
            }
            // BOUND: exception 5 when the register is outside the signed pair.
            0x62 => {
                self.idle(12);
                let m = self.modrm();
                // The undefined register encoding forms an address too: \[7]
                // times `BOUND DX, DI` inside the pair at `BX + DI` (U-4361).
                let (high, low) = self.read_far(m.place);
                let (low, high) = (low as i16, high as i16);
                let value = self.cpu.regs.reg16(m.reg) as i16;
                if !(low..=high).contains(&value) {
                    self.idle(3);
                    self.enter(5);
                    return Some(5);
                }
            }
            0x68 => {
                let value = self.fetch16();
                self.push(value);
            }
            0x6a => {
                let value = self.fetch_signed();
                self.push(value);
            }
            // IMUL reg, rm, imm.
            0x69 | 0x6b => {
                self.idle(3);
                let m = self.modrm();
                let operand = if opcode == 0x69 {
                    self.fetch16()
                } else {
                    self.fetch_signed()
                };
                let a = self.get(m.place, true) as i16;
                let b = operand as i16;
                let product = i32::from(a) * i32::from(b);
                self.multiply_flags(product != i32::from(product as i16), true);
                self.set_reg(m.reg, product as u16, true);
            }
            0x6c..=0x6f | 0xa4..=0xa7 | 0xaa..=0xaf => self.string(opcode, start),
            0x70..=0x7f => {
                let taken = self.condition(opcode & 0x0f);
                self.branch(1, taken);
            }
            // Group 1: operation by the register field, immediate operand.
            // 0x82 is the same as 0x80.
            0x80..=0x83 => {
                self.idle(1);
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
            }
            0x84 | 0x85 => {
                self.idle(1);
                let m = self.modrm();
                let a = self.get(m.place, wide);
                let b = self.reg(m.reg, wide);
                alu::logic(&mut self.cpu.regs, a & b, wide);
            }
            0x86 | 0x87 => {
                self.idle(3);
                let m = self.modrm();
                let a = self.get(m.place, wide);
                let b = self.reg(m.reg, wide);
                self.set(m.place, b, wide);
                self.set_reg(m.reg, a, wide);
            }
            0x88 | 0x89 => {
                let m = self.modrm();
                if matches!(m.place, Place::Reg(_)) {
                    self.idle(1);
                }
                let value = self.reg(m.reg, wide);
                self.set(m.place, value, wide);
            }
            0x8a | 0x8b => {
                let m = self.modrm();
                if matches!(m.place, Place::Reg(_)) {
                    self.idle(1);
                }
                let value = self.get(m.place, wide);
                self.set_reg(m.reg, value, wide);
            }
            0x8c => {
                self.idle(1);
                let m = self.modrm();
                if matches!(m.place, Place::Mem(..)) {
                    self.idle(1);
                }
                let value = self.cpu.regs.seg(Seg::from_bits(m.reg));
                self.set(m.place, value, true);
            }
            // LEA.
            0x8d => {
                self.idle(1);
                // It does not wait for a register changed just before \[7].
                self.changed = 0;
                let m = self.modrm_pair(1);
                let (_, offset) = self.pointer(m.place);
                self.set_reg(m.reg, offset, true);
            }
            0x8e => {
                self.idle(2);
                let m = self.modrm();
                let value = self.get(m.place, true);
                let seg = Seg::from_bits(m.reg);
                self.cpu.regs.set_seg(seg, value);
                self.load_stack_segment(seg);
            }
            0x8f => {
                let m = self.modrm_pair(1);
                if matches!(m.place, Place::Mem(..)) {
                    self.idle(1);
                }
                let value = self.pop();
                self.set(m.place, value, true);
            }
            0x90 => self.idle(1),
            0x91..=0x97 => {
                let index = opcode & 7;
                let value = self.cpu.regs.reg16(index);
                let ax = self.cpu.regs.gpr[gpr::AX];
                self.set_reg(index, ax, true);
                self.cpu.regs.gpr[gpr::AX] = value;
                self.idle(3);
            }
            // CBW.
            0x98 => {
                let value = self.cpu.regs.reg8(0) as i8 as u16;
                self.cpu.regs.gpr[gpr::AX] = value;
                self.idle(1);
            }
            // CWD.
            0x99 => {
                let negative = self.cpu.regs.gpr[gpr::AX] & 0x8000 != 0;
                self.cpu.regs.gpr[gpr::DX] = if negative { 0xffff } else { 0 };
                self.idle(1);
            }
            0x9a => {
                let ip = self.fetch16();
                let segment = self.fetch16();
                let cs = self.cpu.regs.seg(Seg::Cs);
                let ret = self.cpu.regs.ip;
                self.push(cs);
                self.push(ret);
                self.idle(5);
                self.jump_far(segment, ip);
            }
            // WAIT: the poll input is tied, so it always completes \[4].
            0x9b => self.idle(10),
            0x9c => {
                let flags = self.cpu.regs.flags;
                self.idle(1);
                self.push(flags);
            }
            0x9d => {
                self.idle(2);
                self.pop_flags();
            }
            // SAHF.
            0x9e => {
                let ah = u16::from(self.cpu.regs.reg8(4));
                let flags = (self.cpu.regs.flags & 0xff00) | ah;
                self.cpu.regs.set_flags(flags);
                self.idle(4);
            }
            // LAHF.
            0x9f => {
                let low = self.cpu.regs.flags as u8;
                self.cpu.regs.set_reg8(4, low);
                self.idle(2);
            }
            // MOV between the accumulator and a direct address.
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
            }
            0xa8 | 0xa9 => {
                self.idle(1);
                let b = self.immediate(wide);
                let a = self.reg(0, wide);
                alu::logic(&mut self.cpu.regs, a & b, wide);
            }
            0xb0..=0xb7 => {
                let value = u16::from(self.fetch8());
                self.set_reg(opcode & 7, value, false);
                self.idle(1);
            }
            0xb8..=0xbf => {
                let value = self.fetch16();
                self.set_reg(opcode & 7, value, true);
                self.idle(1);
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
                self.idle(if single { 1 } else { 3 });
                let count = count & SHIFT_COUNT_MASK;
                let value = alu::shift(&mut self.cpu.regs, m.reg, value, count, wide);
                self.set(m.place, value, wide);
            }
            0xc2 | 0xc3 => {
                self.idle(3);
                let extra = if opcode == 0xc2 { self.fetch16() } else { 0 };
                let ip = self.pop();
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_add(extra);
                self.cpu.regs.gpr[gpr::SP] = sp;
                self.jump(ip);
            }
            // LES / LDS.
            0xc4 | 0xc5 => {
                self.idle(4);
                let m = self.modrm_pair(1);
                let (segment, value) = self.read_far(m.place);
                self.set_reg(m.reg, value, true);
                let target = if opcode == 0xc4 { Seg::Es } else { Seg::Ds };
                self.cpu.regs.set_seg(target, segment);
            }
            0xc6 | 0xc7 => {
                let m = self.modrm();
                if matches!(m.place, Place::Reg(_)) {
                    self.idle(1);
                }
                let value = self.immediate(wide);
                self.set(m.place, value, wide);
            }
            // ENTER.
            0xc8 => {
                self.idle(7);
                let size = self.fetch16();
                let level = self.fetch8() & 0x1f;
                let bp = self.cpu.regs.gpr[gpr::BP];
                self.push(bp);
                let frame = self.cpu.regs.gpr[gpr::SP];
                if level > 0 {
                    self.idle(if level == 1 { 5 } else { 10 });
                    let mut link = bp;
                    for _ in 1..level {
                        self.idle(2);
                        link = link.wrapping_sub(2);
                        let value = self.read16(Seg::Ss, link);
                        self.push(value);
                    }
                    self.push(frame);
                }
                self.cpu.regs.gpr[gpr::BP] = frame;
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_sub(size);
                self.cpu.regs.gpr[gpr::SP] = sp;
            }
            // LEAVE.
            0xc9 => {
                self.idle(2);
                let bp = self.cpu.regs.gpr[gpr::BP];
                self.cpu.regs.gpr[gpr::SP] = bp;
                let value = self.pop();
                self.cpu.regs.gpr[gpr::BP] = value;
            }
            0xca | 0xcb => {
                self.idle(if opcode == 0xca { 5 } else { 4 });
                let extra = if opcode == 0xca { self.fetch16() } else { 0 };
                let ip = self.pop();
                let segment = self.pop();
                let sp = self.cpu.regs.gpr[gpr::SP].wrapping_add(extra);
                self.cpu.regs.gpr[gpr::SP] = sp;
                self.jump_far(segment, ip);
            }
            0xcc => {
                self.idle(5);
                self.enter(3);
            }
            0xcd => {
                self.idle(6);
                let vector = self.fetch8();
                self.enter(vector);
            }
            0xce => {
                self.idle(6);
                if self.cpu.regs.flag(OF) {
                    self.idle(3);
                    self.enter(4);
                }
            }
            // IRET.
            0xcf => {
                self.idle(5);
                let ip = self.pop();
                let segment = self.pop();
                self.pop_flags();
                self.jump_far(segment, ip);
            }
            // AAM: divide AL by the operand; a zero operand is a divide error.
            0xd4 => {
                self.idle(12);
                let base = self.fetch8();
                let al = self.cpu.regs.reg8(0);
                // Undefined flags as \[9] has them (U-4372).
                self.cpu.regs.set_flag(AF | CF | OF, false);
                if base == 0 {
                    self.cpu.regs.set_flag(PF | SF, false);
                    self.cpu.regs.set_flag(ZF, al < 0x40);
                    self.cpu.regs.set_flag(CF | OF, self.cpu.multiply_carry);
                    return Some(self.divide_error());
                }
                self.idle(4);
                self.cpu.regs.set_reg8(4, al / base);
                self.cpu.regs.set_reg8(0, al % base);
                alu::set_szp(&mut self.cpu.regs, u32::from(al % base), false);
            }
            // AAD: AL = AH * operand + AL, AH = 0. Using the operand rather
            // than a fixed ten is the 80186 rule (`inferred` from \[1]).
            0xd5 => {
                self.idle(6);
                let base = self.fetch8();
                let ah = self.cpu.regs.reg8(4);
                let al = self.cpu.regs.reg8(0);
                let product = u16::from(ah.wrapping_mul(base));
                let value = alu::add(&mut self.cpu.regs, u16::from(al), product, false, false);
                self.cpu.regs.gpr[gpr::AX] = value;
            }
            // SALC: AL = 0xFF when the carry is set, else 0 \[1].
            0xd6 => {
                let value = if self.cpu.regs.flag(CF) { 0xff } else { 0 };
                self.cpu.regs.set_reg8(0, value);
                self.idle(SALC_CLOCKS);
            }
            // XLAT.
            0xd7 => {
                self.idle(4);
                let al = u16::from(self.cpu.regs.reg8(0));
                let offset = self.cpu.regs.gpr[gpr::BX].wrapping_add(al);
                let value = self.read8(self.seg.unwrap_or(Seg::Ds), offset);
                self.cpu.regs.set_reg8(0, value);
            }
            // Coprocessor escapes: no operation \[3], always two bytes long;
            // a displacement is not consumed \[9] (U-4361).
            0xd8..=0xdf => {
                self.idle(UNLISTED_CLOCKS);
                self.fetch8();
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
                self.branch(if opcode == 0xe2 { 2 } else { 3 }, taken);
            }
            // JCXZ.
            0xe3 => {
                let taken = self.cpu.regs.gpr[gpr::CX] == 0;
                self.branch(1, taken);
            }
            0xe4 | 0xe5 => {
                let port = u16::from(self.fetch8());
                self.idle(5);
                let value = self.port_read(port, wide);
                self.set_reg(0, value, wide);
                self.idle(1);
            }
            0xe6 | 0xe7 => {
                let port = u16::from(self.fetch8());
                self.idle(6);
                let value = self.reg(0, wide);
                self.port_write(port, value, wide);
            }
            // The calls take one clock less than in \[4], as in \[9]. The
            // programs of \[7] get it back waiting for the queue at the target.
            0xe8 => {
                self.idle(1);
                let offset = self.fetch16();
                let ret = self.cpu.regs.ip;
                self.push(ret);
                self.jump(ret.wrapping_add(offset));
            }
            0xe9 => {
                self.idle(2);
                let offset = self.fetch16();
                let ip = self.cpu.regs.ip.wrapping_add(offset);
                self.jump(ip);
            }
            0xea => {
                self.idle(5);
                let ip = self.fetch16();
                let segment = self.fetch16();
                self.jump_far(segment, ip);
            }
            0xeb => {
                self.branch(1, true);
            }
            0xec | 0xed => {
                self.idle(3);
                let port = self.cpu.regs.gpr[gpr::DX];
                let value = self.port_read(port, wide);
                self.set_reg(0, value, wide);
                self.idle(1);
            }
            0xee | 0xef => {
                self.idle(4);
                let port = self.cpu.regs.gpr[gpr::DX];
                let value = self.reg(0, wide);
                self.port_write(port, value, wide);
            }
            0xf4 => {
                self.cpu.halted = true;
                self.idle(12);
            }
            0xf5 => {
                let carry = self.cpu.regs.flag(CF);
                self.cpu.regs.set_flag(CF, !carry);
                self.idle(4);
            }
            0xf6 | 0xf7 => return self.group3(wide),
            0xf8 | 0xf9 => {
                self.cpu.regs.set_flag(CF, wide);
                self.idle(4);
            }
            // CLI, STI. STI delays interrupts by one instruction when it
            // turns them on \[3].
            0xfa | 0xfb => {
                self.defer |= wide && !self.cpu.regs.flag(IF);
                self.cpu.regs.set_flag(IF, wide);
                self.idle(4);
            }
            0xfc | 0xfd => {
                self.cpu.regs.set_flag(DF, wide);
                self.idle(4);
            }
            0xfe | 0xff => self.group45(wide),
            // Undefined opcodes act as no-operations \[3]\[6]: 0x0F,
            // 0x63-0x67 and 0xF1. One byte is consumed \[9] (U-4361).
            _ => self.idle(UNLISTED_CLOCKS),
        }
        None
    }

    /// `DAA` (`subtract` false) and `DAS`: documented 8086 rules. The
    /// overflow flag is undefined in the manuals; it is set when one of the
    /// two steps overflows as a signed byte \[9] (U-4372).
    fn decimal_adjust(&mut self, subtract: bool) {
        let al = self.cpu.regs.reg8(0);
        let low = al & 0x0f > 9 || self.cpu.regs.flag(AF);
        let high = al > 0x99 || self.cpu.regs.flag(CF);
        let mut value = al as i8;
        let mut overflow = false;
        for (step, applies) in [(0x06, low), (0x60, high)] {
            if applies {
                let (next, signed) = if subtract {
                    value.overflowing_sub(step)
                } else {
                    value.overflowing_add(step)
                };
                value = next;
                overflow |= signed;
            }
        }
        let value = value as u8;
        self.cpu.regs.set_reg8(0, value);
        self.cpu.regs.set_flag(OF, overflow);
        self.cpu.regs.set_flag(AF, low);
        self.cpu.regs.set_flag(CF, high);
        alu::set_szp(&mut self.cpu.regs, u32::from(value), false);
        self.idle(if subtract { 11 } else { 10 });
    }

    /// `AAA` (`subtract` false) and `AAS`: documented 8086 rules. Sign, zero,
    /// parity and overflow are undefined in the manuals and follow \[9]: they
    /// tell only whether the adjustment took place (U-4372).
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
        self.cpu.regs.set_flag(AF | CF | ZF, adjust);
        self.cpu.regs.set_flag(SF, !adjust);
        self.cpu.regs.set_flag(PF, true);
        self.cpu.regs.set_flag(OF, false);
        self.idle(9);
    }

    /// Group 3 (`0xF6`, `0xF7`): `TEST`, an undefined encoding, `NOT`, `NEG`,
    /// `MUL`, `IMUL`, `DIV`, `IDIV` by the register field.
    fn group3(&mut self, wide: bool) -> Option<u8> {
        let m = self.modrm();
        let value = self.get(m.place, wide);
        self.idle(1);
        match m.reg {
            0 => {
                let b = self.immediate(wide);
                alu::logic(&mut self.cpu.regs, value & b, wide);
            }
            // Undefined: no operation, and no immediate \[9] (U-4361).
            1 => {}
            2 => {
                let mask = alu::mask(wide) as u16;
                self.set(m.place, !value & mask, wide);
            }
            3 => {
                let result = alu::sub(&mut self.cpu.regs, 0, value, false, wide);
                self.set(m.place, result, wide);
            }
            4 => {
                // Unsigned multiply. The zero flag is cleared on ASWAN and set
                // on SPHINX \[6].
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
                self.idle(2);
                self.multiply_flags(high, self.cpu.chip == Chip::Sphinx);
            }
            5 => {
                // Signed multiply. The zero flag is set on every chip \[9].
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
                self.idle(2);
                self.multiply_flags(spill, true);
            }
            signed => {
                // Divide.
                // A divisor of zero is found before the division starts \[9].
                let signed = signed == 7;
                // One clock has passed above.
                self.idle(match (signed, wide) {
                    (false, _) if value == 0 => 11,
                    (true, _) if value == 0 => 14,
                    (false, false) => 14,
                    (false, true) => 22,
                    (true, false) => 16,
                    (true, true) => 23,
                });
                let done = if signed {
                    self.divide_signed(value, wide)
                } else {
                    self.divide_unsigned(value, wide)
                };
                if !done {
                    return Some(self.divide_error());
                }
            }
        }
        None
    }

    /// Enter vector 0 and return it. The saved address is the next
    /// instruction, the 8086 and V30 rule.
    fn divide_error(&mut self) -> u8 {
        self.enter(0);
        0
    }

    /// The accumulator pair a divide starts from.
    fn dividend(&self, wide: bool) -> u32 {
        let ax = u32::from(self.cpu.regs.gpr[gpr::AX]);
        if wide {
            u32::from(self.cpu.regs.gpr[gpr::DX]) << 16 | ax
        } else {
            ax
        }
    }

    fn set_quotient(&mut self, quotient: u16, remainder: u16, wide: bool) {
        if wide {
            self.cpu.regs.gpr[gpr::AX] = quotient;
            self.cpu.regs.gpr[gpr::DX] = remainder;
        } else {
            self.cpu.regs.set_reg8(0, quotient as u8);
            self.cpu.regs.set_reg8(4, remainder as u8);
        }
    }

    /// `DIV`. Returns false on a divide error. All flags are undefined in the
    /// manuals and follow \[9]: a byte divide shows the carry of the last
    /// multiply, and the zero flag, kept on an error, tells an exact division
    /// with an odd quotient (U-4372).
    fn divide_unsigned(&mut self, divisor: u16, wide: bool) -> bool {
        let latch = !wide && self.cpu.multiply_carry;
        self.cpu.regs.set_flag(AF | PF | SF, false);
        self.cpu.regs.set_flag(CF | OF, latch);
        if divisor == 0 {
            return false;
        }
        let (dividend, divisor) = (self.dividend(wide), u32::from(divisor));
        let (quotient, remainder) = (dividend / divisor, dividend % divisor);
        if quotient > alu::mask(wide) {
            return false;
        }
        self.set_quotient(quotient as u16, remainder as u16, wide);
        let exact = remainder == 0 && quotient & 1 != 0;
        self.cpu.regs.set_flag(ZF, exact);
        true
    }

    /// `IDIV`. Returns false on a divide error. The most negative quotient is
    /// one: the accepted range is symmetric. Flags, all undefined in the
    /// manuals, and the case of the most negative dividend follow \[9]
    /// (U-4372).
    fn divide_signed(&mut self, divisor: u16, wide: bool) -> bool {
        let latch = !wide && self.cpu.multiply_carry;
        self.cpu.regs.set_flag(AF | PF | SF, false);
        self.cpu.regs.set_flag(CF | OF, latch);
        let (dividend, divisor, limit) = if wide {
            (
                i64::from(self.dividend(true) as i32),
                i64::from(divisor as i16),
                i64::from(i16::MAX),
            )
        } else {
            (
                i64::from(self.dividend(false) as i16),
                i64::from(divisor as u8 as i8),
                i64::from(i8::MAX),
            )
        };
        if divisor == 0 {
            // The most negative dividend over zero raises no error.
            let lowest = if wide {
                i64::from(i32::MIN)
            } else {
                i64::from(i16::MIN)
            };
            if dividend != lowest {
                return false;
            }
            if wide {
                self.set_quotient(0x8001, 0, true);
                self.cpu.regs.set_flag(ZF, true);
            } else {
                self.set_quotient(0x81, 0, false);
                self.cpu.regs.set_flag(CF | OF | ZF, false);
                self.cpu.regs.set_flag(PF | SF, true);
            }
            return true;
        }
        let (quotient, remainder) = (dividend / divisor, dividend % divisor);
        if !(-limit..=limit).contains(&quotient) {
            return false;
        }
        self.set_quotient(quotient as u16, remainder as u16, wide);
        if wide {
            let exact = remainder == 0 && quotient & 1 != 0;
            self.cpu.regs.set_flag(ZF, exact);
        } else {
            self.cpu.regs.set_flag(CF | OF, false);
            alu::set_szp(&mut self.cpu.regs, quotient as u32, false);
        }
        true
    }

    /// A load of `SS` puts every interrupt off by one instruction \[3].
    fn load_stack_segment(&mut self, seg: Seg) {
        self.defer |= seg == Seg::Ss;
        self.defer_trap |= seg == Seg::Ss;
    }

    /// Groups 4 and 5 (`0xFE`, `0xFF`): `INC`, `DEC`, `CALL`, `CALL` far,
    /// `JMP`, `JMP` far, `PUSH`. Only the first two have a byte form; the
    /// others, undefined under `0xFE`, act on words there too \[9] (U-4361).
    fn group45(&mut self, wide: bool) {
        let m = self.modrm();
        let memory = matches!(m.place, Place::Mem(..));
        match m.reg {
            0 | 1 => {
                let value = self.get(m.place, wide);
                self.idle(1);
                let value = alu::step(&mut self.cpu.regs, value, m.reg == 1, wide);
                self.set(m.place, value, wide);
            }
            2 => {
                self.idle(1);
                let target = self.get(m.place, true);
                let ret = self.cpu.regs.ip;
                self.push(ret);
                self.jump(target);
            }
            3 => {
                let cs = self.cpu.regs.seg(Seg::Cs);
                let ret = self.cpu.regs.ip;
                self.push(cs);
                self.push(ret);
                let (segment, ip) = self.read_far(m.place);
                self.idle(5);
                self.jump_far(segment, ip);
            }
            4 => {
                self.idle(if memory { 3 } else { 2 });
                let target = self.get(m.place, true);
                self.jump(target);
            }
            5 => {
                self.idle(6);
                let (segment, ip) = self.read_far(m.place);
                self.jump_far(segment, ip);
            }
            6 => {
                let value = self.get(m.place, true);
                self.push(value);
            }
            // Undefined: no operation \[9] (U-4361).
            _ => self.idle(UNLISTED_CLOCKS),
        }
    }

    /// One element of a string instruction. With a repeat prefix the count in
    /// `CX` is checked first and `IP` is put back to `start` while elements
    /// remain, so interrupts are taken between elements. The counts of a
    /// single element are those of \[4], the ones under a repeat prefix are
    /// `test-measured` \[7] (U-4374).
    fn string(&mut self, opcode: u8, start: u16) {
        let wide = opcode & 1 != 0;
        let repeated = self.rep != Rep::None;
        if repeated && !self.resumed {
            self.idle(REPEAT_SETUP_CLOCKS);
        }
        if repeated && self.cpu.regs.gpr[gpr::CX] == 0 {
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
        let (mut from_source, mut to_target, mut compare) = (false, false, false);
        match opcode & 0xfe {
            // INS.
            0x6c => {
                self.idle(if repeated { 4 } else { 3 });
                let value = self.port_read(dx, wide);
                self.write(Seg::Es, di, value, wide);
                to_target = true;
            }
            // OUTS.
            0x6e => {
                self.idle(if repeated { 4 } else { 3 });
                let value = self.read(source, si, wide);
                self.port_write(dx, value, wide);
                from_source = true;
            }
            // MOVS.
            0xa4 => {
                self.idle(if repeated { 5 } else { 3 });
                let value = self.read(source, si, wide);
                self.write(Seg::Es, di, value, wide);
                from_source = true;
                to_target = true;
            }
            // CMPS.
            0xa6 => {
                self.idle(if repeated { 8 } else { 4 });
                let a = self.read(source, si, wide);
                let b = self.read(Seg::Es, di, wide);
                alu::sub(&mut self.cpu.regs, a, b, false, wide);
                from_source = true;
                to_target = true;
                compare = true;
            }
            // STOS.
            0xaa => {
                self.idle(if repeated { 5 } else { 2 });
                let value = self.reg(0, wide);
                self.write(Seg::Es, di, value, wide);
                to_target = true;
            }
            // LODS.
            0xac => {
                self.idle(if repeated { 5 } else { 2 });
                let value = self.read(source, si, wide);
                self.set_reg(0, value, wide);
                from_source = true;
            }
            // SCAS.
            _ => {
                self.idle(if repeated { 8 } else { 3 });
                let a = self.reg(0, wide);
                let b = self.read(Seg::Es, di, wide);
                alu::sub(&mut self.cpu.regs, a, b, false, wide);
                to_target = true;
                compare = true;
            }
        }
        if from_source {
            self.cpu.regs.gpr[gpr::SI] = si.wrapping_add(delta);
        }
        if to_target {
            self.cpu.regs.gpr[gpr::DI] = di.wrapping_add(delta);
        }
        if repeated {
            let cx = self.cpu.regs.gpr[gpr::CX].wrapping_sub(1);
            self.cpu.regs.gpr[gpr::CX] = cx;
            let matched = self.cpu.regs.flag(ZF) == (self.rep == Rep::Equal);
            if cx != 0 && (!compare || matched) {
                self.cpu.repeat_length = self.cpu.regs.ip.wrapping_sub(start);
                self.cpu.repeat_opcode = opcode;
                self.cpu.repeat_prefixes = self.seg.map_or(0, |seg| 4 | seg as u8)
                    | if self.rep == Rep::Equal { 8 } else { 0 };
                self.cpu.regs.ip = start;
            }
        }
    }
}
