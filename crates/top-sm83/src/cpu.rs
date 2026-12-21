// SPDX-License-Identifier: MPL-2.0
use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    Completion, CycleError, Dormant, Effect, Inputs, Proposal, Timing,
    bus::Receipt,
    exec::Flow,
    table::{BASE, CB, DISPATCH, Step, WAKE},
};

/// CPU-relevant silicon families, independent of the cartridge compatibility mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Model {
    Dmg = 0,
    Mgb = 1,
    Sgb = 2,
    Sgb2 = 3,
    Cgb = 4,
    Agb = 5,
}

impl Model {
    #[must_use]
    pub const fn has_oam_bug(self) -> bool {
        matches!(self, Self::Dmg | Self::Mgb | Self::Sgb | Self::Sgb2)
    }

    #[must_use]
    pub const fn has_key1(self) -> bool {
        matches!(self, Self::Cgb | Self::Agb)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub a: u8,
    #[id(2)]
    pub f: u8,
    #[id(3)]
    pub b: u8,
    #[id(4)]
    pub c: u8,
    #[id(5)]
    pub d: u8,
    #[id(6)]
    pub e: u8,
    #[id(7)]
    pub h: u8,
    #[id(8)]
    pub l: u8,
    #[id(9)]
    pub sp: u16,
    #[id(10)]
    pub pc: u16,
}

impl Registers {
    pub const ZERO: Self = Self {
        a: 0,
        f: 0,
        b: 0,
        c: 0,
        d: 0,
        e: 0,
        h: 0,
        l: 0,
        sp: 0,
        pc: 0,
    };

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) const fn reg(self, field: u8) -> u8 {
        match field {
            0 => self.b,
            1 => self.c,
            2 => self.d,
            3 => self.e,
            4 => self.h,
            5 => self.l,
            7 => self.a,
            _ => unreachable!(),
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) fn set_reg(&mut self, field: u8, value: u8) {
        match field {
            0 => self.b = value,
            1 => self.c = value,
            2 => self.d = value,
            3 => self.e = value,
            4 => self.h = value,
            5 => self.l = value,
            7 => self.a = value,
            _ => unreachable!("register code 6 is memory"),
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) const fn pair(self, field: u8) -> u16 {
        match field {
            0 => u16::from_be_bytes([self.b, self.c]),
            1 => u16::from_be_bytes([self.d, self.e]),
            2 => u16::from_be_bytes([self.h, self.l]),
            3 => self.sp,
            _ => unreachable!(),
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub(crate) fn set_pair(&mut self, field: u8, value: u16) {
        let [high, low] = value.to_be_bytes();
        match field {
            0 => [self.b, self.c] = [high, low],
            1 => [self.d, self.e] = [high, low],
            2 => [self.h, self.l] = [high, low],
            3 => self.sp = value,
            _ => unreachable!("two-bit pair selector"),
        }
    }

    #[inline]
    pub(crate) const fn stack_pair(self, field: u8) -> u16 {
        if field == 3 {
            u16::from_be_bytes([self.a, self.f])
        } else {
            self.pair(field)
        }
    }

    #[inline]
    pub(crate) fn set_stack_pair(&mut self, field: u8, value: u16) {
        if field == 3 {
            let [a, flags] = value.to_be_bytes();
            self.a = a;
            self.f = flags & 0xf0;
        } else {
            self.set_pair(field, value);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub(crate) enum Stage {
    Fetch = 0,
    Base = 1,
    Cb = 2,
    Dispatch = 3,
    Wake = 4,
    HaltFirst = 5,
    Halted = 6,
    Stopped = 7,
    Locked = 8,
}

/// The CPU half of a cut. Save the board's clock, arbiter and applied device
/// effects alongside it. The continuation uses the opcode and form-local row
/// rather than a table offset.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(clippy::struct_excessive_bools, reason = "independent CPU latches")]
pub struct Snapshot {
    #[id(1)]
    pub(crate) model: Model,
    #[id(2)]
    pub(crate) registers: Registers,
    #[id(3)]
    pub(crate) stage: Stage,
    #[id(4)]
    row: u8,
    #[id(5)]
    seq: u32,
    #[id(6)]
    pub(crate) ir: u8,
    #[id(7)]
    pub(crate) opcode_addr: u16,
    #[id(8)]
    pub(crate) wz: u16,
    #[id(9)]
    pub(crate) byte: u8,
    #[id(10)]
    pub(crate) ime: bool,
    #[id(11)]
    pub(crate) ei_armed: bool,
    #[id(12)]
    pub(crate) halt_skip: bool,
    #[id(13)]
    pub(crate) irq: u8,
    #[id(14)]
    pub(crate) dispatch_ie: u8,
    #[id(15)]
    receipt: Option<Receipt>,
}

impl Snapshot {
    fn new(model: Model, mut registers: Registers) -> Self {
        registers.f &= 0xf0;
        Self {
            model,
            registers,
            stage: Stage::Fetch,
            row: 0,
            seq: 0,
            ir: 0,
            opcode_addr: 0,
            wz: 0,
            byte: 0,
            ime: false,
            ei_armed: false,
            halt_skip: false,
            irq: 0,
            dispatch_ie: 0,
            receipt: None,
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn program(&self) -> &'static [Step] {
        match self.stage {
            Stage::Fetch if self.ime && self.irq != 0 => &DISPATCH[..1],
            Stage::Fetch => &[Step::Fetch],
            Stage::Base => BASE[usize::from(self.ir)].tail,
            Stage::Cb => CB[usize::from(self.ir)],
            Stage::Dispatch => &DISPATCH,
            Stage::Wake => &WAKE,
            Stage::HaltFirst | Stage::Halted | Stage::Stopped | Stage::Locked => &[],
        }
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn step(&self) -> Option<Step> {
        self.program().get(usize::from(self.row)).copied()
    }

    fn position_valid(&self) -> bool {
        match self.stage {
            Stage::Fetch | Stage::HaltFirst | Stage::Halted | Stage::Stopped | Stage::Locked => {
                self.row == 0
            }
            Stage::Base => {
                self.step().is_some()
                    && match (self.ir, self.row) {
                        (0x20 | 0x28 | 0x30 | 0x38 | 0xc0 | 0xc8 | 0xd0 | 0xd8, 1..)
                        | (0xc2 | 0xca | 0xd2 | 0xda | 0xc4 | 0xcc | 0xd4 | 0xdc, 2..) => {
                            self.registers.condition(self.ir)
                        }
                        _ => true,
                    }
            }
            Stage::Cb | Stage::Wake => self.step().is_some(),
            Stage::Dispatch => (1..=4).contains(&self.row) && !self.ime && !self.ei_armed,
        }
    }
}

/// Handle for an interior fast M-cycle avoiding `Receipt` writes and redundant table lookups.
#[derive(Clone, Copy)]
pub struct FastCycle {
    pub proposal: Proposal,
    step: Step,
    program_len: u8,
}

/// Cycle-resumable SM83. The board owns edge scheduling and memory side
/// effects. Leave a denied proposal ungranted, then retry with the same seq.
/// Apply a granted strobe once, record it with `effect`, then retire with
/// `complete` at the cycle end. Halt and STOP have separate board samples.
pub struct Sm83 {
    model: Model,
    state: Snapshot,
}

impl Sm83 {
    #[must_use]
    pub fn new(model: Model, registers: Registers) -> Self {
        Self {
            model,
            state: Snapshot::new(model, registers),
        }
    }

    /// Start a reset entry with board-supplied registers. The board must
    /// discard any outstanding grant for the pre-reset CPU.
    pub fn reset(&mut self, registers: Registers) {
        let seq = self.state.seq.wrapping_add(1);
        self.state = Snapshot::new(self.model, registers);
        self.state.seq = seq;
    }

    /// Set IME and the armed EI latch at a clean instruction boundary, for
    /// initialization by a board or test rig.
    ///
    /// # Errors
    /// Returns `NoProposal` off an ungranted instruction boundary.
    pub fn load_interrupt_state(&mut self, ime: bool, ei_armed: bool) -> Result<(), CycleError> {
        if !self.instruction_boundary() {
            return Err(CycleError::NoProposal);
        }
        self.state.ime = ime;
        self.state.ei_armed = ei_armed && !ime;
        Ok(())
    }

    #[inline]
    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.state.registers
    }

    #[inline]
    #[must_use]
    pub const fn ime(&self) -> bool {
        self.state.ime
    }

    #[inline]
    #[must_use]
    pub const fn ei_armed(&self) -> bool {
        self.state.ei_armed
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub const fn ir(&self) -> u8 {
        self.state.ir
    }

    #[inline]
    #[must_use]
    pub const fn instruction_boundary(&self) -> bool {
        matches!(self.state.stage, Stage::Fetch) && self.state.receipt.is_none()
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub const fn dormant(&self) -> Option<Dormant> {
        match self.state.stage {
            Stage::HaltFirst | Stage::Halted => Some(Dormant::Halted),
            Stage::Stopped => Some(Dormant::Stopped),
            Stage::Locked => Some(Dormant::Locked),
            _ => None,
        }
    }

    /// Offset in CPU T-cycles from the next HALT polling cycle's start.
    #[must_use]
    pub const fn halt_sample_offset(&self) -> Option<u8> {
        match self.state.stage {
            Stage::HaltFirst => Some(0),
            Stage::Halted => Some(if self.model.has_oam_bug() { 2 } else { 0 }),
            _ => None,
        }
    }

    /// Apply one board-timed dormant sample. A HALT wake starts immediately
    /// at the boundary, and a STOP wake resumes the clock for two idle rows.
    #[must_use]
    pub fn sample_dormant(&mut self, inputs: Inputs) -> Completion {
        match self.state.stage {
            Stage::HaltFirst | Stage::Halted => {
                self.state.irq = inputs.pending();
                self.state.stage = if self.state.irq == 0 {
                    Stage::Halted
                } else {
                    Stage::Fetch
                };
                Completion::None
            }
            Stage::Stopped if inputs.joypad_wake => {
                self.state.stage = Stage::Wake;
                Completion::StopLeave
            }
            _ => Completion::None,
        }
    }

    #[inline]
    #[must_use]
    pub fn proposal(&self) -> Option<Proposal> {
        let step = self.state.step()?;
        Some(self.state.propose(step, self.state.seq))
    }

    /// Retained timing and whether the memory strobe has been recorded.
    #[inline]
    #[must_use]
    pub fn granted(&self) -> Option<(Timing, bool)> {
        self.state
            .receipt
            .map(|receipt| (receipt.timing, receipt.effect.is_some()))
    }

    /// Install a board-granted cycle.
    ///
    /// # Errors
    /// Refuses a stale sequence, dormant CPU, invalid timing or duplicate grant.
    #[inline]
    pub fn grant(&mut self, seq: u32, timing: Timing) -> Result<(), CycleError> {
        let proposal = self.checked_proposal(seq)?;
        if self.state.receipt.is_some() {
            return Err(CycleError::AlreadyGranted);
        }
        if !timing.valid(proposal.kind) {
            return Err(CycleError::Timing);
        }
        self.state.receipt = Some(Receipt {
            timing,
            effect: None,
        });
        Ok(())
    }

    /// Record the once-applied memory strobe at its granted edge. The board
    /// uses `granted` to distinguish a pending strobe from a retained result.
    ///
    /// # Errors
    /// Refuses a stale sequence, absent grant, wrong edge or duplicate strobe.
    #[inline]
    pub fn effect(&mut self, seq: u32, edge: u64, value: Effect) -> Result<(), CycleError> {
        if self.state.step().is_none() {
            return Err(CycleError::NoProposal);
        }
        if self.state.seq != seq {
            return Err(CycleError::Sequence);
        }
        let receipt = self.state.receipt.as_mut().ok_or(CycleError::NoGrant)?;
        if receipt.timing.effect != Some(edge) {
            return Err(CycleError::Timing);
        }
        if receipt.effect.is_some() {
            return Err(CycleError::EffectAlreadyTaken);
        }
        receipt.effect = Some(value);
        Ok(())
    }

    /// Sample board levels and retire at the granted end edge.
    ///
    /// # Errors
    /// Refuses a stale sequence, an absent grant, a wrong edge, or retirement
    /// before the strobe. The refusal preserves state.
    #[inline]
    pub fn complete(
        &mut self,
        seq: u32,
        edge: u64,
        inputs: Inputs,
    ) -> Result<Completion, CycleError> {
        let step = self.state.step().ok_or(CycleError::NoProposal)?;
        if self.state.seq != seq {
            return Err(CycleError::Sequence);
        }
        let receipt = self.state.receipt.ok_or(CycleError::NoGrant)?;
        if receipt.timing.end != edge {
            return Err(CycleError::Timing);
        }
        if receipt.timing.effect.is_some() && receipt.effect.is_none() {
            return Err(CycleError::EffectPending);
        }

        Ok(self.retire(step, receipt.effect.unwrap_or_default(), inputs))
    }

    /// Trusted-board fast grant that computes and installs the current proposal once.
    #[inline]
    pub fn grant_fast(&mut self, start: u64, t_ticks: u64) -> Option<Proposal> {
        debug_assert!(self.state.receipt.is_none());
        let step = self.state.step()?;
        let proposal = self.state.propose(step, self.state.seq);
        let effect =
            (proposal.kind != crate::Kind::Internal).then_some(start.saturating_add(t_ticks * 3));
        self.state.receipt = Some(Receipt {
            timing: Timing {
                start,
                effect,
                end: start.saturating_add(t_ticks * 4),
            },
            effect: None,
        });
        Some(proposal)
    }

    /// Trusted-board fast effect latch for the currently granted non-internal M-cycle.
    #[inline]
    pub fn record_effect_fast(&mut self, value: Effect) {
        debug_assert!(
            self.state
                .receipt
                .as_ref()
                .is_some_and(|r| r.timing.effect.is_some() && r.effect.is_none())
        );
        if let Some(receipt) = self.state.receipt.as_mut() {
            receipt.effect = Some(value);
        }
    }

    /// Trusted-board fast retirement for the currently granted M-cycle.
    ///
    /// # Panics
    /// Panics if no cycle receipt is installed.
    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub fn complete_fast(&mut self, inputs: Inputs) -> Completion {
        debug_assert!(self.state.receipt.is_some());
        let receipt = self.state.receipt.expect("fast complete receipt");
        let step = self.state.step().expect("fast complete step");
        self.retire(step, receipt.effect.unwrap_or_default(), inputs)
    }

    /// Begin an interior fast M-cycle without touching `self.state.receipt`.
    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    #[must_use]
    pub fn begin_fast(&self) -> Option<FastCycle> {
        debug_assert!(self.state.receipt.is_none());
        if matches!(self.state.stage, Stage::Fetch) && !(self.state.ime && self.state.irq != 0) {
            return Some(FastCycle {
                proposal: Proposal {
                    seq: self.state.seq,
                    kind: crate::Kind::Fetch,
                    addr: self.state.registers.pc,
                    idu: if self.state.halt_skip {
                        crate::Idu::None
                    } else {
                        crate::Idu::Inc
                    },
                    data: 0,
                    role: crate::Role::Opcode,
                    driven: false,
                    extra_oam: None,
                    suppress_oam: false,
                },
                step: Step::Fetch,
                program_len: 1,
            });
        }
        let program = self.state.program();
        let step = *program.get(usize::from(self.state.row))?;
        let proposal = self.state.propose(step, self.state.seq);
        #[allow(
            clippy::cast_possible_truncation,
            reason = "microprogram tables have at most 5 rows"
        )]
        Some(FastCycle {
            proposal,
            step,
            program_len: program.len() as u8,
        })
    }

    /// Retire an interior fast M-cycle using its cached `step` and `program_len`.
    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub fn retire_fast(&mut self, cycle: FastCycle, effect: Effect, inputs: Inputs) -> Completion {
        debug_assert!(self.state.receipt.is_none());
        let (flow, output) = if matches!(cycle.step, Step::Fetch) {
            (self.state.fetch(effect.data), Completion::None)
        } else {
            self.state.commit(cycle.step, effect, inputs)
        };
        self.state.seq = self.state.seq.wrapping_add(1);
        if !matches!(cycle.step, Step::Halt) {
            self.state.irq = inputs.pending();
        }
        match flow {
            Flow::Continue if self.state.row + 1 < cycle.program_len => {
                debug_assert_eq!(usize::from(cycle.program_len), self.state.program().len());
                self.state.row += 1;
            }
            Flow::Continue | Flow::End => self.select(Stage::Fetch, 0),
            Flow::Base => self.select(Stage::Base, 0),
            Flow::Cb => self.select(Stage::Cb, 0),
            Flow::Dispatch => self.select(Stage::Dispatch, 1),
            Flow::Dormant(stage) => self.select(stage, 0),
        }
        output
    }

    /// Install the completed-strobe receipt when exiting the fast loop at a cut.
    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    pub fn park_fast(&mut self, cycle: FastCycle, start: u64, t_ticks: u64, effect: Effect) {
        debug_assert!(self.state.receipt.is_none());
        let non_internal = cycle.proposal.kind != crate::Kind::Internal;
        self.state.receipt = Some(Receipt {
            timing: Timing {
                start,
                effect: non_internal.then_some(start.saturating_add(t_ticks * 3)),
                end: start.saturating_add(t_ticks * 4),
            },
            effect: non_internal.then_some(effect),
        });
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn retire(&mut self, step: Step, effect: Effect, inputs: Inputs) -> Completion {
        let (flow, output) = self.state.commit(step, effect, inputs);
        self.state.receipt = None;
        self.state.seq = self.state.seq.wrapping_add(1);
        // HALT uses the pending level latched by its opcode fetch.
        if !matches!(step, Step::Halt) {
            self.state.irq = inputs.pending();
        }
        match flow {
            Flow::Continue if usize::from(self.state.row) + 1 < self.state.program().len() => {
                self.state.row += 1;
            }
            Flow::Continue | Flow::End => self.select(Stage::Fetch, 0),
            Flow::Base => self.select(Stage::Base, 0),
            Flow::Cb => self.select(Stage::Cb, 0),
            Flow::Dispatch => self.select(Stage::Dispatch, 1),
            Flow::Dormant(stage) => self.select(stage, 0),
        }
        output
    }

    #[allow(clippy::inline_always, reason = "measured hot-path SM83 cycle loop")]
    #[inline(always)]
    fn select(&mut self, stage: Stage, row: u8) {
        self.state.stage = stage;
        self.state.row = row;
    }

    #[inline]
    fn checked_proposal(&self, seq: u32) -> Result<Proposal, CycleError> {
        let proposal = self.proposal().ok_or(CycleError::NoProposal)?;
        if proposal.seq == seq {
            Ok(proposal)
        } else {
            Err(CycleError::Sequence)
        }
    }

    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// # Errors
    /// Rejects an incompatible model or malformed continuation.
    pub fn restore(&mut self, state: &Snapshot) -> Result<(), StateError> {
        Self::validate(state, &self.model)?;
        self.state = *state;
        Ok(())
    }
}

impl Stateful for Sm83 {
    type Scalars = Snapshot;
    type Config = Model;
    const CHUNK: [u8; 4] = *b"SM83";
    const VERSION: u16 = 1;

    fn config(&self) -> &Model {
        &self.model
    }
    fn save_scalars(&self, out: &mut Snapshot) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Snapshot) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Snapshot, model: &Model) -> Result<(), StateError> {
        if s.model != *model {
            return Err(StateError::Identity);
        }
        if s.registers.f & 15 != 0
            || s.irq & !0x1f != 0
            || s.dispatch_ie & !0x1f != 0
            || (s.ime && s.ei_armed)
            || (s.halt_skip && !matches!(s.stage, Stage::Fetch))
            || !s.position_valid()
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(receipt) = s.receipt {
            let step = s.step().ok_or(StateError::InvalidScalar)?;
            let proposal = s.propose(step, s.seq);
            if !receipt.timing.valid(proposal.kind)
                || (receipt.timing.effect.is_none() && receipt.effect.is_some())
            {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }
}
