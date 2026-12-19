// SPDX-License-Identifier: MPL-2.0
//! Instruction observation for the Pocket main CPU.

use alloc::vec::Vec;
use core::num::NonZeroU32;
use top_bus::{Observer, ProbeEvent};
use top_state::{Slot, StateError};
use top_time::Time;

use super::{Machine, Ngp, TABLE};
use crate::exec::{DebugHistory, Hit, Pass, RunMark, flatten, site_order, take_ties};
use crate::{
    Composition, Exec, Execution, Inspect, ResumeSet, Rewind, RuleMatch, RunOutcome, System,
    TableKind,
};

pub use top_tlcs900::{Registers, disassemble};

/// One byte consumed from the instruction FIFO, in decode order.
///
/// `at` is the edge at which decode consumes the byte, not the edge at which
/// the instruction's first fetch was issued. After a redirect the first byte
/// is consumed once the demand fill has returned, so `at` is later than the
/// redirect. A trace entry is stamped with the offset-zero `at`. The previous
/// instruction retires on that same edge, ahead of the new decode. A debugger
/// stop on the instruction therefore uses the next edge ([`ProbeEvent::Insn`]
/// is stamped `at + 1`), so that the cut holds the retirement and the first
/// byte's consumption and none of the instruction's own work.
pub struct InstructionByte<'a> {
    pub at: Time,
    pub pc: u32,
    pub offset: u8,
    pub byte: u8,
    /// State before consuming this byte. Offset zero is the instruction-start snapshot.
    pub registers: &'a top_tlcs900::Registers,
}

/// What the sound Z80 reports to a traced or stoppable run, besides its probe events.
///
/// Both items arrive in the order the CPU produces them, on the Z80's own edges.
#[derive(Clone, Copy, Debug)]
pub enum SoundEvent {
    /// An instruction starts. `bytes` are the first four bytes at `pc` as the Z80 sees them,
    /// read without side effects from the shared RAM (bytes outside it read as zero), and
    /// `registers` are the registers before the instruction. The matching
    /// [`ProbeEvent::Insn`] follows this event.
    Instruction {
        at: u64,
        pc: u16,
        bytes: [u8; 4],
        registers: top_bus::observe::Z80Sample,
    },
    /// A call, return or interrupt entry committed, or an ordinary instruction retired.
    Stack(top_bus::observe::StackBoundary),
    /// One byte of the instruction in decode was consumed from `addr` of the Z80's map:
    /// the opcode and any prefix, displacement and immediate operand, in decode order. The
    /// event comes right before the [`ProbeEvent::After`] of the same bus cycle, so an
    /// observer can tell an operand read from a data read. It follows the
    /// [`SoundEvent::Instruction`] of its instruction.
    Byte { addr: u16 },
}

/// An element boundary inside a block repeat that continues (`LDIR`, `LDDR`, `CPIR`, `CPDR`
/// and the other repeating forms). The instruction decoded once and iterates in the core
/// without a refetch, so this is the only place a debugger can see between two elements.
///
/// Timing is the core's own: the event carries no extra clocks and adds none. The final
/// element, and a repeat an interrupt cuts short, are ordinary retirements and are not
/// reported here.
pub struct InstructionIteration<'a> {
    /// The edge of the boundary. The completed element's last beat ends at or before it.
    pub at: Time,
    /// The address of the repeating instruction.
    pub pc: u32,
    /// State after the completed element, with the count register already stepped.
    pub registers: &'a top_tlcs900::Registers,
}

