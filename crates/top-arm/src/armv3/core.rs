// SPDX-License-Identifier: MPL-2.0
//! ARM60 architectural banks, pipeline and bus continuation (`ARMv3` notes 6–13).
//!
//! A posted transfer keeps its request edge and retry token. A granted transfer
//! keeps its next sample/result edge. An inline completion may leave a sample
//! outstanding. All three entry points use the same execution handlers.

use top_bus::{
    Access, AsyncIn, Bus, CycleKind, CycleReq, CycleStatus, Finish, Limit, Master, MasterId,
    ProbeEvent, Received, SampleAt, Stop,
};
use top_state::{MemBlock, Pod, StateError, Stateful};
use top_time::Time;

use super::{Arm60Pins, Arm60Width, Armv3Class, arm60_cycle_req, arm60_meta, class_of};
use crate::{Cycle, Dir, Kind, Lines};

pub(super) const N: u32 = 1 << 31;
pub(super) const Z: u32 = 1 << 30;
pub(super) const C: u32 = 1 << 29;
pub(super) const V: u32 = 1 << 28;
pub(super) const I: u32 = 1 << 7;
pub(super) const F: u32 = 1 << 6;
pub(super) const FLAGS: u32 = N | Z | C | V;
pub(super) const PC26: u32 = 0x03FF_FFFC;

/// Bits implemented in CPSR and SPSR.
pub const PSR_MASK: u32 = 0xF000_00DF;

/// ARM60 mode bits, including the four legacy 26-bit modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Arm60Mode {
    Usr26 = 0x00,
    Fiq26 = 0x01,
    Irq26 = 0x02,
    Svc26 = 0x03,
    Usr32 = 0x10,
    Fiq32 = 0x11,
    Irq32 = 0x12,
    Svc32 = 0x13,
    Abt32 = 0x17,
    Und32 = 0x1B,
}
impl Arm60Mode {
    /// Decode the low five status bits.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Option<Self> {
        match bits & 0x1F {
            0x00 => Some(Self::Usr26),
            0x01 => Some(Self::Fiq26),
            0x02 => Some(Self::Irq26),
            0x03 => Some(Self::Svc26),
            0x10 => Some(Self::Usr32),
            0x11 => Some(Self::Fiq32),
            0x12 => Some(Self::Irq32),
            0x13 => Some(Self::Svc32),
            0x17 => Some(Self::Abt32),
            0x1B => Some(Self::Und32),
            _ => None,
        }
    }

    /// Whether R15 includes status bits.
    #[must_use]
    pub const fn is_26bit(self) -> bool {
        (self as u8) < 0x10
    }

    /// Whether data accesses and PSR writes are unprivileged.
    #[must_use]
    pub const fn is_user(self) -> bool {
        matches!(self, Self::Usr26 | Self::Usr32)
    }

    /// R13/R14 bank index, shared by corresponding 26-bit and 32-bit modes.
    #[must_use]
    pub const fn bank_slot(self) -> usize {
        match self {
            Self::Usr26 | Self::Usr32 => 0,
            Self::Fiq26 | Self::Fiq32 => 1,
            Self::Irq26 | Self::Irq32 => 2,
            Self::Svc26 | Self::Svc32 => 3,
            Self::Abt32 => 4,
            Self::Und32 => 5,
        }
    }

    /// SPSR index in FIQ, SVC, ABT, IRQ, UND order.
    #[must_use]
    pub const fn spsr_slot(self) -> Option<usize> {
        match self {
            Self::Fiq32 => Some(0),
            Self::Svc32 => Some(1),
            Self::Abt32 => Some(2),
            Self::Irq32 => Some(3),
            Self::Und32 => Some(4),
            _ => None,
        }
    }
}

/// Static board configuration for an ARM60 instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arm60Config {
    pub pins: Arm60Pins,
    pub master: MasterId,
    /// Charge the extra absent-coprocessor/undefined handshake cycle (U-1018).
    pub undef_handshake_i: bool,
}
impl Arm60Config {
    /// Retail 3DO straps, with the three-cycle undefined trap baseline.
    #[must_use]
    pub const fn tdo_retail(master: MasterId) -> Self {
        Self {
            pins: Arm60Pins::TDO_RETAIL,
            master,
            undef_handshake_i: false,
        }
    }

    /// Little-endian, 32-bit ARM60 configuration for the ST018.
    #[must_use]
    pub const fn st018(master: MasterId) -> Self {
        Self {
            pins: Arm60Pins {
                big_endian: false,
                prog32: true,
                data32: true,
                late_abort: false,
            },
            master,
            undef_handshake_i: false,
        }
    }
}

/// Receiver records. A nonzero level denotes an asserted input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Arm60Inputs {
    pub reset: AsyncIn,
    pub fiq: Received,
    pub irq: Received,
}

/// ARM60 exception vectors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Arm60Exception {
    Reset = 0x00,
    Undefined = 0x04,
    Swi = 0x08,
    PrefetchAbort = 0x0C,
    DataAbort = 0x10,
    AddressException = 0x14,
    Irq = 0x18,
    Fiq = 0x1C,
}
impl Arm60Exception {
    /// Vector address in low memory.
    #[must_use]
    pub const fn vector(self) -> u32 {
        self as u32
    }

