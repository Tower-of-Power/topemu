// SPDX-License-Identifier: MPL-2.0
//! Architectural interpreter for the Jaguar Play timing spike.
//!
//! ISA and register semantics come from the parent module specification.
//! Each instruction retires atomically and debits a clock cost. Load issue
//! and writeback are serialized, so one load-use clock is charged on every
//! load. DIV and MMULT are fully serialized. A taken branch and its delay
//! slot occupy one board timestamp. Prefetch and outstanding producers
//! belong to Exact. On entry, fetched words can be discarded once every
//! issued continuation has drained. The adjacent external-load WAW case
//! (note 10) is an atomic pair with the load's result winning.
//!
//! The board owns external wait costs, device synchronization, SRAM
//! mirroring, and the lifetime of a turn. No Play latch is serialized.

use super::Cpu;
use crate::alu;
use crate::decode::{Decoded, Op, decode, signed};
use crate::state::{ADDRESS, IMASK, Memory, NO_REG, ResultLatch, STEP};
use crate::{Kind, Variant, Width};

/// A board access issued during one architectural retirement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlayAccess {
    pub variant: Variant,
    pub kind: Kind,
    pub width: Width,
    pub address: u32,
    pub data: u64,
    pub local_device: bool,
}

/// Board data in the low bits and its cost in RISC clocks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlayReply {
    pub data: u64,
    pub clocks: u64,
}

/// Memory and device effects for the instruction interpreter.
pub trait PlayMemory {
    fn transfer(&mut self, source: &mut Cpu, access: PlayAccess) -> PlayReply;

    /// A side-effect-free view of external instruction memory. A real
    /// fetch is still charged when the instruction starts.
    fn peek_code(&self, _address: u32) -> Option<u16> {
        None
    }

    /// Whether this operand uses ordinary memory and can stay in a turn.
    fn quiet_operand(&self, _address: u32, _width: Width, _kind: Kind) -> bool {
        false
    }

    /// Local device reads that stay constant through this actor budget.
    fn stable_local_read(&self, _address: u32, _width: Width) -> bool {
        false
    }

    /// Sufficient board state to prove that a read-only iteration has the
    /// same cost and final effects when repeated. No stamp while waits vary.
    fn repeat_stamp(&self, _clock: u64) -> Option<[Option<u32>; 2]> {
        None
    }

    /// A native row written by the core. The board may mirror it for saves.
    fn sram_write(&mut self, _address: u32, _value: u32) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlayStep {
    Retired { clocks: u64 },
    Stopped,
    ExactPipeline,
}

/// Derived Play decode entries. The raw word is checked on every hit,
/// including after a host write, self-modifying store or state restore.
pub struct PlayCache {
    entries: [Option<(Variant, u16, Decoded)>; 128],
}

impl Default for PlayCache {
    fn default() -> Self {
        Self {
            entries: [None; 128],
        }
    }
}

impl PlayCache {
    fn decode(&mut self, variant: Variant, pc: u32, word: u16) -> Decoded {
        let entry = &mut self.entries[(pc as usize >> 1) & 127];
        if let Some((chip, raw, inst)) = *entry
            && chip == variant
            && raw == word
        {
            return inst;
        }
        let inst = decode(variant, word);
        *entry = Some((variant, word, inst));
        inst
    }
}

struct Retired {
    clocks: u64,
    branch: Option<(u32, u64)>,
    external_load: Option<u8>,
}

struct WaitLoop {
    start: u64,
    branch: u32,
    target: u32,
    regs: [[u32; 32]; 2],
    flags: u32,
    acc: i64,
    remainder: u32,
    high_data: u32,
    matrix_address: u32,
    old_bank: Option<u8>,
    mac_chain: bool,
    rows: [Option<u32>; 2],
}

impl WaitLoop {
    fn new(cpu: &Cpu, branch: u32, rows: [Option<u32>; 2]) -> Self {
        let s = &cpu.st;
        Self {
            start: s.now,
            branch,
            target: s.pc,
            regs: s.regs,
            flags: s.flags,
            acc: s.acc,
            remainder: s.remain,
            high_data: s.hidata,
            matrix_address: s.mtxa,
            old_bank: s.old_bank,
            mac_chain: s.mac_chain,
            rows,
        }
    }