/// The trace stream participates in the same mark and rewind as the observer's bus streams.
pub trait TraceObserver: Observer + Rewind {
    fn instruction_byte(&mut self, byte: InstructionByte<'_>);

    /// A sound-CPU observation. An observer of the main CPU alone ignores it.
    fn sound_event(&mut self, _: SoundEvent) {}

    /// Whether the observer asked to see every element of a block repeat. Polled once per
    /// element boundary, never per bus beat. Off by default.
    fn iterations(&self) -> bool {
        false
    }

    /// An element boundary of a block repeat that continues, when `iterations` is on.
    fn instruction_iteration(&mut self, _: InstructionIteration<'_>) {}
}

impl System<Ngp> {
    #[must_use]
    pub fn ngp_instruction_address(&self) -> u32 {
        self.machine.sys.cpu.instruction_address()
    }

    /// The sound Z80's registers at the cut.
    #[must_use]
    pub fn ngp_sound_registers(&self) -> top_z80::Registers {
        self.machine.sys.sound.state().regs
    }

    /// The address of the sound Z80 instruction in flight, else the next one.
    #[must_use]
    pub fn ngp_sound_instruction_address(&self) -> u16 {
        let sound = &self.machine.sys.sound;
        sound.debug_location(false).unwrap_or(sound.state().regs.pc)
    }

    /// One byte of the sound Z80's map without side effects: the shared RAM at `0000h..=0FFFh`
    /// and the mailbox latch at `8000h`. Every other address is a device or open, and answers
    /// `None`.
    #[must_use]
    pub fn ngp_sound_peek(&self, address: u16) -> Option<u8> {
        let m = &self.machine.sys;
        match address {
            0..=0xfff => Some(m.memory.shared.bytes()[usize::from(address)]),
            0x8000 => Some(m.board.mailbox),
            _ => None,
        }
    }

    /// Observe instruction bytes while running through the usual retained-cut path.
    pub fn run_ngp_traced<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
    ) -> RunOutcome<O::Reason> {
        self.run_until(&mut TraceExec(observer), target, recovery)
    }

    /// [`Self::run_ngp_traced`] while publishing the indexed pairs of a retained interval.
    pub fn run_ngp_traced_with_audio<O: TraceObserver>(
        &mut self,
        observer: &mut O,
        target: Time,
        recovery: &mut Slot<Machine>,
        audio: &mut dyn top_bus::av::AudioSink,
    ) -> RunOutcome<O::Reason> {
        self.run_ngp_with_audio(&mut TraceExec(observer), target, recovery, audio)
    }
}

struct TraceExec<'a, O>(&'a mut O);

impl<O: TraceObserver> Exec for TraceExec<'_, O> {
    type Obs = O;
    const STEPPED: bool = false;
    const NGP_TRACE: bool = O::ENABLED;
    const NGP_ITERATIONS: bool = O::ENABLED;

    fn ngp_instruction_byte(&mut self, byte: InstructionByte<'_>) {
        self.0.instruction_byte(byte);
    }

    fn ngp_sound_event(&mut self, event: super::SoundEvent) {
        self.0.sound_event(event);
    }

    fn ngp_iterations(&self) -> bool {
        self.0.iterations()
    }

    fn ngp_iteration(&mut self, event: InstructionIteration<'_>) {
        self.0.instruction_iteration(event);
    }

    fn observer(&mut self) -> Option<&mut O> {
        Some(self.0)
    }

    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }

    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }

    fn stopping(&self) -> bool {
        false
    }

    fn resumed(&self, _: &ProbeEvent) -> bool {
        false
    }
}

