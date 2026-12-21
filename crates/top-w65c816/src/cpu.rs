// SPDX-License-Identifier: MPL-2.0
mod state;

use crate::{
    CycleCompletion, CycleKind, CycleProposal, Dormant, InterruptLines, Registers,
    alu::{I, M, Width, X},
    decode::{Mode, OPCODES, Op},
};

pub(crate) const ADDRESS_MASK: u32 = 0xff_ffff;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Interrupt {
    #[default]
    Abort,
    Nmi,
    Irq,
    Reset,
    Brk,
    Cop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stage {
    Boundary,
    Opcode,
    Operands,
    Pointer,
    Data,
    Modify,
    RmwFinish,
    Implied,
    Status,
    Target,
    Pull,
    JslBank,
    JslPush,
    JsrHigh,
    MoveWrite,
    MoveFinish,
    Frame,
    Vector,
    Dormant,
    Wake,
    Retire,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Effect {
    None,
    Program(usize),
    Read(usize),
    Stack { next: u16, read: Option<usize> },
    StatusPull(u16),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Transfer {
    pub kind: CycleKind,
    pub addr: u32,
    pub data: u8,
    pub lock: bool,
    pub program_dummy: bool,
    pub effect: Effect,
}

impl Transfer {
    const IDLE: Self = Self::new(CycleKind::Internal, 0, Effect::None);

    pub(crate) const fn new(kind: CycleKind, addr: u32, effect: Effect) -> Self {
        Self {
            kind,
            addr,
            data: 0,
            lock: false,
            program_dummy: false,
            effect,
        }
    }

    const fn proposal(self, regs: Registers, last_address: u32) -> CycleProposal {
        let (vda, vpa) = match self.kind {
            CycleKind::ValidProgramFetch => (true, true),
            CycleKind::ValidProgramRead => (false, true),
            CycleKind::Internal | CycleKind::DummyWrite => (false, false),
            CycleKind::DummyRead if self.program_dummy => (false, true),
            _ => (true, false),
        };
        CycleProposal {
            kind: self.kind,
            addr: if matches!(self.kind, CycleKind::Internal) && !self.program_dummy {
                last_address
            } else {
                self.addr
            },
            data: self.data,
            vda,
            vpa,
            mlb: self.lock,
            emulation: regs.e,
            m_flag: regs.flag(M),
            x_flag: regs.flag(X),
        }
    }
}

/// Complete, cloneable CPU state, including the in-flight transfer and
/// instruction continuation. Taking or restoring a clone does not access the bus.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    pub(crate) regs: Registers,
    checkpoint: Registers,
    pub(crate) op: Op,
    pub(crate) mode: Mode,
    pub(crate) bytes: [u8; 4],
    pub(crate) addr: u32,
    pub(crate) high_addr: u32,
    pub(crate) target: u16,
    pub(crate) stage: Stage,
    pub(crate) interrupt: Option<Interrupt>,
    queue: [Transfer; 8],
    head: u8,
    len: u8,
    proposal: Option<CycleProposal>,
    last_address: u32,
    lines: InterruptLines,
    nmi_edges: u64,
    nmi_accepted: u64,
    abort_pending: bool,
    reset_pending: bool,
    accepted: Option<Interrupt>,
    pub(crate) dormant: Dormant,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    /// A powered-on core with a reset sequence pending.
    #[must_use]
    pub fn new() -> Self {
        let mut cpu = Self::from_registers(Registers {
            a: 0,
            x: 0,
            y: 0,
            s: 0x1ff,
            d: 0,
            pc: 0,
            k: 0,
            dbr: 0,
            p: I | M | X,
            e: true,
        });
        cpu.reset_pending = true;
        cpu
    }

    /// Seed the core at an instruction boundary with no pending exception.
    #[must_use]
    pub fn from_registers(mut regs: Registers) -> Self {
        regs.normalize();
        Self {
            regs,
            checkpoint: regs,
            op: Op::Nop,
            mode: Mode::Imp,
            bytes: [0; 4],
            addr: 0,
            high_addr: 0,
            target: 0,
            stage: Stage::Boundary,
            interrupt: None,
            queue: [Transfer::IDLE; 8],
            head: 0,
            len: 0,
            proposal: None,
            last_address: 0,
            lines: InterruptLines::default(),
            nmi_edges: 0,
            nmi_accepted: 0,
            abort_pending: false,
            reset_pending: false,
            accepted: None,
            dormant: Dormant::Running,
        }
    }

    /// Cancel an outstanding transfer and schedule a hardware reset sequence.
    pub fn reset(&mut self) {
        self.proposal = None;
        self.reset_pending = true;
        self.lines = InterruptLines::default();
    }

    /// Construct a powered-on core using the board's deterministic register fill.
    #[must_use]
    pub fn power_on(regs: Registers) -> Self {
        let mut cpu = Self::from_registers(regs);
        cpu.reset();
        cpu
    }

    /// Program address of the current instruction's first byte.
    #[must_use]
    pub const fn instruction_address(&self) -> u32 {
        if self.at_instruction_boundary() {
            self.program_address()
        } else {
            Self::bank(self.checkpoint.k, self.checkpoint.pc)
        }
    }

    /// Current architectural register values.
    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.regs
    }

    /// Current execution or sleep state.
    #[must_use]
    pub const fn dormant(&self) -> Dormant {
        self.dormant
    }

    /// Whether the current instruction or exception entry has retired.
    #[must_use]
    pub const fn at_instruction_boundary(&self) -> bool {
        matches!(self.stage, Stage::Boundary)
    }

    /// Whether the CPU is currently executing the 1-cycle `WAI` wake stage.
    #[must_use]
    pub const fn waking(&self) -> bool {
        matches!(self.stage, Stage::Wake)
    }

    /// Whether an interrupt or exception entry sequence is currently in flight.
    #[must_use]
    pub const fn in_interrupt(&self) -> bool {
        self.interrupt.is_some()
    }

    /// Whether a hardware reset sequence is pending.
    #[must_use]
    pub const fn reset_pending(&self) -> bool {
        self.reset_pending
    }

    /// Registers supplying the external `E`, `M`, and `X` pins for `proposal`.
    /// Real W65C816S silicon holds pre-instruction `M`/`X` across all 7 cycles
    /// of `RTI` even after cycle 4 loads `P`.
    pub(crate) const fn proposal_regs(&self) -> Registers {
        if matches!(self.stage, Stage::Pull) && matches!(self.op, Op::Rti) {
            self.checkpoint
        } else {
            self.regs
        }
    }

    /// Replace architectural registers at an instruction start (`Stage::Boundary`
    /// or pre-strobe `Stage::Opcode`). When a fetch proposal was already queued,
    /// returns the updated proposal so the hosting board stays consistent.
    #[must_use]
    pub fn debug_set_registers(
        &mut self,
        mut regs: Registers,
        has_pending_fetch: bool,
    ) -> Option<CycleProposal> {
        regs.normalize();
        self.regs = regs;
        self.checkpoint = regs;
        if has_pending_fetch && self.stage == Stage::Opcode && self.head == 0 && self.len == 1 {
            let transfer = Transfer::new(
                CycleKind::ValidProgramFetch,
                self.program_address(),
                Effect::Program(0),
            );
            self.queue[0] = transfer;
            let proposal = transfer.proposal(self.regs, self.last_address);
            self.proposal = Some(proposal);
            return Some(proposal);
        }
        None
    }

    /// Propose the next cycle. An outstanding proposal is returned unchanged
    /// until completed. A dormant or reset-held CPU can return `None`; poll
    /// again when a control input changes. Internal cycles retain the last
    /// bus address for tracing, with neither address-valid pin asserted.
    ///
    /// # Panics
    ///
    /// Never panics by construction; the transfer queue index is bounded by
    /// the decoded instruction and interrupt sequences.
    #[must_use]
    pub fn propose_cycle(&mut self, lines: InterruptLines) -> Option<CycleProposal> {
        if let Some(proposal) = self.proposal {
            return Some(proposal);
        }
        self.observe(lines);
        self.check_for_reset_or_abort();
        if self.at_instruction_boundary() && !self.start_boundary() {
            return None;
        }
        let mut transfer = self.queue[usize::from(self.head)];
        if self.stage == Stage::Implied && self.sample_interrupt().is_some() {
            transfer = Self::dummy_program(self.program_address());
        }
        let proposal = transfer.proposal(self.proposal_regs(), self.last_address);
        self.proposal = Some(proposal);
        Some(proposal)
    }

    /// Complete a previously proposed cycle once. Returns false if there
    /// was no outstanding proposal. The board owns all transfer side effects.
    /// Present ABORT before proposing a write to suppress it. An input seen
    /// on completion can prevent CPU commit and later writes; any transfer
    /// the board has already applied remains externally visible.
    ///
    /// # Panics
    ///
    /// Never panics by construction; the transfer queue index is bounded by
    /// the decoded instruction and interrupt sequences.
    #[must_use]
    pub fn complete_cycle(&mut self, completion: CycleCompletion) -> bool {
        let Some(proposal) = self.proposal.take() else {
            return false;
        };

        // Save the previous edge's interrupt decision before observing the
        // new edge or applying the instruction's last-cycle register writes.
        let sampled = self.sample_interrupt();
        self.observe(completion.lines);
        self.last_address = proposal.addr;
        if self.check_for_reset_or_abort() {
            return true;
        }

        let transfer = self.queue[usize::from(self.head)];
        self.head += 1;
        match transfer.effect {
            Effect::None => {}
            Effect::Program(slot) => {
                self.bytes[slot] = completion.data;
                self.regs.pc = self.regs.pc.wrapping_add(1);
            }
            Effect::Read(slot) => self.bytes[slot] = completion.data,
            Effect::StatusPull(next) => {
                self.regs.s = next;
                self.regs.p = completion.data;
                self.regs.normalize();
            }
            Effect::Stack { next, read } => {
                self.regs.s = next;
                if let Some(slot) = read {
                    self.bytes[slot] = completion.data;
                }
            }
        }
        if self.head == self.len {
            let waking = self.stage == Stage::Wake;
            self.advance();
            if self.at_instruction_boundary() {
                self.accepted = if waking {
                    sampled.or(self.accepted)
                } else {
                    sampled
                };
            }
        }
        true
    }

    fn observe(&mut self, lines: InterruptLines) {
        if self.dormant != Dormant::Stopped && self.interrupt != Some(Interrupt::Reset) {
            if lines.nmi && !self.lines.nmi {
                self.nmi_edges = self.nmi_edges.wrapping_add(1);
            }
            self.abort_pending |= lines.abort && !self.lines.abort && self.interrupt.is_none();
        }
        self.reset_pending |= lines.reset && !self.lines.reset;
        self.lines = lines;
    }

    fn sample_interrupt(&self) -> Option<Interrupt> {
        if self.interrupt.is_some() {
            return None;
        }
        if self.nmi_accepted != self.nmi_edges {
            return Some(Interrupt::Nmi);
        }
        (self.lines.irq && !self.lines.irq_lock && !self.regs.flag(I)).then_some(Interrupt::Irq)
    }

    fn check_for_reset_or_abort(&mut self) -> bool {
        let interrupt = if self.reset_pending {
            self.reset_pending = false;
            self.abort_pending = false;
            self.nmi_accepted = self.nmi_edges;
            Interrupt::Reset
        } else if self.abort_pending && self.dormant != Dormant::Stopped {
            self.abort_pending = false;
            if !self.at_instruction_boundary() {
                self.regs = self.checkpoint;
            }
            Interrupt::Abort
        } else {
            return false;
        };
        self.accepted = None;
        self.dormant = Dormant::Running;
        self.start_interrupt(interrupt);
        true
    }

    fn start_boundary(&mut self) -> bool {
        if self.lines.reset || self.dormant == Dormant::Stopped {
            return false;
        }
        if self.dormant == Dormant::WaitingForInterrupt {
            if self.nmi_accepted == self.nmi_edges && !self.lines.irq && self.accepted.is_none() {
                return false;
            }
            self.dormant = Dormant::Running;
            self.begin(Stage::Wake);
            self.idle();
        } else if let Some(source) = self.accepted.take() {
            if source == Interrupt::Nmi {
                self.nmi_accepted = self.nmi_accepted.wrapping_add(1);
            }
            self.start_interrupt(source);
        } else {
            self.checkpoint = self.regs;
            self.bytes = [0; 4];
            self.begin(Stage::Opcode);
            self.enqueue(Transfer::new(
                CycleKind::ValidProgramFetch,
                self.program_address(),
                Effect::Program(0),
            ));
        }
        true
    }

    fn advance(&mut self) {
        match self.stage {
            Stage::Opcode => {
                (self.op, self.mode) = OPCODES[usize::from(self.bytes[0])];
                self.decode();
            }
            Stage::Operands => self.operands(),
            Stage::Pointer => self.pointer(),
            Stage::Data => self.data_read(),
            Stage::Modify => self.write_modified(),
            Stage::RmwFinish => self.finish_modify(),
            Stage::Implied => self.implied(),
            Stage::Status => self.status(),
            Stage::Pull => self.pulled(),
            Stage::Target => self.set_target(),
            Stage::JslBank => self.jsl_bank(),
            Stage::JslPush => self.jsl_push(),
            Stage::JsrHigh => self.jsr_high(),
            Stage::MoveWrite => self.move_write(),
            Stage::MoveFinish => self.move_finish(),
            Stage::Frame => self.pull_vector(),
            Stage::Vector => self.finish_vector(),
            Stage::Dormant => self.enter_dormant(),
            Stage::Wake | Stage::Retire => self.retire(),
            Stage::Boundary => unreachable!("boundary has no in-flight cycle"),
        }
    }

    pub(crate) fn begin(&mut self, stage: Stage) {
        self.head = 0;
        self.len = 0;
        self.stage = stage;
    }

    pub(crate) fn retire(&mut self) {
        self.regs.normalize();
        self.begin(Stage::Boundary);
    }

    pub(crate) fn enqueue(&mut self, cycle: Transfer) {
        self.queue[usize::from(self.len)] = cycle;
        self.len += 1;
    }

    pub(crate) fn idle(&mut self) {
        self.enqueue(Transfer::IDLE);
    }

    pub(crate) fn idle_at(&mut self, addr: u32) {
        self.enqueue(Transfer {
            program_dummy: true,
            ..Transfer::new(CycleKind::Internal, addr & ADDRESS_MASK, Effect::None)
        });
    }

    pub(crate) fn dummy_program(addr: u32) -> Transfer {
        Transfer {
            program_dummy: true,
            ..Transfer::new(CycleKind::DummyRead, addr, Effect::None)
        }
    }

    pub(crate) const fn bank(bank: u8, offset: u16) -> u32 {
        let [lo, hi] = offset.to_le_bytes();
        u32::from_le_bytes([lo, hi, bank, 0])
    }

    pub(crate) const fn program_address(&self) -> u32 {
        Self::bank(self.regs.k, self.regs.pc)
    }

    pub(crate) const fn word(&self, slot: usize) -> u16 {
        u16::from_le_bytes([self.bytes[slot], self.bytes[slot + 1]])
    }

    pub(crate) const fn width(&self) -> Width {
        self.regs.width(if self.op.index_width() { X } else { M })
    }

    pub(crate) fn fetch_bytes(&mut self, start: usize, len: usize) {
        let mut pc = self.regs.pc;
        for slot in start..start + len {
            self.enqueue(Transfer::new(
                CycleKind::ValidProgramRead,
                Self::bank(self.regs.k, pc),
                Effect::Program(slot),
            ));
            pc = pc.wrapping_add(1);
        }
    }
}