    fn repeats(&self, cpu: &Cpu, branch: u32, rows: [Option<u32>; 2]) -> bool {
        let s = &cpu.st;
        self.branch == branch
            && self.target == s.pc
            && self.rows == rows
            && self.flags == s.flags
            && self.acc == s.acc
            && self.remainder == s.remain
            && self.high_data == s.hidata
            && self.matrix_address == s.mtxa
            && self.old_bank == s.old_bank
            && self.mac_chain == s.mac_chain
            && self.regs == s.regs
    }
}

impl Cpu {
    /// Whether Play can start without discarding issued pipeline work.
    #[must_use]
    pub fn play_ready(&self) -> bool {
        self.st.ctrl & STEP == 0
            && self.st.redirect.is_none()
            && self.st.immediate.is_none()
            && self.st.results.iter().all(Option::is_none)
            && self.st.divider.is_none()
            && self.st.matrix.is_none()
            && self.st.local.is_none()
            && self.st.external.iter().all(Option::is_none)
            && self.st.gateway.is_none()
    }

    /// Rebase a drained core to the board's absolute instruction clock.
    /// A later frontier already charged by an instruction stays in place.
    pub fn align_play_clock(&mut self, clock: u64) {
        debug_assert!(self.play_ready());
        self.st.now = self.st.now.max(clock);
    }

    /// Retire an instruction, taken branch pair, or interrupt entry. Board
    /// callbacks in the group occur at the issue timestamp. The caller must
    /// choose an issue timestamp at or before its guest-anchored turn end.
    pub fn play_step(&mut self, bus: &mut impl PlayMemory) -> PlayStep {
        if !self.play_ready() {
            return PlayStep::ExactPipeline;
        }
        if !self.running() {
            return PlayStep::Stopped;
        }
        if self.st.words_ready != 0 || self.st.refill != 0 {
            self.flush_fetch(self.pc());
            self.st.refill = 0;
        }
        let clocks = if let Some(source) = self.interrupt_source() {
            self.play_irq(bus, source)
        } else {
            let at = self.pc();
            let (word, fetch) = self.play_fetch(bus, at);
            let inst = decode(self.variant(), word);
            fetch.saturating_add(self.play_instruction(bus, at, inst, None))
        };
        self.st.now = self.st.now.saturating_add(clocks);
        PlayStep::Retired { clocks }
    }

    /// Retire straight-line and branch groups until the next sync point.
    /// The caller handles the instruction at the returned clock if it is
    /// earlier than the requested end. No device callbacks occur in this run.
    pub fn play_run(&mut self, until: u64, cache: &mut PlayCache, bus: &mut impl PlayMemory) {
        if !self.running()
            || !self.play_ready()
            || self.interrupt_source().is_some()
            || self.st.cpu_irq
        {
            return;
        }
        if self.st.words_ready != 0 || self.st.refill != 0 {
            self.flush_fetch(self.pc());
            self.st.refill = 0;
        }
        let mut repeat: Option<WaitLoop> = None;
        while self.st.now < until {
            let pc = self.pc();
            let Some(word) = self.peek_play_code(bus, pc) else {
                break;
            };
            let inst = cache.decode(self.variant(), pc, word);
            if !self.quiet_instruction(bus, pc, inst) {
                break;
            }
            let slot =
                if matches!(inst.op, Op::Jump | Op::Jr) && alu::condition(inst.b, self.flags()) {
                    let slot_pc = pc.wrapping_add(2) & ADDRESS;
                    let Some(raw) = self.peek_play_code(bus, slot_pc) else {
                        break;
                    };
                    let slot = cache.decode(self.variant(), slot_pc, raw);
                    if self.st.old_bank.is_some() || !self.quiet_instruction(bus, slot_pc, slot) {
                        break;
                    }
                    Some(slot)
                } else {
                    None
                };
            let fetch = if self.own_sram(pc) {
                0
            } else {
                self.play_fetch(bus, pc).1
            };
            let writes = is_store(inst.op) || slot.is_some_and(|inst| is_store(inst.op));
            if writes {
                repeat = None;
            }
            let cost = self.play_instruction(bus, pc, inst, slot);
            self.st.now = self.st.now.saturating_add(fetch.saturating_add(cost));
            if slot.is_some()
                && self.pc() <= pc
                && let Some(rows) = bus.repeat_stamp(self.now())
            {
                if let Some(head) = &repeat
                    && head.repeats(self, pc, rows)
                {
                    let iteration = self.now() - head.start;
                    self.st.now += (until.saturating_sub(self.now()) / iteration) * iteration;
                    repeat = None;
                } else {
                    repeat = Some(WaitLoop::new(self, pc, rows));
                }
            }
        }
    }