impl System<Ngp> {
    /// Run to an exclusive cut or to the earliest armed stop before it.
    ///
    /// The observer sees every instruction start as a [`ProbeEvent::Insn`] stamped one edge
    /// after its first byte is consumed (preceded by its offset-zero
    /// [`InstructionByte`]) and every committed
    /// data or stack access as a [`ProbeEvent::After`]. A micro-DMA transfer
    /// carries no instruction address.
    pub fn run_ngp_stoppable<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        self.ngp_stop(&mut NgpInspect(exec), target, recovery, ceiling, None)
    }

    /// [`Self::run_ngp_stoppable`] while publishing the indexed pairs of the retained interval.
    ///
    /// A provisional pass is discarded and replayed. Only the pass that stays is published,
    /// and the one-tick tie probe at the cut is not.
    pub fn run_ngp_stoppable_with_audio<O, R>(
        &mut self,
        exec: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
        audio: &mut dyn top_bus::av::AudioSink,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        self.ngp_stop(
            &mut NgpInspect(exec),
            target,
            recovery,
            ceiling,
            Some(audio),
        )
    }

    #[allow(clippy::too_many_lines)] // Keep the anchor, replay and journal commit in one transaction.
    fn ngp_stop<O, R>(
        &mut self,
        exec: &mut NgpInspect<'_, O>,
        target: Time,
        recovery: &mut Slot<Machine>,
        ceiling: &mut Slot<Machine>,
        mut audio: Option<&mut dyn top_bus::av::AudioSink>,
    ) -> RunOutcome<R>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        let from = self.cut();
        if Ngp::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if !exec.0.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| ceiling.check(&self.machine))
            .and_then(|()| self.save(recovery))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        if let Some(history) = exec.0.history {
            if history.instance != self.machine.instance()
                || history.epoch != self.debug_epoch
                || history.cut != from
            {
                exec.0.invalidate_history();
            } else if history.admissions != self.debug_admissions {
                exec.0.resume.clear();
            }
        }
        let entry = RunMark::take(exec);
        if audio.is_some() {
            self.ngp_pcm_arm();
        }
        self.machine.begin_provisional();
        let mut run = Execution::new_reference(exec, target, &TABLE);
        run.pass = Pass::Armed;
        run.from = from.edge;
        run.with_matches();
        let result = Ngp::run_interval(&mut self.machine.sys, &mut run, from.edge, target);
        let through = run.through;
        let stop_at = run.stop_at;
        let mut ties = Vec::new();
        take_ties(&mut run.requests, stop_at, &mut ties);
        drop(run);
        if result.is_err() {
            // A fault before any stop: let the ordinary runner retain the
            // faulting prefix, with the same observer stream. The provisional
            // pairs are not that interval.
            if audio.is_some() {
                self.ngp_pcm_discard();
            }
            entry.restore(exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            exec.0.stopping = false;
            if audio.is_some() {
                self.ngp_pcm_arm();
            }
            let outcome = self.run_until(exec, target, recovery);
            exec.0.stopping = true;
            let keep = matches!(outcome, RunOutcome::MediaFault { .. });
            if let Some(audio) = audio.as_mut() {
                let (first, frames) = self.ngp_pcm_steal();
                if keep {
                    Self::ngp_pcm_restore(first, &frames, *audio);
                }
            }
            return match outcome {
                RunOutcome::Reached(_) => RunOutcome::StateError(StateError::Layout),
                RunOutcome::Stopped { .. } | RunOutcome::DeviceStopped { .. } => {
                    unreachable!("a run without stop requests cannot stop")
                }
                RunOutcome::UnknownHardware { cut, evidence } => {
                    RunOutcome::UnknownHardware { cut, evidence }
                }
                RunOutcome::MediaFault { cut, fault } => RunOutcome::MediaFault { cut, fault },
                RunOutcome::InvalidTarget => RunOutcome::InvalidTarget,
                RunOutcome::InvalidPolicy => RunOutcome::InvalidPolicy,
                RunOutcome::AuditError(error) => RunOutcome::AuditError(error),
                RunOutcome::StateError(error) => RunOutcome::StateError(error),
            };
        }
        let cut = Time::ngp(stop_at);
        if through.is_some_and(|edge| edge >= cut.edge) {
            // The armed pass may have run past the stop. Replay the retained prefix
            // and publish only that prefix.
            if audio.is_some() {
                self.ngp_pcm_discard();
            }
            entry.restore(exec);
            if let Err(error) = top_state::load(&mut self.machine, recovery) {
                return RunOutcome::StateError(error);
            }
            self.machine.begin_provisional();
            if audio.is_some() {
                self.ngp_pcm_arm();
            }
            let mut retained = Execution::new_reference(exec, cut, &TABLE);
            retained.pass = Pass::Retain;
            retained.from = from.edge;
            retained.with_matches();
            let replay = Ngp::run_interval(&mut self.machine.sys, &mut retained, from.edge, cut);
            take_ties(&mut retained.requests, cut.edge, &mut ties);
            drop(retained);
            if replay.is_err() {
                if audio.is_some() {
                    self.ngp_pcm_discard();
                }
                return RunOutcome::StateError(StateError::Layout);
            }
        }
        self.machine.set_cut(cut);
        // The tie probe runs one tick past the cut and then reloads. Its pairs are not
        // part of the retained interval.
        let stolen = audio.is_some().then(|| self.ngp_pcm_steal());
        if let Err(error) = self.ngp_equal_cut(exec, ceiling, cut, &mut ties) {
            entry.restore(exec);
            return match top_state::load(&mut self.machine, recovery) {
                Ok(()) => RunOutcome::StateError(error),
                Err(error) => RunOutcome::StateError(error),
            };
        }
        if let (Some(audio), Some((first, frames))) = (audio.as_mut(), stolen) {
            Self::ngp_pcm_restore(first, &frames, *audio);
        }
        exec.0.history = Some(DebugHistory {
            instance: self.machine.instance(),
            epoch: self.debug_epoch,
            admissions: self.debug_admissions,
            cut,
        });
        if cut != from {
            exec.0.resume.clear();
        }
        let mut stops = flatten(ties, |_| None);
        stops.sort_by_key(|s| (s.at.edge, site_order(s.site), s.occurrence, s.rule_id));
        stops.dedup_by_key(|s| (s.at, s.site, s.occurrence, s.rule_id));
        if stops.is_empty() {
            RunOutcome::Reached(cut)
        } else {
            RunOutcome::Stopped { cut, stops }
        }
    }

    /// Collect the events that share the exclusive endpoint without keeping them.
    fn ngp_equal_cut<O, R>(
        &mut self,
        exec: &mut NgpInspect<'_, O>,
        ceiling: &mut Slot<Machine>,
        cut: Time,
        ties: &mut Vec<Hit<Vec<RuleMatch<R>>>>,
    ) -> Result<(), StateError>
    where
        O: TraceObserver<Reason = Vec<RuleMatch<R>>>,
    {
        if cut.edge == u64::MAX {
            return Ok(());
        }
        self.save(ceiling)?;
        let mark = RunMark::take(exec);
        self.machine.begin_provisional();
        let end = Time::ngp(cut.edge + 1);
        let mut instant = Execution::new_reference(exec, end, &TABLE);
        instant.pass = Pass::Ties;
        instant.from = cut.edge;
        instant.with_matches();
        // A fault at the endpoint is reported by the next real run.
        let _ = Ngp::run_interval(&mut self.machine.sys, &mut instant, cut.edge, end);
        take_ties(&mut instant.requests, cut.edge, ties);
        drop(instant);
        mark.restore(exec);
        top_state::load(&mut self.machine, ceiling)
    }
}