    const fn mode(self, prog32: bool) -> Arm60Mode {
        if prog32 {
            match self {
                Self::Undefined => Arm60Mode::Und32,
                Self::DataAbort | Self::PrefetchAbort => Arm60Mode::Abt32,
                Self::Fiq => Arm60Mode::Fiq32,
                Self::Irq => Arm60Mode::Irq32,
                _ => Arm60Mode::Svc32,
            }
        } else {
            match self {
                Self::Fiq => Arm60Mode::Fiq26,
                Self::Irq => Arm60Mode::Irq26,
                _ => Arm60Mode::Svc26,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(super) enum Stage {
    Boundary = 0,
    Shift = 1,
    Advance = 2,
    Transfer = 3,
    Internal = 4,
    RefillFirst = 5,
    RefillSecond = 6,
    ExceptionLead = 7,
    ResetHeld = 8,
    TrapInternal = 9,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(super) enum Transfer {
    Single = 0,
    SwapRead = 1,
    SwapWrite = 2,
    BlockFirst = 3,
    BlockRest = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(super) struct TransferContext {
    #[id(1)]
    pub(super) addr: u32,
    #[id(2)]
    pub(super) base: u32,
    #[id(3)]
    pub(super) value: u32,
    #[id(4)]
    pub(super) list: u16,
    #[id(5)]
    pub(super) fault: bool,
}
impl TransferContext {
    pub(super) const EMPTY: Self = Self {
        addr: 0,
        base: 0,
        value: 0,
        list: 0,
        fault: false,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Receipt {
    Idle = 0,
    Posted = 1,
    Granted = 2,
    Inline = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum TransferStatus {
    Ok = 0,
    BusError = 1,
    OpenBus = 2,
}

impl TransferStatus {
    const fn from_bus(status: CycleStatus) -> Self {
        match status {
            CycleStatus::Ok => Self::Ok,
            CycleStatus::BusError => Self::BusError,
            CycleStatus::OpenBus => Self::OpenBus,
        }
    }

    const fn to_bus(self) -> CycleStatus {
        match self {
            Self::Ok => CycleStatus::Ok,
            Self::BusError => CycleStatus::BusError,
            Self::OpenBus => CycleStatus::OpenBus,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct TransferResult {
    #[id(1)]
    data: u32,
    #[id(2)]
    status: TransferStatus,
    #[id(3)]
    effect: u64,
    #[id(4)]
    end: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct PendingTransfer {
    #[id(1)]
    receipt: Receipt,
    #[id(2)]
    sample: Option<u64>,
    #[id(3)]
    effect: Option<u64>,
    #[id(4)]
    result: TransferResult,
    #[id(5)]
    sampled: bool,
    #[id(6)]
    before: bool,
    /// Edge of the first request of a posted cycle, kept so that a retry
    /// repeats it. Zero in every other receipt state.
    #[id(7)]
    request_edge: u64,
}
impl PendingTransfer {
    const EMPTY: Self = Self {
        receipt: Receipt::Idle,
        sample: None,
        effect: None,
        result: TransferResult {
            data: 0,
            status: TransferStatus::Ok,
            effect: 0,
            end: 0,
        },
        sampled: false,
        before: false,
        request_edge: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
pub(super) enum Refill {
    Initial = 0,
    Instruction = 1,
    Handler = 2,
}

/// Architectural registers and scalar continuations for all legal cuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Arm60State {
    /// Live registers. R15 is the next fetch address, without packed status.
    #[id(1)]
    pub r: [u32; 16],
    #[id(2)]
    pub cpsr: u32,
    /// Saved status registers in FIQ, SVC, ABT, IRQ, UND order.
    #[id(3)]
    pub spsr: [u32; 5],
    /// Inactive R13/R14 banks in USR, FIQ, IRQ, SVC, ABT, UND order.
    #[id(4)]
    pub bank: [[u32; 2]; 6],
    /// Inactive copy of R8-R12.
    #[id(5)]
    pub fiq_hi: [u32; 5],
    #[id(6)]
    pub pipe: [u32; 2],
    #[id(7)]
    pub pipe_abort: [bool; 2],
    #[id(8)]
    pub(super) stage: Stage,
    #[id(9)]
    pub(super) op: u32,
    #[id(10)]
    pub(super) insn_pc: u32,
    #[id(11)]
    pub(super) transfer: Transfer,
    #[id(12)]
    pub(super) data: TransferContext,
    #[id(13)]
    pub(super) internal: u8,
    #[id(14)]
    pub(super) exception: Arm60Exception,
    #[id(15)]
    pub(super) return_pc: u32,
    #[id(16)]
    pub(super) refill_pc: u32,
    #[id(17)]
    pub(super) refill: Refill,
    #[id(18)]
    now: u64,
    #[id(19)]
    seq: u32,
    #[id(20)]
    pending: PendingTransfer,
    #[id(21)]
    irq_sample: Option<u8>,
    #[id(22)]
    reset_id: u64,
    #[id(23)]
    phase_floor: u64,
    #[id(24)]
    fiq_after_abort: bool,
}

/// Optional instruction hooks for the synchronous bus interface.
pub trait Arm60Observer {
    fn insn(&mut self, _pc: u32, _at: u64) {}
    fn retire(&mut self, _at: u64) {}
    fn exception(&mut self, _vector: u32, _at: u64) {}
}
impl Arm60Observer for () {}

/// A stand-alone ARM60 with one fixed-size continuation.
pub struct Arm60 {
    pub(super) s: Arm60State,
    pub(super) config: Arm60Config,
    permit_26bit: bool,
}

impl Arm60 {
    /// Construct the cold reset state, with the vector refill pending.
    #[must_use]
    pub const fn new(config: Arm60Config) -> Self {
        Self::from_state(config, Self::power_on(config))
    }

    /// Construct the cold reset scalars using the board's program strap.
    #[must_use]
    pub const fn power_on(config: Arm60Config) -> Arm60State {
        let mode = Arm60Exception::Reset.mode(config.pins.prog32);
        Arm60State {
            r: [0; 16],
            cpsr: mode as u32 | I | F,
            spsr: [0; 5],
            bank: [[0; 2]; 6],
            fiq_hi: [0; 5],
            pipe: [0; 2],
            pipe_abort: [false; 2],
            stage: Stage::RefillFirst,
            op: 0,
            insn_pc: 0,
            transfer: Transfer::Single,
            data: TransferContext::EMPTY,
            internal: 0,
            exception: Arm60Exception::Reset,
            return_pc: 0,
            refill_pc: 0,
            refill: Refill::Initial,
            now: 0,
            seq: 0,
            pending: PendingTransfer::EMPTY,
            irq_sample: None,
            reset_id: 0,
            phase_floor: 0,
            fiq_after_abort: false,
        }
    }

    /// Restore scalars of this configuration and the corresponding bus record.
    #[must_use]
    pub const fn from_state(config: Arm60Config, state: Arm60State) -> Self {
        Self {
            s: state,
            config,
            permit_26bit: true,
        }
    }

    /// Restore the ST018 profile, which stays in the 32-bit register modes.
    #[must_use]
    pub const fn from_st018_state(master: MasterId, state: Arm60State) -> Self {
        Self {
            s: state,
            config: Arm60Config::st018(master),
            permit_26bit: false,
        }
    }

    /// Borrow the CPU's scalars at the current cut.
    #[must_use]
    pub const fn state(&self) -> &Arm60State {
        &self.s
    }

    /// Address of the next instruction at a synchronous step boundary,
    /// including the initial reset-vector refill.
    ///
    /// # Panics
    /// Never panics by construction: register 15 is in the fixed register array.
    #[must_use]
    pub const fn synchronous_pc(&self) -> Option<u32> {
        if !matches!(self.s.pending.receipt, Receipt::Idle) {
            return None;
        }
        match (self.s.stage, self.s.refill) {
            (Stage::Boundary, _) => Some(self.pc(self.s.r[15].wrapping_sub(8))),
            (Stage::RefillFirst, Refill::Initial) => Some(self.s.refill_pc),
            _ => None,
        }
    }

    /// Address of the instruction in progress at any cut, or of the next one
    /// between instructions. A branch is in progress until its refill ends.
    /// From the start of an exception entry, this is the handler's vector.
    /// `None` while reset is held.
    ///
    /// # Panics
    /// Never panics by construction: register 15 is in the fixed register array.
    #[inline]
    #[must_use]
    pub const fn current_pc(&self) -> Option<u32> {
        match (self.s.stage, self.s.refill) {
            (Stage::Boundary, _) => Some(self.pc(self.s.r[15].wrapping_sub(8))),
            (Stage::RefillFirst | Stage::RefillSecond, Refill::Initial | Refill::Handler) => {
                Some(self.s.refill_pc)
            }
            (Stage::ExceptionLead, _) => Some(self.s.exception.vector()),
            (Stage::ResetHeld, _) => None,
            _ => Some(self.s.insn_pc),
        }
    }

    /// Return the prefetched instruction at a synchronous boundary.
    ///
    /// # Panics
    /// Never panics by construction: the execution slot is index 0 of a two-word pipeline.
    #[must_use]
    pub const fn synchronous_opcode(&self) -> Option<u32> {
        if matches!(self.s.stage, Stage::Boundary) {
            Some(self.s.pipe[0])
        } else {
            None
        }
    }

    /// Current mode.
    #[must_use]
    pub const fn mode(&self) -> Arm60Mode {
        match Arm60Mode::from_bits(self.s.cpsr) {
            Some(mode) => mode,
            None => Arm60Mode::Svc32,
        }
    }

    /// Read a register from a specified bank. R15 is the raw fetch address.
    /// Returns an empty option for an index above 15.
    #[must_use]
    pub fn reg_in(&self, mode: Arm60Mode, reg: usize) -> Option<u32> {
        let live_fiq = self.mode().bank_slot() == 1;
        let slot = mode.bank_slot();
        match reg {
            8..=12 if live_fiq != (slot == 1) => self.s.fiq_hi.as_slice().get(reg - 8).copied(),
            13..=14 if slot != self.mode().bank_slot() => self
                .s
                .bank
                .as_slice()
                .get(slot)?
                .as_slice()
                .get(reg - 13)
                .copied(),
            _ => self.s.r.as_slice().get(reg).copied(),
        }
    }

    /// Install a new entry address and schedule a refill if no transfer is outstanding.
    #[must_use]
    pub fn jump_to(&mut self, addr: u32) -> bool {
        if self.s.pending.receipt != Receipt::Idle || self.s.stage == Stage::ResetHeld {
            return false;
        }
        self.s.pending = PendingTransfer::EMPTY;
        self.s.irq_sample = None;
        self.s.fiq_after_abort = false;
        self.refill(addr, Refill::Initial);
        true
    }

    /// Install an already fetched instruction pair at an instruction boundary.
    ///
    /// # Panics
    /// Never panics; register index 15 is always within `[u32; 16]`.
    #[must_use]
    pub fn seed_pipeline(&mut self, next_fetch: u32, words: [u32; 2]) -> bool {
        if !self.jump_to(next_fetch) {
            return false;
        }
        self.s.r[15] = self.pc(next_fetch);
        self.s.pipe = words;
        self.s.stage = Stage::Boundary;
        true
    }

    /// Returns `true` when the core sits cleanly at an instruction boundary
    /// with no pending transfer or queued prefetch abort.
    #[must_use]
    pub const fn is_at_boundary(&self) -> bool {
        matches!(self.s.stage, Stage::Boundary)
            && matches!(self.s.pending.receipt, Receipt::Idle)
            && !self.s.pipe_abort[0]
            && !self.s.pipe_abort[1]
    }

    /// Advances internal synchronous-bus bookkeeping after a proved idle-loop
    /// collapse (`cycles` bus cycles and `transfers` bus transfers ending with
    /// a branch `last_op` at `last_insn_pc` back to `target_pc`).
    ///
    /// Returns `false` without mutating state if the core is not cleanly at an
    /// instruction boundary.
    #[must_use]
    pub fn advance_idle_bookkeeping(
        &mut self,
        cycles: u64,
        transfers: u32,
        last_insn_pc: u32,
        last_op: u32,
        target_pc: u32,
    ) -> bool {
        if !self.is_at_boundary() {
            return false;
        }
        if cycles > 0 {
            self.s.now = self.s.now.saturating_add(cycles);
            self.s.phase_floor = self.s.phase_floor.max(self.s.now.saturating_sub(1));
            self.s.seq = self.s.seq.wrapping_add(transfers);
            self.s.insn_pc = self.pc(last_insn_pc);
            self.s.op = last_op;
            self.s.refill_pc = self.pc(target_pc);
            self.s.refill = Refill::Instruction;
        }
        true
    }

    /// `mode().is_26bit()` without decoding the mode.
    pub(super) const fn in_26bit_mode(&self) -> bool {
        self.s.cpsr & 0x1C == 0
    }

    /// `mode().is_user()` without decoding the mode.
    pub(super) const fn in_user_mode(&self) -> bool {
        self.s.cpsr.trailing_zeros() >= 4
    }

    pub(super) const fn pc(&self, addr: u32) -> u32 {
        if self.in_26bit_mode() {
            addr & PC26
        } else {
            addr & !3
        }
    }

    pub(super) const fn pc_at(&self, offset: u32) -> u32 {
        self.pc(self.s.insn_pc.wrapping_add(offset))
    }

    pub(super) fn set_cpsr(&mut self, value: u32) {
        let current = self.mode();
        let next = Arm60Mode::from_bits(value)
            .filter(|mode| self.permit_26bit || !mode.is_26bit())
            .unwrap_or(current);
        let old_slot = current.bank_slot();
        let new_slot = next.bank_slot();
        if old_slot != new_slot {
            self.s.bank[old_slot] = [self.s.r[13], self.s.r[14]];
            [self.s.r[13], self.s.r[14]] = self.s.bank[new_slot];
            if (old_slot == 1) != (new_slot == 1) {
                self.s.r[8..13].swap_with_slice(&mut self.s.fiq_hi);
            }
        }
        self.s.cpsr = (value & (PSR_MASK & !0x1F)) | next as u32;
        self.s.r[15] = self.pc(self.s.r[15]);
    }

    pub(super) const fn packed_pc(&self, addr: u32) -> u32 {
        (self.s.cpsr & FLAGS) | ((self.s.cpsr & (I | F)) << 20) | (addr & PC26) | (self.s.cpsr & 3)
    }

    pub(super) fn refill(&mut self, target: u32, refill: Refill) {
        let target = self.pc(target);
        self.s.r[15] = target;
        self.s.refill_pc = target;
        self.s.pipe = [0; 2];
        self.s.pipe_abort = [false; 2];
        self.s.refill = refill;
        self.s.stage = Stage::RefillFirst;
    }

    fn interrupt(&self, levels: u8) -> Option<Arm60Exception> {
        if levels & 2 != 0 && self.s.cpsr & F == 0 {
            Some(Arm60Exception::Fiq)
        } else if levels & 1 != 0 && self.s.cpsr & I == 0 {
            Some(Arm60Exception::Irq)
        } else {
            None
        }
    }

    fn start_instruction<B: Bus>(&mut self, bus: &mut B, levels: u8, limit: &mut Limit) {
        self.s.insn_pc = self.pc(self.s.r[15].wrapping_sub(8));
        self.s.op = self.s.pipe[0];
        if self.config.pins.effective_fetch_addr(self.s.r[15]).is_err() {
            // Fetch-side Address Exception (PROG32 = 0, unused on 3DO/ST018; U-1022)
            // is taken immediately rather than tagged in the pipeline.
            self.s.stage = Stage::Advance;
            return;
        }
        let latched_fiq = u8::from(::core::mem::take(&mut self.s.fiq_after_abort)) << 1;
        let levels = self.s.irq_sample.take().unwrap_or(levels) | latched_fiq;
        if let Some(exception) = self.interrupt(levels) {
            self.spend(bus, limit, self.s.now);
            bus.interrupt_accepted(
                self.s.now,
                if exception == Arm60Exception::Fiq {
                    2
                } else {
                    1
                },
            );
            self.exception_lead(exception, self.pc_at(4));
            return;
        }
        if self.s.pipe_abort[0] {
            self.exception_lead(Arm60Exception::PrefetchAbort, self.pc_at(4));
            return;
        }
        if B::OBSERVED {
            bus.probe(&ProbeEvent::Insn {
                master: self.config.master,
                pc: self.s.insn_pc,
                at: self.s.now,
            });
        }
        self.s.stage = if class_of(self.s.op) == Armv3Class::DpReg
            && self.s.op & 0x10 != 0
            && self.condition()
        {
            Stage::Shift
        } else {
            Stage::Advance
        };
    }

    fn exception_lead(&mut self, exception: Arm60Exception, return_pc: u32) {
        self.s.exception = exception;
        self.s.return_pc = return_pc;
        self.s.stage = Stage::ExceptionLead;
    }

    pub(super) fn enter_exception(&mut self, exception: Arm60Exception, return_pc: u32) {
        let mode = exception.mode(self.config.pins.prog32);
        let lr = if mode.is_26bit() {
            self.packed_pc(return_pc)
        } else {
            return_pc
        };
        let cpsr = self.s.cpsr;
        self.set_cpsr((cpsr & !0x1F) | mode as u32 | I);
        if matches!(exception, Arm60Exception::Reset | Arm60Exception::Fiq) {
            self.s.cpsr |= F;
        }
        if let Some(slot) = mode.spsr_slot() {
            self.s.spsr[slot] = cpsr;
        }
        self.s.r[14] = lr;
        self.s.exception = exception;
        self.refill(exception.vector(), Refill::Handler);
    }

    pub(super) fn retire<B: Bus>(&mut self, bus: &mut B, commit: u64) {
        self.s.stage = Stage::Boundary;
        bus.instruction_retired(self.s.now);
        bus.boundary(self.config.master, self.s.now, None, commit);
    }

    fn transfer_pins(&self) -> (CycleKind, Arm60Width, Kind, u32, u32, bool) {
        if self.s.stage == Stage::Transfer {
            return self.data_pins();
        }
        let nonseq = self.s.stage == Stage::RefillFirst
            || (self.s.stage == Stage::Advance
                && matches!(class_of(self.s.op), Armv3Class::Single | Armv3Class::Block)
                && self.s.op & (1 << 20) == 0
                && self.condition());
        let kind = if nonseq { Kind::N } else { Kind::S };
        (
            CycleKind::Fetch,
            Arm60Width::Word,
            kind,
            self.s.r[15],
            0,
            !self.in_user_mode(),
        )
    }

    fn probe_after<B: Bus>(&self, bus: &mut B, result: TransferResult) {
        if B::ACCESS_PROBES {
            let (kind, width, _, addr, payload, _) = self.transfer_pins();
            let data = if matches!(kind, CycleKind::Write | CycleKind::RmwWrite) {
                payload
            } else {
                result.data
            };
            bus.completed_probe(
                ProbeEvent::After {
                    master: self.config.master,
                    addr,
                    size: width.to_bus_size(),
                    pc: match self.s.stage {
                        Stage::Advance | Stage::Transfer => Some(self.s.insn_pc),
                        _ => None,
                    },
                    data,
                    kind,
                    at: result.effect,
                },
                result.status.to_bus(),
            );
        }
    }

    fn finish_transfer<B: Bus>(&mut self, bus: &mut B, result: TransferResult) {
        let fetch = self.s.stage != Stage::Transfer;
        self.s.pending = PendingTransfer::EMPTY;
        self.s.seq = self.s.seq.wrapping_add(1);
        self.s.now = result.end.max(self.s.phase_floor);
        // A sample may follow effect; neither observation can be revoked.
        self.s.phase_floor = self.s.phase_floor.max(result.effect);
        let commit = self.s.phase_floor;
        bus.committed(commit);
        let fault = result.status == TransferStatus::BusError;
        if fetch {
            self.finish_fetch(bus, result.data, fault, commit);
        } else {
            self.finish_data(bus, result.data, fault, commit);
        }
    }

    fn finish_fetch<B: Bus>(&mut self, bus: &mut B, data: u32, fault: bool, commit: u64) {
        let fetched = self.s.r[15];
        self.s.r[15] = self.pc(fetched.wrapping_add(4));
        match self.s.stage {
            Stage::Advance => {
                self.s.pipe = [self.s.pipe[1], data];
                self.s.pipe_abort = [self.s.pipe_abort[1], fault];
                self.execute(bus, commit);
            }
            Stage::RefillFirst => {
                self.s.pipe[0] = data;
                self.s.pipe_abort[0] = fault;
                self.s.stage = Stage::RefillSecond;
            }
            Stage::RefillSecond => {
                self.s.pipe[1] = data;
                self.s.pipe_abort[1] = fault;
                match self.s.refill {
                    Refill::Initial => self.s.stage = Stage::Boundary,
                    Refill::Instruction => self.retire(bus, commit),
                    Refill::Handler => {
                        self.s.stage = Stage::Boundary;
                        bus.boundary(
                            self.config.master,
                            self.s.now,
                            Some(self.s.refill_pc),
                            commit,
                        );
                    }
                }
            }
            Stage::ExceptionLead => {
                self.enter_exception(self.s.exception, self.s.return_pc);
            }
            _ => {}
        }
    }

    fn spend<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit, edge: u64) {
        self.s.phase_floor = self.s.phase_floor.max(edge);
        limit.steps -= 1;
        if B::COUNT_STEPS {
            bus.step();
        }
        bus.phase_step(edge);
    }

    fn start_transfer<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit) -> Result<(), Stop> {
        let req = self.request();
        let kind = req.kind;
        let addr = req.addr;
        let fetch = kind == CycleKind::Fetch;
        let address = if fetch {
            self.config.pins.effective_fetch_addr(addr)
        } else {
            self.config.pins.effective_data_addr(addr)
        };
        if address.is_err() {
            self.spend(bus, limit, self.s.now);
            if self.s.stage == Stage::ExceptionLead && self.s.exception == Arm60Exception::Reset {
                self.enter_exception(Arm60Exception::Reset, self.s.return_pc);
            } else {
                let pc = if fetch {
                    self.pc(addr.wrapping_add(8))
                } else {
                    self.pc_at(8)
                };
                self.enter_exception(Arm60Exception::AddressException, pc);
            }
            return Ok(());
        }
        let edge = self.s.now;
        if B::ACCESS_PROBES && !self.s.pending.before {
            bus.probe(&ProbeEvent::Before {
                master: req.master,
                addr,
                kind,
                at: edge,
            });
        }
        self.s.pending.before = true;
        if edge >= bus.until().min(limit.until) {
            return Err(Stop::Bound);
        }
        self.accept_transfer(bus, limit, &req)
    }

    fn request(&self) -> CycleReq {
        let (kind, width, cycle, addr, data, privileged) = self.transfer_pins();
        let edge = if self.s.pending.receipt == Receipt::Posted {
            self.s.pending.request_edge
        } else {
            self.s.now
        };
        arm60_cycle_req(
            self.config.master,
            self.s.seq,
            kind,
            addr,
            width,
            data,
            Time::tdo(edge),
            arm60_meta(cycle, privileged),
        )
    }

    // One body with the bus cycle in it, as the phase path has always had: split
    // into small pieces, each cycle of an exact run costs two more calls.
    #[inline(never)]
    fn accept_transfer<B: Bus>(
        &mut self,
        bus: &mut B,
        limit: &mut Limit,
        req: &CycleReq,
    ) -> Result<(), Stop> {
        let access = bus.cycle(req);
        self.accept_access(bus, limit, req, access)
    }

    #[allow(clippy::inline_always)] // See `accept_transfer`.
    #[inline(always)]
    fn accept_access<B: Bus>(
        &mut self,
        bus: &mut B,
        limit: &mut Limit,
        req: &CycleReq,
        access: Access,
    ) -> Result<(), Stop> {
        match access {
            Access::Posted => {
                self.s.pending.receipt = Receipt::Posted;
                self.s.pending.request_edge = req.request.edge;
                Err(Stop::Blocked)
            }
            Access::Granted(timing) => {
                // The edge of a postponed request is read only while the
                // cycle is posted. A host that postpones the cycle and one
                // that does not must leave the same state at the grant.
                self.s.pending.request_edge = 0;
                self.spend(bus, limit, timing.grant);
                self.s.pending.receipt = Receipt::Granted;
                self.s.pending.effect = timing.effect;
                self.s.pending.sample = sample_edge(timing.sample);
                self.s.now = self.s.now.max(self.transfer_edge(timing.grant));
                Ok(())
            }
            Access::Done(done) => {
                self.s.pending.request_edge = 0;
                self.spend(bus, limit, done.grant);
                self.receive_result(bus, done);
                Ok(())
            }
        }
    }

    fn transfer_edge(&self, fallback: u64) -> u64 {
        match (self.s.pending.sample, self.s.pending.effect) {
            (Some(sample), Some(effect)) if self.s.pending.receipt == Receipt::Granted => {
                sample.min(effect)
            }
            (Some(sample), _) => sample,
            (_, Some(effect)) => effect,
            _ => fallback,
        }
    }

    fn receive_result<B: Bus>(&mut self, bus: &mut B, done: top_bus::Cycle) {
        let result = TransferResult {
            effect: done.effect,
            end: done.end,
            data: done.data,
            status: TransferStatus::from_bus(done.status),
        };
        if !self.s.pending.sampled {
            self.s.pending.sample = match done.sample {
                SampleAt::None => self.s.pending.sample,
                SampleAt::At(at) => Some(at),
                SampleAt::Open => Some(done.effect),
            };
        }
        if self
            .s
            .pending
            .sample
            .is_none_or(|sample| sample >= result.effect)
        {
            self.probe_after(bus, result);
            self.s.phase_floor = self.s.phase_floor.max(result.effect);
        }
        if let Some(sample) = self.s.pending.sample {
            self.s.pending.receipt = Receipt::Inline;
            self.s.pending.effect = None;
            self.s.pending.result = result;
            self.s.now = self.s.phase_floor.max(sample);
        } else {
            self.finish_transfer(bus, result);
        }
    }

    fn finish_pending<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit) -> Result<(), Stop> {
        match bus.finish(self.config.master, self.s.seq) {
            Finish::Done(done) => {
                self.spend(bus, limit, done.effect);
                self.receive_result(bus, done);
                Ok(())
            }
            Finish::Pending if self.s.now >= limit.until.min(bus.until()) => Err(Stop::Bound),
            Finish::Pending => Err(Stop::Blocked),
        }
    }

    fn take_sample<B: Bus>(&mut self, bus: &mut B, inputs: &Arm60Inputs, limit: &mut Limit) {
        let sample = self.s.pending.sample.unwrap_or(self.s.now);
        self.s.irq_sample = Some(levels_at(inputs, sample));
        self.spend(bus, limit, self.s.now);
        self.s.pending.sample = None;
        self.s.pending.sampled = true;
        if self.s.pending.receipt == Receipt::Inline {
            let result = self.s.pending.result;
            if sample < result.effect {
                self.probe_after(bus, result);
            }
            self.finish_transfer(bus, result);
        } else {
            self.s.now = self.s.now.max(self.transfer_edge(self.s.now));
        }
    }

    fn reset_decision<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Arm60Inputs,
        limit: &mut Limit,
        horizon: u64,
    ) -> Option<Result<(), Stop>> {
        let reset = inputs.reset;
        if reset.edge_id != self.s.reset_id
            && (reset.since <= self.s.now
                || self.s.stage == Stage::ResetHeld
                || match self.s.pending.receipt {
                    Receipt::Posted => !bus.granted(self.config.master, self.s.seq),
                    Receipt::Granted => {
                        self.s.pending.effect.is_none() && self.s.pending.sample.is_none()
                    }
                    _ => false,
                })
        {
            let at = if self.s.stage == Stage::ResetHeld {
                self.s.now.max(reset.since)
            } else {
                self.s.phase_floor.max(reset.since)
            };
            if at >= horizon {
                return Some(Err(Stop::Bound));
            }
            self.s.reset_id = reset.edge_id;
            self.spend(bus, limit, at);
            if reset.released.is_some_and(|release| release <= at) {
                bus.dismiss(self.config.master, at);
                self.s.now = self.s.now.max(at);
            } else {
                let free = bus.abandon(self.config.master, at).max(at);
                bus.probe_reset(self.config.master, at, free);
                if self.s.stage != Stage::ResetHeld {
                    self.s.return_pc = self.s.r[15];
                }
                self.s.now = free;
                self.s.seq = self.s.seq.wrapping_add(1);
                self.s.pending = PendingTransfer::EMPTY;
                self.s.irq_sample = None;
                self.s.fiq_after_abort = false;
                self.s.pipe_abort = [false; 2];
                self.s.stage = Stage::ResetHeld;
            }
            return Some(Ok(()));
        }

        if self.s.stage == Stage::ResetHeld {
            let Some(released) = reset.released else {
                return Some(Err(Stop::Dormant));
            };
            let at = self.s.now.max(released);
            if at >= horizon {
                return Some(Err(Stop::Bound));
            }
            self.spend(bus, limit, at);
            self.s.now = at;
            bus.exit_reset(self.config.master, at);
            self.exception_lead(Arm60Exception::Reset, self.s.return_pc);
            return Some(Ok(()));
        }
        None
    }

    fn phase<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Arm60Inputs,
        limit: &mut Limit,
    ) -> Result<(), Stop> {
        let start = self.s.stage;
        self.next_phase(bus, inputs, limit)?;
        self.keep_fault_fiq(start, inputs);
        Ok(())
    }

    /// Latches an FIQ that a fault taken since stage `start` outranked.
    #[inline]
    fn keep_fault_fiq(&mut self, start: Stage, inputs: &Arm60Inputs) {
        if self.s.stage == Stage::RefillFirst
            && start != Stage::RefillFirst
            && self.s.refill == Refill::Handler
            && matches!(
                self.s.exception,
                Arm60Exception::DataAbort | Arm60Exception::AddressException
            )
        {
            // Once the fault wins priority, an enabled FIQ observed on that
            // beat survives the handler refill even if the pin is released.
            let levels = self
                .s
                .irq_sample
                .unwrap_or_else(|| levels_at(inputs, self.s.phase_floor));
            self.s.fiq_after_abort = levels & 2 != 0 && self.s.cpsr & F == 0;
        }
    }

    fn next_phase<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Arm60Inputs,
        limit: &mut Limit,
    ) -> Result<(), Stop> {
        if limit.steps == 0 {
            return Err(Stop::Bound);
        }
        let horizon = limit.until.min(bus.until());
        if let Some(stop) = self.reset_decision(bus, inputs, limit, horizon) {
            return stop;
        }
        let pending = self.s.pending;
        let sample_due = pending.sample.is_some_and(|sample| {
            pending.receipt == Receipt::Inline
                || pending.effect.is_none_or(|effect| sample < effect)
        });
        if pending.receipt == Receipt::Granted
            && !sample_due
            && (pending.effect.is_some() || self.s.now < horizon)
        {
            return self.finish_pending(bus, limit);
        }
        if self.s.now >= horizon {
            if pending.receipt == Receipt::Posted && bus.granted(self.config.master, self.s.seq) {
                let req = self.request();
                return self.accept_transfer(bus, limit, &req);
            }
            return Err(Stop::Bound);
        }
        if sample_due {
            self.take_sample(bus, inputs, limit);
            return Ok(());
        }
        match self.s.stage {
            Stage::Boundary => {
                self.start_instruction(bus, levels_at(inputs, self.s.now), limit);
                Ok(())
            }
            Stage::Shift | Stage::Internal | Stage::TrapInternal => {
                self.spend_internal(bus, limit);
                Ok(())
            }
            _ => self.start_transfer(bus, limit),
        }
    }

    /// Same result as [`Master::run`], for a bus that completes most cycles
    /// inline. Such a cycle is accepted, sampled and finished in one step. A
    /// cycle that the bus grants or posts, a reset and a cycle cut by the
    /// bound go through the phases, which leave the same state at any cut.
    pub fn run_play<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Arm60Inputs,
        mut limit: Limit,
    ) -> Stop {
        loop {
            if !B::ACCESS_PROBES
                && inputs.reset.edge_id == self.s.reset_id
                && self.s.pending == PendingTransfer::EMPTY
                && let Err(stop) = self.run_inline(bus, inputs, &mut limit)
            {
                return stop;
            }
            if let Err(stop) = self.phase(bus, inputs, &mut limit) {
                return stop;
            }
        }
    }

    /// Runs while no transfer is pending. Returns when the next step belongs
    /// to the phases.
    fn run_inline<B: Bus>(
        &mut self,
        bus: &mut B,
        inputs: &Arm60Inputs,
        limit: &mut Limit,
    ) -> Result<(), Stop> {
        // From the later transition on, both pins hold their final level.
        let settled = inputs.fiq.since.max(inputs.irq.since);
        let steady = levels_at(inputs, settled);
        let levels = |at: u64| {
            if at >= settled {
                steady
            } else {
                levels_at(inputs, at)
            }
        };
        // A step spends at most two steps of the budget.
        while limit.steps >= 2 && self.s.now < limit.until.min(bus.until()) {
            let start = self.s.stage;
            match start {
                Stage::Boundary => {
                    self.start_instruction(bus, levels(self.s.now), limit);
                    self.keep_fault_fiq(start, inputs);
                }
                Stage::Shift | Stage::Internal | Stage::TrapInternal => {
                    self.spend_internal(bus, limit);
                }
                Stage::ResetHeld => return Ok(()),
                _ => {
                    let req = self.request();
                    let pins = self.config.pins;
                    let address = if req.kind == CycleKind::Fetch {
                        pins.effective_fetch_addr(req.addr)
                    } else {
                        pins.effective_data_addr(req.addr)
                    };
                    if address.is_err() {
                        return Ok(());
                    }
                    let access = bus.cycle(&req);
                    let done = match access {
                        Access::Done(done)
                            if done.sample == SampleAt::At(done.effect)
                                && done.effect < limit.until.min(bus.until()) =>
                        {
                            done
                        }
                        _ => {
                            self.s.pending.before = true;
                            return self.accept_access(bus, limit, &req, access);
                        }
                    };
                    self.spend(bus, limit, done.grant);
                    self.s.irq_sample = Some(levels(done.effect));
                    self.spend(bus, limit, done.effect);
                    self.finish_transfer(
                        bus,
                        TransferResult {
                            effect: done.effect,
                            end: done.end,
                            data: done.data,
                            status: TransferStatus::from_bus(done.status),
                        },
                    );
                    self.keep_fault_fiq(start, inputs);
                }
            }
        }
        Ok(())
    }

    /// One internal cycle at the current edge.
    fn spend_internal<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit) {
        let edge = self.s.now;
        self.spend(bus, limit, edge);
        self.s.now = edge.saturating_add(u64::from(bus.charge(1)));
        bus.committed(edge);
        self.finish_internal(bus, edge);
    }

    /// Step one instruction or exception entry on a synchronous bus.
    pub fn step_bus<B: crate::Bus>(&mut self, bus: &mut B, lines: Lines) {
        self.step_bus_observed(bus, lines, &mut ());
    }

    /// Step with synchronous instruction, retirement and handler hooks.
    pub fn step_bus_observed<B: crate::Bus, O: Arm60Observer>(
        &mut self,
        bus: &mut B,
        lines: Lines,
        observer: &mut O,
    ) {
        let inputs = Arm60Inputs {
            reset: AsyncIn {
                edge_id: self.s.reset_id,
                ..AsyncIn::default()
            },
            fiq: Received {
                level: u8::from(lines.fiq),
                since: 0,
                edge_id: 0,
            },
            irq: Received {
                level: u8::from(lines.irq),
                since: 0,
                edge_id: 0,
            },
        };
        let mut adapter = Synchronous {
            bus,
            observer,
            boundary: false,
            edge: self.s.now,
            internal_addr: self.s.r[15],
        };
        let mut limit = Limit {
            until: u64::MAX,
            steps: u32::MAX,
        };
        while !adapter.boundary {
            adapter.internal_addr = self.s.r[15];
            adapter.edge = self.s.now;
            if self.phase(&mut adapter, &inputs, &mut limit).is_err() {
                break;
            }
        }
    }

    /// Whether `direct.rs` can run from here: at an instruction boundary that
    /// no phase left anything for, in a 32-bit mode with 32-bit straps.
    pub(super) const fn direct_ready(&self) -> bool {
        matches!(self.s.stage, Stage::Boundary)
            && matches!(self.s.pending.receipt, Receipt::Idle)
            && !self.s.pipe_abort[0]
            && !self.s.pipe_abort[1]
            && self.s.irq_sample.is_none()
            && !self.s.fiq_after_abort
            && self.config.pins.prog32
            && self.config.pins.data32
            && !self.in_26bit_mode()
    }

    /// Whether the next step enters an interrupt.
    pub(super) fn takes_interrupt(&self, lines: Lines) -> bool {
        let levels = (u8::from(lines.fiq) << 1) | u8::from(lines.irq);
        self.interrupt(levels).is_some()
    }

    /// Counts the bus cycles of an instruction that `direct.rs` ran, at least
    /// one.
    pub(super) fn pass(&mut self, clocks: u32, transfers: u32) {
        let last = self.s.now.saturating_add(u64::from(clocks - 1));
        self.s.phase_floor = self.s.phase_floor.max(last);
        self.s.now = last.saturating_add(1);
        self.s.seq = self.s.seq.wrapping_add(transfers);
    }
}

const fn sample_edge(sample: SampleAt) -> Option<u64> {
    match sample {
        SampleAt::At(at) => Some(at),
        SampleAt::None | SampleAt::Open => None,
    }
}

fn levels_at(inputs: &Arm60Inputs, at: u64) -> u8 {
    // Received is the current transition. Before its edge a binary pin held the opposite level.
    let asserted = |pin: Received| (pin.level != 0) ^ (at < pin.since);
    (u8::from(asserted(inputs.fiq)) << 1) | u8::from(asserted(inputs.irq))
}

impl Master for Arm60 {
    type Inputs = Arm60Inputs;

    fn now(&self) -> u64 {
        self.s.now
    }

    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs, mut limit: Limit) -> Stop {
        loop {
            if let Err(stop) = self.phase(bus, inputs, &mut limit) {
                return stop;
            }
        }
    }

    fn skip_to(&mut self, edge: u64) {
        if self.s.stage == Stage::ResetHeld {
            self.s.now = self.s.now.max(edge);
        }
    }
}

impl Stateful for Arm60 {
    type Scalars = Arm60State;
    type Config = Arm60Config;

    const CHUNK: [u8; 4] = *b"AR60";
    const VERSION: u16 = 1;

    fn config(&self) -> &Self::Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Self::Scalars) {
        *out = self.s;
    }

    fn load_scalars(&mut self, src: &Self::Scalars) {
        self.s = *src;
    }

    fn validate(s: &Self::Scalars, _: &Self::Config) -> Result<(), StateError> {
        let bus_stage = matches!(
            s.stage,
            Stage::Advance
                | Stage::Transfer
                | Stage::RefillFirst
                | Stage::RefillSecond
                | Stage::ExceptionLead
        );
        if Arm60Mode::from_bits(s.cpsr).is_none()
            || s.cpsr & !PSR_MASK != 0
            || s.r[15] & 3 != 0
            || (s.cpsr & 0x10 == 0 && s.r[15] & !PC26 != 0)
            || s.spsr.iter().any(|psr| psr & !PSR_MASK != 0)
            || s.internal > 16
            || (s.stage == Stage::Internal && s.internal == 0)
            || (s.stage == Stage::Transfer
                && matches!(s.transfer, Transfer::BlockFirst | Transfer::BlockRest)
                && s.data.list == 0)
            || (!bus_stage && s.pending != PendingTransfer::EMPTY)
            || (s.pending.receipt == Receipt::Inline && s.pending.sample.is_none())
            || s.irq_sample.is_some_and(|levels| levels > 3)
            || s.phase_floor > s.now
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<G: FnMut(&MemBlock)>(&self, _: G) {}
    fn blocks_mut<G: FnMut(&mut MemBlock)>(&mut self, _: G) {}
}

struct Synchronous<'a, B, O> {
    bus: &'a mut B,
    observer: &'a mut O,
    boundary: bool,
    edge: u64,
    internal_addr: u32,
}

impl<B: crate::Bus, O: Arm60Observer> Bus for Synchronous<'_, B, O> {
    const OBSERVED: bool = true;
    const ACCESS_PROBES: bool = false;

    fn cycle(&mut self, req: &CycleReq) -> Access {
        let cycle = Cycle {
            kind: if req.fc & 1 == 0 { Kind::N } else { Kind::S },
            address: req.addr,
            size: if req.size == top_bus::Size::Byte {
                crate::Size::Byte
            } else {
                crate::Size::Word
            },
            dir: if matches!(req.kind, CycleKind::Write | CycleKind::RmwWrite) {
                Dir::Write
            } else {
                Dir::Read
            },
            fetch: req.kind == CycleKind::Fetch,
            lock: matches!(req.kind, CycleKind::RmwRead | CycleKind::RmwWrite),
        };
        let (data, fault) = self.bus.cycle_checked(cycle, req.data);
        Access::Done(top_bus::Cycle {
            grant: self.edge,
            effect: self.edge,
            end: self.edge.saturating_add(1),
            sample: SampleAt::None,
            data,
            status: if fault {
                CycleStatus::BusError
            } else {
                CycleStatus::Ok
            },
        })
    }

    fn charge(&mut self, _: u16) -> u32 {
        self.bus.cycle(
            Cycle {
                kind: Kind::I,
                address: self.internal_addr,
                size: crate::Size::Word,
                dir: Dir::Read,
                fetch: false,
                lock: false,
            },
            0,
        );
        1
    }

    fn until(&self) -> u64 {
        u64::MAX
    }
    fn finish(&mut self, _: MasterId, _: u32) -> Finish {
        Finish::Pending
    }
    fn granted(&self, _: MasterId, _: u32) -> bool {
        false
    }
    fn abandon(&mut self, _: MasterId, at: u64) -> u64 {
        at
    }
    fn dismiss(&mut self, _: MasterId, _: u64) {}

    fn boundary(&mut self, _: MasterId, at: u64, handler: Option<u32>, _: u64) {
        self.boundary = true;
        if let Some(vector) = handler {
            self.observer.exception(vector, at);
        } else {
            self.observer.retire(at);
        }
    }

    fn probe(&mut self, event: &ProbeEvent) {
        if Self::OBSERVED {
            if let ProbeEvent::Insn { pc, at, .. } = *event {
                self.observer.insn(pc, at);
            }
        }
    }
}