    fn play_instruction(
        &mut self,
        bus: &mut impl PlayMemory,
        pc: u32,
        inst: Decoded,
        cached_slot: Option<Decoded>,
    ) -> u64 {
        let retired = self.play_execute(bus, pc, inst, false);
        if let Some((target, refill)) = retired.branch {
            let slot = self.pc();
            let (inst, fee) = if let Some(inst) = cached_slot {
                let fee = if self.own_sram(slot) {
                    0
                } else {
                    self.play_fetch(bus, slot).1
                };
                (inst, fee)
            } else {
                let (word, fee) = self.play_fetch(bus, slot);
                (decode(self.variant(), word), fee)
            };
            let result = self.play_execute(bus, slot, inst, true);
            self.st.pc = target & ADDRESS & !1;
            return retired
                .clocks
                .saturating_add(fee)
                .saturating_add(result.clocks)
                .saturating_add(refill);
        }
        retired.clocks.saturating_add(
            retired
                .external_load
                .map_or(0, |reg| self.play_overwrite(bus, reg)),
        )
    }

    fn peek_play_code(&self, bus: &impl PlayMemory, pc: u32) -> Option<u16> {
        let address = self.debug_fetch_address(pc);
        if self.own_sram(address) {
            let row = self.read_local(address)?.to_be_bytes();
            let half = (address & 2) as usize;
            Some(u16::from_be_bytes([row[half], row[half + 1]]))
        } else {
            bus.peek_code(address)
        }
    }

    fn quiet_instruction(&self, bus: &impl PlayMemory, pc: u32, inst: Decoded) -> bool {
        match inst.op {
            Op::Movei => [2, 4].into_iter().all(|d| {
                self.peek_play_code(bus, pc.wrapping_add(d) & ADDRESS)
                    .is_some()
            }),
            Op::Loadb
            | Op::Loadw
            | Op::Load
            | Op::Loadp
            | Op::Load14
            | Op::Load15
            | Op::Load14q
            | Op::Load15q
            | Op::Storeb
            | Op::Storew
            | Op::Store
            | Op::Storep
            | Op::Store14
            | Op::Store15
            | Op::Store14q
            | Op::Store15q => {
                let bank = self.active_bank() << 5;
                let register = bank | inst.b;
                let s = self.register(bank | inst.a);
                let d = self.register(register);
                let result = ResultLatch {
                    pc,
                    register,
                    ..ResultLatch::default()
                };
                self.memory_for(inst, s, d, result, false)
                    .is_some_and(|(m, _)| {
                        self.own_sram(m.address)
                            || (m.kind == Kind::Read
                                && self.local_device(m.address)
                                && bus.stable_local_read(m.address, m.width))
                            || (!self.local_device(m.address)
                            && self.control_offset(m.address).is_none()
                            && bus.quiet_operand(m.address, m.width, m.kind)
                            // An adjacent WAW MOVEI can need two literal
                            // fetches past the end of SRAM.
                            && (!self.own_sram(pc.wrapping_add(2) & ADDRESS)
                                || self.own_sram(pc.wrapping_add(6) & ADDRESS)))
                    })
            }
            _ => true,
        }
    }

    fn play_fetch(&mut self, bus: &mut impl PlayMemory, pc: u32) -> (u16, u64) {
        let address = self.debug_fetch_address(pc);
        if self.own_sram(address) {
            let row = self.read_local(address).unwrap_or_default().to_be_bytes();
            let half = (address & 2) as usize;
            (u16::from_be_bytes([row[half], row[half + 1]]), 0)
        } else {
            let access = PlayAccess {
                variant: self.variant(),
                kind: Kind::Fetch,
                width: Width::Word,
                address,
                data: 0,
                local_device: false,
            };
            let reply = bus.transfer(self, access);
            let [a, b, ..] = reply.data.to_le_bytes();
            (u16::from_le_bytes([a, b]), reply.clocks)
        }
    }