/// An armed [`Inspect`] that forwards instruction bytes to its observer.
struct NgpInspect<'a, O: Observer>(&'a mut Inspect<O>);

impl<O: TraceObserver> Exec for NgpInspect<'_, O> {
    type Obs = O;
    const STEPPED: bool = false;
    const NGP_TRACE: bool = true;
    const NGP_ITERATIONS: bool = true;

    fn ngp_instruction_byte(&mut self, byte: InstructionByte<'_>) {
        self.0.obs.instruction_byte(byte);
    }

    fn ngp_sound_event(&mut self, event: super::SoundEvent) {
        self.0.obs.sound_event(event);
    }

    fn ngp_iterations(&self) -> bool {
        self.0.obs.iterations()
    }

    fn ngp_iteration(&mut self, event: InstructionIteration<'_>) {
        self.0.obs.instruction_iteration(event);
    }

    fn observer(&mut self) -> Option<&mut O> {
        Some(&mut self.0.obs)
    }

    fn table_kind(&self) -> TableKind {
        TableKind::Fast
    }

    fn steps(&self) -> NonZeroU32 {
        NonZeroU32::MAX
    }

    fn stopping(&self) -> bool {
        self.0.stopping
    }

    fn resumed(&self, event: &ProbeEvent) -> bool {
        Exec::resumed(&*self.0, event)
    }

    fn resume_set(&self) -> Option<&ResumeSet> {
        Some(&self.0.resume)
    }
}
