// SPDX-License-Identifier: MPL-2.0
//! GBA ARM7TDMI execution on the shared cycle bus.
//!
//! The hardware contract is [GBA-1 through GBA-7](crate::armv4t). The board
//! supplies little-endian, right-justified reads, owns waits and arbitration,
//! and supplies the already propagated IRQ input before the instruction edge.
//! A machine checkpoint pairs CPU scalars with the board's transaction record.

mod arm;
mod memory;
mod thumb;

use top_bus::arm::{
    ArmCycleKind, ArmDebugContext, ArmDebugEvent, ArmInternalStep, ArmInternalWork, ArmMeta,
    arm_cycle_req,
};
use top_bus::{
    Access, Bus, Cycle, CycleKind, CycleReq, Finish, Limit, Master, MasterId, ProbeEvent, Received,
    Size, Stop,
};
use top_state::{MemBlock, Pod, StateError, Stateful, pod_enum};
use top_time::{DomainId, Time};

use crate::cpu::{BIT_I, BIT_T, Cpu, Exception, Mode, State};

/// Fixed CPU identity. One absolute bus edge is one GBA master clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaConfig {
    pub master: MasterId,
    pub domain: DomainId,
}

/// CPU-side input after the interrupt controller's propagation delay.
/// Bound a run at new transitions and pass the refreshed input on resumption.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GbaInputs {
    pub irq: Received,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    Boundary,
    Lead,
    Data,
    Internal,
    RefillFirst,
    RefillSecond,
}
pod_enum!(Phase: u8 { Boundary = 0, Lead = 1, Data = 2, Internal = 3, RefillFirst = 4, RefillSecond = 5 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Receipt {
    #[default]
    Start,
    Posted,
    Granted,
}
pod_enum!(Receipt: u8 { Start = 0, Posted = 1, Granted = 2 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Refill {
    Initial,
    Branch,
    Exception,
    Interrupt,
}
pod_enum!(Refill: u8 { Initial = 0, Branch = 1, Exception = 2, Interrupt = 3 });

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
enum Body {
    #[default]
    None,
    ArmShift,
    Result,
    MultiplyLong,
    Load,
    Store,
    SwapRead,
    SwapWrite,
    Block,
    SignedStore,
    SignedStoreTail,
}
pod_enum!(Body: u8 {
    None = 0, ArmShift = 1, Result = 2, MultiplyLong = 3, Load = 4, Store = 5,
    SwapRead = 6, SwapWrite = 7, Block = 8, SignedStore = 9, SignedStoreTail = 10
});

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Continuation {
    #[id(1)]
    body: Body,
    #[id(2)]
    address: u32,
    #[id(3)]
    result: u32,
    #[id(4)]
    second_result: u32,
    #[id(5)]
    flags: Option<u32>,
    #[id(6)]
    rd: u8,
    #[id(7)]
    writeback: Option<Writeback>,
    #[id(8)]
    list: u16,
    #[id(9)]
    block: u8,
    #[id(10)]
    signed: bool,
    #[id(11)]
    size: Size,
    #[id(12)]
    unprivileged: bool,
    #[id(13)]
    rd_hi: u8,
}

impl Continuation {
    /// No instruction body in progress, as at reset release and after every
    /// retirement. A decoder starts from it and writes only the fields its body
    /// needs. None of it is a register the program can read.
    const IDLE: Self = Self {
        body: Body::None,
        address: 0,
        result: 0,
        second_result: 0,
        flags: None,
        rd: 0,
        rd_hi: 0,
        writeback: None,
        list: 0,
        block: 0,
        signed: false,
        size: Size::Byte,
        unprivileged: false,
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct Writeback {
    #[id(1)]
    reg: u8,
    #[id(2)]
    value: u32,
}

/// Positional CPU and continuation state. Capture it and the matching bus
/// checkpoint at the same scheduler cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[retired(8)] // The provisional before-probe flag became implicit in the receipt.
pub struct GbaState {
    #[id(1)]
    regs: State,
    #[id(2)]
    now: u64,
    #[id(3)]
    seq: u32,
    #[id(4)]
    phase: Phase,
    #[id(5)]
    receipt: Receipt,
    #[id(6)]
    request: Option<CycleReq>,
    #[id(7)]
    effect: Option<u64>,
    #[id(9)]
    insn_pc: u32,
    #[id(10)]
    opcode: u32,
    #[id(11)]
    next_fetch: u32,
    #[id(12)]
    fetch_sequential: bool,
    #[id(13)]
    refill: Refill,
    #[id(14)]
    irq_mask: bool,
    #[id(15)]
    irq_pending: bool,
    #[id(16)]
    conflict_until: u64,
    #[id(17)]
    invalid_shared: [u32; 5],
    #[id(18)]
    invalid_spsr: u32,
    #[id(19)]
    idle: ArmInternalWork,
    #[id(20)]
    cont: Continuation,
    #[id(21)]
    pc_writeback: Option<u32>,
}

/// CPU-side receipt for validation against a saved board bus obligation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaBusReceipt {
    Posted(CycleReq),
    Granted {
        request: CycleReq,
        effect: Option<u64>,
    },
}

/// The CPU's visible program counters and instruction queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaBusContext {
    pub pc: u32,
    pub execute: u32,
    pub pipe: [u32; 2],
    pub thumb: bool,
}

/// Side-effect-free register and pipeline view for the debugger and BIOS bus.
/// Queued opcodes are in execution order. During refill, the first slot
/// becomes valid when the second fetch is next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaSnapshot {
    pub architecture: State,
    pub active_spsr: Option<u32>,
    /// User R8–R12 even when the CPU is in an invalid GBA mode.
    pub user_hi: [u32; 5],
    pub execute_address: u32,
    pub opcode: u32,
    pub next_fetch: u32,
    pub pending: Option<CycleReq>,
    pub internal: ArmInternalWork,
    pub at_boundary: bool,
    /// The reported opcode can still be stepped over as a call.
    pub at_dispatch: bool,
}

/// Clocked `ARMv4T` variant for the GBA. Owns no memory or DMA state.
///
/// Install the current scheduler horizon in the bus before calling
/// [`Master::run`]. The bus gates inline effects and advances line history.
/// Feed updated [`GbaInputs`] at transition cuts and resume with the same bus
/// record after [`Stop::Blocked`] or a debugger or step-budget stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaCpu {
    config: GbaConfig,
    s: GbaState,
}

impl GbaCpu {
    /// Start at reset release. The first run performs the ARM N/S vector refill.
    #[must_use]
    pub fn new(config: GbaConfig, edge: u64) -> Self {
        Self::boot(config, edge, 0, State::reset())
    }

    /// Start with a board-supplied register file and a fresh N/S refill at
    /// `entry`. This is also the firmware handoff and synthetic test entry.
    /// `registers.slot` must match CPSR (6 denotes a GBA invalid mode).
    #[must_use]
    pub fn boot(config: GbaConfig, edge: u64, entry: u32, mut registers: State) -> Self {
        registers.pipe = [0; 2];
        registers.r[15] = entry;
        Self {
            config,
            s: GbaState {
                regs: registers,
                now: edge,
                seq: 0,
                phase: Phase::RefillFirst,
                receipt: Receipt::Start,
                request: None,
                effect: None,
                insn_pc: entry,
                opcode: 0,
                next_fetch: entry,
                fetch_sequential: false,
                refill: Refill::Initial,
                irq_mask: registers.cpsr & BIT_I != 0,
                irq_pending: false,
                conflict_until: 0,
                invalid_shared: [0; 5],
                invalid_spsr: 0,
                idle: ArmInternalWork::default(),
                cont: Continuation::IDLE,
                pc_writeback: None,
            },
        }
    }

    /// Seed a complete instruction boundary, including the two prefetched
    /// opcodes and the nominal class of the next fetch. The board supplies
    /// matching prefetch history when using this entry.
    #[must_use]
    pub fn from_prefetched(
        config: GbaConfig,
        edge: u64,
        registers: State,
        sequential: bool,
    ) -> Self {
        let mut cpu = Self::boot(config, edge, registers.r[15], registers);
        cpu.s.regs.pipe = registers.pipe;
        cpu.s.phase = Phase::Boundary;
        cpu.s.fetch_sequential = sequential;
        cpu
    }

    /// Rejoin the board clock after a board-owned HALT/STOP at an instruction
    /// boundary. Returns false if the CPU is inside an instruction or refill.
    pub fn wake_at(&mut self, edge: u64) -> bool {
        if self.s.phase != Phase::Boundary {
            return false;
        }
        self.s.now = self.s.now.max(edge);
        true
    }

    /// Atomically apply debugger register edits at an instruction boundary.
    /// Slots 0–15 are the visible registers and slot 16 is CPSR.
    /// Returns false if execution is in flight or an edit is invalid.
    pub fn debug_poke(&mut self, values: &[Option<u32>; 17]) -> bool {
        let initial = self.s.refill == Refill::Initial && self.s.phase == Phase::RefillFirst;
        let before_body =
            self.s.phase == Phase::Lead && values[15].is_none() && values[16].is_none();
        if !(before_body
            || (self.s.receipt == Receipt::Start && (initial || self.s.phase == Phase::Boundary)))
        {
            return false;
        }
        let current = self.snapshot();
        let cpsr = values[16].unwrap_or(self.s.regs.cpsr);
        if values[16].is_some() && Mode::from_bits(cpsr).is_none() {
            return false;
        }
        let pc = values[15].unwrap_or(current.execute_address);
        let mask = if cpsr & BIT_T == 0 { 3 } else { 1 };
        if pc & mask != 0 {
            return false;
        }
        let refill = pc != current.execute_address || (cpsr ^ self.s.regs.cpsr) & BIT_T != 0;
        if values[16].is_some() {
            self.set_cpsr(cpsr);
            self.s.irq_mask = cpsr & BIT_I != 0;
        }
        for (reg, value) in self.s.regs.r[..15].iter_mut().zip(values) {
            if let Some(value) = value {
                *reg = *value;
            }
        }
        if refill {
            self.s.insn_pc = pc;
            self.s.opcode = 0;
            self.refill(pc, Refill::Initial);
        }
        true
    }

    /// Read the continuation without consulting the CPU bus.
    #[must_use]
    pub const fn save_state(&self) -> GbaState {
        self.s
    }

    /// Restore the CPU side of a cut. Restore the board side of the same cut
    /// before running. Outstanding transactions keep their retry identity.
    ///
    /// # Errors
    /// Rejects inconsistent scalars or a pending request for another CPU.
    pub fn restore_state(&mut self, state: &GbaState) -> Result<(), StateError> {
        Self::validate(state, &self.config)?;
        self.s = *state;
        Ok(())
    }

    /// The pending retry token and the phase the CPU has acknowledged.
    #[must_use]
    pub const fn bus_receipt(&self) -> Option<GbaBusReceipt> {
        match (self.s.receipt, self.s.request) {
            (Receipt::Posted, Some(request)) => Some(GbaBusReceipt::Posted(request)),
            (Receipt::Granted, Some(request)) => Some(GbaBusReceipt::Granted {
                request,
                effect: self.s.effect,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub const fn snapshot(&self) -> GbaSnapshot {
        let boundary = self.at_boundary();
        let reset_refill = matches!(self.s.refill, Refill::Initial)
            && matches!(self.s.phase, Phase::RefillFirst | Phase::RefillSecond);
        GbaSnapshot {
            architecture: self.s.regs,
            active_spsr: match Mode::from_bits(self.s.regs.cpsr) {
                Some(Mode::Fiq) => Some(self.s.regs.spsr[0]),
                Some(Mode::Supervisor) => Some(self.s.regs.spsr[1]),
                Some(Mode::Abort) => Some(self.s.regs.spsr[2]),
                Some(Mode::Irq) => Some(self.s.regs.spsr[3]),
                Some(Mode::Undefined) => Some(self.s.regs.spsr[4]),
                Some(Mode::User | Mode::System) => None,
                None => Some(self.s.invalid_spsr),
            },
            user_hi: if self.s.regs.slot == 6 {
                self.s.invalid_shared
            } else if self.s.regs.slot == 1 {
                self.s.regs.fiq_hi
            } else {
                let [_, _, _, _, _, _, _, _, r8, r9, r10, r11, r12, ..] = self.s.regs.r;
                [r8, r9, r10, r11, r12]
            },
            execute_address: self.execute_address(),
            opcode: if boundary || reset_refill {
                self.s.regs.pipe[0]
            } else {
                self.s.opcode
            },
            next_fetch: self.s.next_fetch,
            pending: self.s.request,
            internal: self.s.idle,
            at_boundary: boundary,
            at_dispatch: boundary || matches!(self.s.phase, Phase::Lead),
        }
    }

    /// The part of [`Self::snapshot`] that decides open-bus reads.
    #[must_use]
    pub const fn bus_context(&self) -> GbaBusContext {
        GbaBusContext {
            pc: self.s.regs.r[15],
            execute: self.execute_address(),
            pipe: self.s.regs.pipe,
            thumb: self.thumb(),
        }
    }

    /// Between two instructions.
    #[must_use]
    pub const fn at_boundary(&self) -> bool {
        matches!(self.s.phase, Phase::Boundary)
    }

    const fn execute_address(&self) -> u32 {
        if self.at_boundary() {
            self.s.regs.r[15].wrapping_sub(2 * self.width()) & !1
        } else {
            self.s.insn_pc
        }
    }

    const fn thumb(&self) -> bool {
        self.s.regs.cpsr & BIT_T != 0
    }

    const fn width(&self) -> u32 {
        if self.thumb() { 2 } else { 4 }
    }

    fn privileged(&self) -> bool {
        Mode::from_bits(self.s.regs.cpsr) != Some(Mode::User)
    }

    fn arch(&self) -> Cpu {
        Cpu::from_state(self.s.regs)
    }

    fn reg(&self, n: u8) -> u32 {
        let active = self.s.regs.r[usize::from(n)];
        if (8..15).contains(&n) && self.s.now < self.s.conflict_until {
            active | self.user_read(n)
        } else {
            active
        }
    }

    fn reg_write(&mut self, n: u8, value: u32) {
        if (8..15).contains(&n) {
            if self.s.regs.slot == 6 {
                return;
            }
            if self.s.now < self.s.conflict_until {
                self.user_write(n, value);
            }
        }
        self.s.regs.r[usize::from(n)] = value;
    }

    fn user_write(&mut self, n: u8, value: u32) {
        if self.s.regs.slot == 6 && (8..=12).contains(&n) {
            self.s.invalid_shared[usize::from(n - 8)] = value;
        } else {
            let mut cpu = self.arch();
            cpu.set_reg_in(Mode::User, usize::from(n), value);
            self.s.regs = cpu.state;
        }
    }

    fn user_read(&self, n: u8) -> u32 {
        if self.s.regs.slot == 6 && (8..=12).contains(&n) {
            self.s.invalid_shared[usize::from(n - 8)]
        } else {
            self.arch().reg_in(Mode::User, usize::from(n))
        }
    }

    fn set_cpsr(&mut self, cpsr: u32) {
        let cpsr = cpsr | 0x10;
        let mut cpu = self.arch();
        if cpu.state.slot == 6 {
            if Mode::from_bits(cpsr).is_none() {
                if (cpu.state.cpsr ^ cpsr) & 0x1f != 0 {
                    self.s.invalid_spsr = 0;
                }
                self.s.regs.cpsr = cpsr;
                return;
            }
            cpu.state.r[8..13].copy_from_slice(&self.s.invalid_shared);
            [cpu.state.r[13], cpu.state.r[14]] = cpu.state.bank[0];
            cpu.state.slot = 0;
        }
        if Mode::from_bits(cpsr).is_none() {
            cpu.switch_mode(Mode::User as u32);
            self.s.invalid_shared.copy_from_slice(&cpu.state.r[8..13]);
            cpu.state.bank[0] = [cpu.state.r[13], cpu.state.r[14]];
            cpu.state.r[8..15].fill(0);
            cpu.state.slot = 6;
            self.s.invalid_spsr = 0;
        } else {
            cpu.switch_mode(cpsr);
        }
        cpu.state.cpsr = cpsr;
        self.s.regs = cpu.state;
    }

    fn spsr(&self) -> Option<u32> {
        if self.s.regs.slot == 6 {
            Some(self.s.invalid_spsr)
        } else {
            self.arch().spsr()
        }
    }

    fn set_spsr(&mut self, value: u32) {
        if self.s.regs.slot == 6 {
            self.s.invalid_spsr = value;
        } else {
            let mut cpu = self.arch();
            cpu.set_spsr(value);
            self.s.regs = cpu.state;
        }
    }

    fn restore_cpsr(&mut self) -> bool {
        if let Some(value) = self.spsr() {
            self.set_cpsr(value);
            true
        } else {
            false
        }
    }

    fn result(&mut self, rd: u8, value: u32) {
        if rd == 15 {
            self.branch(value);
        } else {
            self.reg_write(rd, value);
        }
    }

    fn branch(&mut self, target: u32) {
        let address = if self.thumb() { target & !1 } else { target };
        self.refill(address, Refill::Branch);
    }

    fn bx(&mut self, target: u32) {
        self.s.regs.cpsr = (self.s.regs.cpsr & !BIT_T) | ((target & 1) << 5);
        self.branch(target & !1);
    }

    fn refill(&mut self, target: u32, kind: Refill) {
        self.s.phase = Phase::RefillFirst;
        self.s.refill = kind;
        self.s.next_fetch = target;
        self.s.regs.r[15] = target;
        self.s.regs.pipe = [0; 2];
    }

    fn debug_context(&self, pc: u32) -> ArmDebugContext {
        let [r0, r1, r2, r3, ..] = self.s.regs.r;
        ArmDebugContext {
            pc,
            cpsr: self.s.regs.cpsr,
            sp: self.reg(13),
            args: [r0, r1, r2, r3],
        }
    }

    fn observe_call<B: Bus>(&self, bus: &mut B, edge: u64, target: u32, return_pc: u32) {
        if bus.wants_arm_debug() {
            bus.arm_debug(
                edge,
                ArmDebugEvent::Call {
                    caller: self.debug_context(self.s.insn_pc),
                    target,
                    return_pc,
                },
            );
        }
    }

    fn exception<B: Bus>(&mut self, bus: &mut B, exception: Exception, edge: u64) {
        let (mode, vector, irq) = match exception {
            Exception::Irq => (Mode::Irq, 0x18, true),
            Exception::Undefined => (Mode::Undefined, 4, false),
            Exception::Swi => (Mode::Supervisor, 8, false),
            Exception::Fiq => unreachable!("retail GBA has no FIQ source"),
        };
        if exception == Exception::Swi && bus.wants_arm_swi() {
            let regs = self.s.regs.r;
            bus.arm_swi(
                edge,
                self.s.insn_pc,
                self.s.opcode,
                [regs[0], regs[1], regs[2], regs[3]],
                regs[12],
            );
        }
        let lr = self
            .s
            .insn_pc
            .wrapping_add(if irq { 4 } else { self.width() });
        if bus.wants_arm_debug() {
            let swi = (exception == Exception::Swi)
                .then(|| self.s.opcode.to_le_bytes()[if self.thumb() { 0 } else { 2 }]);
            bus.arm_debug(
                edge,
                ArmDebugEvent::Exception {
                    caller: self.debug_context(self.s.insn_pc),
                    vector,
                    return_pc: if irq { self.s.insn_pc } else { lr },
                    swi,
                },
            );
        }
        let old = self.s.regs.cpsr;
        self.set_cpsr((old & !(BIT_T | 0x1f)) | mode as u32 | BIT_I);
        self.set_spsr(old);
        self.s.regs.r[14] = lr;
        self.refill(
            vector,
            if irq {
                Refill::Interrupt
            } else {
                Refill::Exception
            },
        );
    }

    fn start_instruction<B: Bus>(&mut self, bus: &mut B, inputs: &GbaInputs) {
        self.s.regs.r[15] &= !1;
        self.s.next_fetch = self.s.regs.r[15];
        self.s.insn_pc = self.s.next_fetch.wrapping_sub(self.width() * 2);
        self.s.opcode = self.s.regs.pipe[0];
        let asserted = (inputs.irq.level != 0) ^ (self.s.now < inputs.irq.since);
        self.s.irq_pending = asserted && !self.s.irq_mask;
        self.s.irq_mask = self.s.regs.cpsr & BIT_I != 0;
        self.s.phase = Phase::Lead;
        bus.arm_execute(
            self.config.master,
            self.s.now,
            self.s.insn_pc,
            self.s.regs.r[15],
        );
        if self.s.irq_pending {
            bus.interrupt_accepted(self.s.now, 1);
            if B::OBSERVED {
                bus.probe(&ProbeEvent::Accept {
                    master: self.config.master,
                    kind: top_bus::InputKind::Interrupt,
                    at: self.s.now,
                });
            }
        } else {
            if B::OBSERVED {
                bus.probe(&ProbeEvent::Insn {
                    master: self.config.master,
                    pc: self.s.insn_pc,
                    at: self.s.now,
                });
            }
            if bus.wants_arm_debug() {
                bus.arm_debug(
                    self.s.now,
                    ArmDebugEvent::Instruction {
                        context: self.debug_context(self.s.insn_pc),
                        opcode: self.s.opcode,
                    },
                );
            }
        }
    }

    fn retire<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        self.s.phase = Phase::Boundary;
        self.s.cont = Continuation::IDLE;
        self.s.idle = ArmInternalWork::default();
        self.s.regs.r[15] = self.s.next_fetch;
        bus.instruction_retired(self.s.now);
        if bus.wants_arm_debug() {
            let pc = self.s.next_fetch.wrapping_sub(self.width() * 2);
            bus.arm_debug(edge, ArmDebugEvent::Retired(self.debug_context(pc)));
        }
        bus.boundary(self.config.master, self.s.now, None, edge);
    }

    fn finish_body<B: Bus>(&mut self, bus: &mut B, edge: u64) {
        if !matches!(self.s.phase, Phase::RefillFirst) {
            self.retire(bus, edge);
        }
    }

    fn next_request(&self) -> CycleReq {
        if self.s.phase == Phase::Data {
            return self.data_request();
        }
        let sequential = match self.s.phase {
            Phase::Lead => self.s.fetch_sequential,
            Phase::RefillSecond => true,
            _ => false,
        };
        let size = if self.thumb() { Size::Word } else { Size::Long };
        self.request(
            CycleKind::Fetch,
            size,
            self.s.next_fetch & !(self.width() - 1),
            0,
            sequential,
            self.privileged(),
        )
    }

    fn request(
        &self,
        kind: CycleKind,
        size: Size,
        address: u32,
        data: u32,
        sequential: bool,
        privileged: bool,
    ) -> CycleReq {
        arm_cycle_req(
            self.config.master,
            self.s.seq,
            kind,
            address,
            size,
            data,
            Time {
                domain: self.config.domain,
                edge: self.s.now,
            },
            ArmMeta {
                cycle: if sequential {
                    ArmCycleKind::Sequential
                } else {
                    ArmCycleKind::NonSequential
                },
                privileged,
            },
        )
    }

    fn complete<B: Bus>(&mut self, bus: &mut B, req: CycleReq, result: Cycle) {
        if B::ACCESS_PROBES {
            bus.completed_probe(
                ProbeEvent::After {
                    master: req.master,
                    addr: req.addr,
                    size: req.size,
                    kind: req.kind,
                    pc: match (self.s.phase, self.s.refill) {
                        (
                            Phase::RefillFirst | Phase::RefillSecond,
                            Refill::Initial | Refill::Interrupt,
                        ) => None,
                        _ => Some(self.s.insn_pc),
                    },
                    data: if req.kind.is_write() {
                        req.data
                    } else {
                        result.data
                    },
                    at: result.effect,
                },
                result.status,
            );
        }
        self.s.seq = self.s.seq.wrapping_add(1);
        self.s.receipt = Receipt::Start;
        self.s.request = None;
        self.s.effect = None;
        self.s.now = result.end;
        bus.committed(result.effect);
        // The retail board resolves unmapped reads as open bus. There is no
        // external ABORT source on the GBA CPU connection.
        if self.s.phase == Phase::Data {
            self.complete_data(bus, req, result.data, result.effect);
        } else {
            self.complete_fetch(bus, result.data, result.effect);
        }
    }

    fn complete_fetch<B: Bus>(&mut self, bus: &mut B, bits: u32, edge: u64) {
        let opcode = if self.thumb() { bits & 0xffff } else { bits };
        let width = self.width();
        self.s.next_fetch = self.s.next_fetch.wrapping_add(width);
        match self.s.phase {
            Phase::Lead => {
                self.s.regs.pipe = [self.s.regs.pipe[1], opcode];
                self.s.fetch_sequential = true;
                if self.s.irq_pending {
                    self.s.irq_pending = false;
                    self.exception(bus, Exception::Irq, edge);
                } else if self.thumb() {
                    self.execute_thumb(bus, edge);
                } else {
                    self.execute_arm(bus, edge);
                }
            }
            Phase::RefillFirst => {
                self.s.regs.pipe[0] = opcode;
                self.s.regs.r[15] = self.s.next_fetch;
                self.s.phase = Phase::RefillSecond;
            }
            Phase::RefillSecond => {
                self.s.regs.pipe[1] = opcode;
                self.s.regs.r[15] = self.s.next_fetch;
                self.s.fetch_sequential = true;
                self.s.irq_mask = self.s.regs.cpsr & BIT_I != 0;
                if self.s.cont.is_empty_thumb_load() {
                    if let Some(wb) = self.s.cont.writeback.take() {
                        self.reg_write(wb.reg, wb.value);
                    }
                }
                match self.s.refill {
                    Refill::Branch => self.retire(bus, edge),
                    Refill::Initial => self.s.phase = Phase::Boundary,
                    Refill::Exception | Refill::Interrupt => {
                        let target = self.s.next_fetch.wrapping_sub(width * 2);
                        if self.s.refill == Refill::Exception {
                            bus.instruction_retired(self.s.now);
                            bus.boundary(self.config.master, self.s.now, None, edge);
                        }
                        self.s.phase = Phase::Boundary;
                        bus.boundary(self.config.master, self.s.now, Some(target), edge);
                    }
                }
            }
            Phase::Boundary | Phase::Data | Phase::Internal => unreachable!("fetch phases only"),
        }
    }

    fn spend<B: Bus>(bus: &mut B, limit: &mut Limit, edge: u64) {
        limit.steps -= 1;
        if B::COUNT_STEPS {
            bus.step();
        }
        bus.phase_step(edge);
    }

    fn transfer<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit) -> Result<(), Stop> {
        let horizon = limit.until.min(bus.until());
        if self.s.receipt == Receipt::Granted {
            // A closed result may already belong to this cut. The bus owns
            // result visibility and refuses effects beyond its horizon.
            if self
                .s
                .effect
                .is_some_and(|effect| effect >= limit.until && effect < bus.until())
            {
                return Err(Stop::Bound);
            }
            return match bus.finish(self.config.master, self.s.seq) {
                Finish::Done(result) => {
                    let req = self.s.request.unwrap_or_else(|| self.next_request());
                    Self::spend(bus, limit, result.effect);
                    self.complete(bus, req, result);
                    Ok(())
                }
                Finish::Pending if self.s.now >= horizon => Err(Stop::Bound),
                Finish::Pending => Err(Stop::Blocked),
            };
        }
        let req = self.s.request.unwrap_or_else(|| self.next_request());
        let recovering_grant =
            self.s.receipt == Receipt::Posted && bus.granted(req.master, req.seq);
        if self.s.now >= horizon && !recovering_grant {
            return Err(Stop::Bound);
        }
        if B::ACCESS_PROBES && self.s.receipt == Receipt::Start {
            bus.probe(&ProbeEvent::Before {
                master: req.master,
                addr: req.addr,
                kind: req.kind,
                at: self.s.now,
            });
            if self.s.now >= limit.until.min(bus.until()) {
                return Err(Stop::Bound);
            }
        }
        if self.s.receipt == Receipt::Start
            && matches!(self.s.phase, Phase::RefillFirst | Phase::RefillSecond)
        {
            bus.arm_execute(
                self.config.master,
                self.s.now,
                self.s.insn_pc,
                self.s.regs.r[15],
            );
        }
        match bus.cycle(&req) {
            Access::Done(result) => {
                Self::spend(bus, limit, result.grant);
                self.complete(bus, req, result);
                Ok(())
            }
            Access::Granted(timing) => {
                Self::spend(bus, limit, timing.grant);
                self.s.receipt = Receipt::Granted;
                self.s.request = Some(req);
                self.s.effect = timing.effect;
                self.s.now = timing.effect.unwrap_or(timing.grant);
                Ok(())
            }
            Access::Posted => {
                self.s.receipt = Receipt::Posted;
                self.s.request = Some(req);
                Err(Stop::Blocked)
            }
        }
    }

    fn internal(&mut self, clocks: u16, body: Body) {
        self.s.phase = Phase::Internal;
        self.s.fetch_sequential = false;
        self.s.cont.body = body;
        self.s.idle = ArmInternalWork::new(clocks, self.s.next_fetch, self.privileged());
    }

    fn step_internal<B: Bus>(&mut self, bus: &mut B, limit: &mut Limit) -> Result<(), Stop> {
        let edge = self.s.now;
        let work = self.s.idle;
        match self.s.idle.step(bus, edge, *limit) {
            ArmInternalStep::Charged { clocks, remaining } => {
                Self::spend(bus, limit, edge);
                if B::OBSERVED {
                    bus.arm_internal(self.config.master, edge, work);
                }
                self.s.now = edge.saturating_add(u64::from(clocks));
                bus.committed(edge);
                if remaining == 0 {
                    self.complete_internal(bus, edge);
                }
                Ok(())
            }
            ArmInternalStep::Done | ArmInternalStep::Stopped => Err(Stop::Bound),
        }
    }
}

impl Master for GbaCpu {
    type Inputs = GbaInputs;

    fn now(&self) -> u64 {
        self.s.now
    }

    fn run<B: Bus>(&mut self, bus: &mut B, inputs: &Self::Inputs, mut limit: Limit) -> Stop {
        while limit.steps > 0 {
            let result = match self.s.phase {
                Phase::Boundary => {
                    if self.s.now >= limit.until.min(bus.until()) {
                        return Stop::Bound;
                    }
                    let edge = self.s.now;
                    self.start_instruction(bus, inputs);
                    Self::spend(bus, &mut limit, edge);
                    Ok(())
                }
                Phase::Internal => self.step_internal(bus, &mut limit),
                Phase::Lead | Phase::Data | Phase::RefillFirst | Phase::RefillSecond => {
                    self.transfer(bus, &mut limit)
                }
            };
            if let Err(stop) = result {
                return stop;
            }
        }
        Stop::Bound
    }

    fn skip_to(&mut self, _edge: u64) {
        // HALT and STOP belong to the board. The CPU has no dormant phase.
    }
}

impl Stateful for GbaCpu {
    type Scalars = GbaState;
    type Config = GbaConfig;

    const CHUNK: [u8; 4] = *b"ARM7";
    const VERSION: u16 = 2;

    fn config(&self) -> &GbaConfig {
        &self.config
    }
    fn save_scalars(&self, out: &mut GbaState) {
        *out = self.s;
    }
    fn load_scalars(&mut self, src: &GbaState) {
        self.s = *src;
    }

    fn validate(s: &GbaState, config: &GbaConfig) -> Result<(), StateError> {
        let slot = Mode::from_bits(s.regs.cpsr).map_or(6, Mode::slot);
        let bus_phase = matches!(
            s.phase,
            Phase::Lead | Phase::Data | Phase::RefillFirst | Phase::RefillSecond
        );
        let internal_body = matches!(
            s.cont.body,
            Body::ArmShift
                | Body::Result
                | Body::MultiplyLong
                | Body::Block
                | Body::SignedStore
                | Body::SignedStoreTail
        );
        if usize::from(s.regs.slot) != slot
            || s.request.is_some() != (s.receipt != Receipt::Start)
            || s.request.is_some_and(|req| {
                !bus_phase
                    || req.master != config.master
                    || req.seq != s.seq
                    || req.request.domain != config.domain
                    || req.request.edge > s.now
            })
            || (s.effect.is_some() && s.receipt != Receipt::Granted)
            || (s.phase == Phase::Internal && (s.idle.is_done() || !internal_body))
            || (s.phase != Phase::Internal && !s.idle.is_done())
            || (s.irq_pending && s.phase != Phase::Lead)
            || s.cont.flags.is_some_and(|flags| flags & !0xf000_0000 != 0)
            || s.idle.remaining() > 6
            || s.cont.rd > 15
            || s.cont.rd_hi > 15
            || s.cont.writeback.is_some_and(|wb| wb.reg > 15)
            || (s.phase == Phase::Data && !s.cont.valid_data())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}
}