    fn play_execute(
        &mut self,
        bus: &mut impl PlayMemory,
        pc: u32,
        inst: Decoded,
        slot: bool,
    ) -> Retired {
        let bank = self.active_bank() << 5;
        let s = self.register(
            if inst.op == Op::Movefa {
                bank ^ 32
            } else {
                bank
            } | inst.a,
        );
        let reg = bank | inst.b;
        let d = self.register(reg);
        self.st.pc = pc.wrapping_add(2) & ADDRESS;
        self.st.old_bank = None;
        self.st.mac_chain = inst.op == Op::Imultn || (inst.op == Op::Imacn && self.st.mac_chain);
        let mut retired = Retired {
            clocks: instruction_cost(inst.op),
            branch: None,
            external_load: None,
        };
        if let Some(value) = alu::execute(inst, s, d, self.st.flags, self.st.modulo, self.st.acc) {
            if inst.op == Op::Imultn {
                self.st.acc = i64::from(alu::product(s, d));
            }
            self.st.flags = (self.st.flags & !u32::from(value.mask)) | u32::from(value.flags);
            if value.write {
                self.play_write(reg, value.value);
            }
        } else if let Some((memory, _)) = self.memory_for(
            inst,
            s,
            d,
            ResultLatch {
                pc,
                register: reg,
                ..ResultLatch::default()
            },
            slot,
        ) {
            let (data, fee, external) = self.play_memory(bus, memory);
            retired.clocks = retired.clocks.saturating_add(fee);
            if memory.kind == Kind::Read {
                let [lo0, lo1, lo2, lo3, hi0, hi1, hi2, hi3] = data.to_le_bytes();
                if memory.width == Width::Phrase {
                    self.st.hidata = u32::from_le_bytes([hi0, hi1, hi2, hi3]);
                }
                self.play_write(reg, u32::from_le_bytes([lo0, lo1, lo2, lo3]));
                retired.external_load = (external && !slot).then_some(reg);
            }
        } else {
            self.play_control(bus, inst, reg, [s, d], slot, &mut retired);
        }
        retired
    }

    fn play_control(
        &mut self,
        bus: &mut impl PlayMemory,
        inst: Decoded,
        reg: u8,
        operands: [u32; 2],
        slot: bool,
        retired: &mut Retired,
    ) {
        let [s, d] = operands;
        let pc = self.pc().wrapping_sub(2) & ADDRESS;
        match inst.op {
            Op::Move | Op::Movefa => self.play_write(reg, s),
            Op::Moveta => self.play_write(reg ^ 32, s),
            Op::Moveq => self.play_write(reg, u32::from(inst.a)),
            Op::Movepc => self.play_write(reg, pc),
            Op::Movei => {
                let (low, a) = self.play_fetch(bus, self.pc());
                let (high, b) = self.play_fetch(bus, self.pc().wrapping_add(2) & ADDRESS);
                self.st.pc = pc.wrapping_add(6) & ADDRESS;
                self.play_write(reg, u32::from(low) | (u32::from(high) << 16));
                retired.clocks = retired.clocks.saturating_add(a).saturating_add(b);
            }
            Op::Resmac => self.play_write(reg, low_word(self.st.acc)),
            Op::Imacn => {
                let shift = if self.variant() == Variant::Dsp {
                    24
                } else {
                    32
                };
                self.st.acc = ((self.st.acc + i64::from(alu::product(s, d))) << shift) >> shift;
            }
            Op::Div => {
                let mut divider = self.new_divide(ResultLatch::default(), s, d);
                Self::divide_bits(&mut divider, 32);
                self.st.remain = low_word(divider.work);
                self.play_write(reg, divider.shift);
            }
            Op::Mmult => retired.clocks = self.play_matrix(inst.a, reg),
            Op::Jump | Op::Jr if !slot && alu::condition(inst.b, self.flags()) => {
                retired.branch = Some(if inst.op == Op::Jr {
                    (self.pc().wrapping_add_signed(2 * signed(inst.a)), 3)
                } else {
                    (s, 2)
                });
            }
            _ => {}
        }
    }

    fn play_write(&mut self, physical: u8, value: u32) {
        self.set_register(physical >> 5, physical & 31, value);
    }

    fn play_overwrite(&mut self, bus: &mut impl PlayMemory, reg: u8) -> u64 {
        let pc = self.pc();
        if !self.own_sram(pc) {
            return 0;
        }
        let (word, _) = self.play_fetch(bus, pc);
        let inst = decode(self.variant(), word);
        let bank = self.active_bank() << 5;
        if bank | inst.b != reg
            || !matches!(
                inst.op,
                Op::Resmac
                    | Op::Move
                    | Op::Moveq
                    | Op::Movefa
                    | Op::Movei
                    | Op::Movepc
                    | Op::Mtoi
                    | Op::Normi
            )
            || (matches!(inst.op, Op::Move | Op::Mtoi | Op::Normi) && inst.a == inst.b)
        {
            return 0;
        }
        let value = self.register(reg);
        let retired = self.play_execute(bus, pc, inst, false);
        self.play_write(reg, value);
        retired.clocks
    }

    fn play_matrix(&mut self, first_coefficient: u8, reg: u8) -> u64 {
        let count = self.st.mtxc.to_le_bytes()[0] & 15;
        let stride = if self.st.mtxc & 16 == 0 {
            4
        } else {
            u32::from(count) * 4
        };
        let mut value = 0_i32;
        for index in 0..count {
            let bytes = self
                .register(32 | ((first_coefficient + index / 2) & 31))
                .to_le_bytes();
            let half = usize::from(index & 1) * 2;
            let coefficient = i16::from_le_bytes([bytes[half], bytes[half + 1]]);
            let [a, b, ..] = self
                .read_local(self.variant().sram_base() + self.st.mtxa)
                .unwrap_or_default()
                .to_le_bytes();
            let operand = i16::from_le_bytes([a, b]);
            value = value.wrapping_add(i32::from(coefficient) * i32::from(operand));
            self.st.mtxa = (self.st.mtxa + stride) & 0x0ffc;
        }
        let value = u32::from_ne_bytes(value.to_ne_bytes());
        self.st.flags = (self.st.flags & !u32::from(alu::ZN)) | u32::from(alu::zn(value));
        self.play_write(reg, value);
        3 + u64::from(count) * 2
    }

    fn play_irq(&mut self, bus: &mut impl PlayMemory, source: u8) -> u64 {
        let sp = self.register(31).wrapping_sub(4);
        let vector = self.variant().sram_base() + u32::from(source) * 16;
        let memory = self.normalize(
            Memory {
                pc: self.pc(),
                address: sp,
                width: Width::Long,
                kind: Kind::Write,
                register: NO_REG,
                data: u64::from(self.pc().wrapping_sub(2)),
                irq_stack: true,
                ..Memory::default()
            },
            false,
        );
        self.st.flags |= IMASK;
        self.set_register(0, 31, sp);
        self.set_register(0, 30, vector);
        self.st.pc = vector;
        let (_, fee, _) = self.play_memory(bus, memory);
        5_u64.saturating_add(fee)
    }

    fn play_memory(&mut self, bus: &mut impl PlayMemory, memory: Memory) -> (u64, u64, bool) {
        let own = self.own_sram(memory.address);
        if own || self.control_offset(memory.address).is_some() {
            let data = self.service_local(memory);
            if own && memory.kind == Kind::Write {
                self.play_mirror(bus, memory.address);
                if memory.width == Width::Phrase {
                    self.play_mirror(bus, memory.address + 4);
                }
            }
            return (data, 0, false);
        }
        let local_device = self.local_device(memory.address);
        let access = PlayAccess {
            variant: self.variant(),
            kind: memory.kind,
            width: memory.width,
            address: memory.address,
            data: memory.data,
            local_device,
        };
        let reply = bus.transfer(self, access);
        let mask = match memory.width {
            Width::Byte => 0xff,
            Width::Word => 0xffff,
            Width::Long => 0xffff_ffff,
            Width::Phrase => u64::MAX,
        };
        (reply.data & mask, reply.clocks, !local_device)
    }

    fn play_mirror(&self, bus: &mut impl PlayMemory, address: u32) {
        if let Some(value) = self.read_local(address) {
            bus.sram_write(address, value);
        }
    }
}

const fn is_store(op: Op) -> bool {
    matches!(
        op,
        Op::Store
            | Op::Storeb
            | Op::Storew
            | Op::Storep
            | Op::Store14
            | Op::Store15
            | Op::Store14q
            | Op::Store15q
    )
}

fn low_word(value: i64) -> u32 {
    let [a, b, c, d, ..] = value.to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

const fn instruction_cost(op: Op) -> u64 {
    match op {
        Op::Div => 18,
        Op::Load14 | Op::Load15 | Op::Load14q | Op::Load15q => 5,
        Op::Store14 | Op::Store15 | Op::Store14q | Op::Store15q => 4,
        Op::Load | Op::Loadb | Op::Loadw | Op::Loadp | Op::Movei => 3,
        Op::Store | Op::Storeb | Op::Storew | Op::Storep => 2,
        _ => 1,
    }
}
