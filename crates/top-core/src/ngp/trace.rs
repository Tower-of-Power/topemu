// SPDX-License-Identifier: MPL-2.0
//! Everything the Pocket reports beyond the kernel's observer: instruction bytes, block
//! repeat elements and the sound CPU's stream.
//!
//! The board, the sound port and the scheduler are generic over a [`Tracing`] policy next to
//! the kernel's [`Exec`] policy. [`Untraced`] erases every call, and the ordinary
//! [`crate::Composition`] entry uses it. [`Traced`] hands the stream to the execution
//! policy's own observer, so the stream takes part in that observer's mark and rewind.
//! No other Pocket module names the trace members of an observer.

use core::num::NonZeroU32;
use top_bus::{Observer, ProbeEvent};
use top_state::Slot;
use top_time::Time;

use super::{KEY, Machine, Ngp, TABLE};
use crate::run::{Reason, RunMark};
use crate::{
    Composition, Exec, Execution, Inspect, ResumeSet, Rewind, RunFault, RunOutcome, System,
    TableKind,
};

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

/// Where the board sends the trace stream of a pass run under the policy `X`.
pub(super) trait Tracing<X: Exec> {
    /// Report instruction bytes and the sound CPU's stream.
    const BYTES: bool;
    /// Offer the element boundaries of block repeats. Off, the CPU never reaches the hook.
    const ITERATIONS: bool;

    fn instruction_byte(exec: &mut X, byte: InstructionByte<'_>);
    fn sound_event(exec: &mut X, event: SoundEvent);
    /// Whether the observer currently wants the boundaries offered by `ITERATIONS`.
    fn wants_iterations(exec: &mut X) -> bool;
    fn iteration(exec: &mut X, event: InstructionIteration<'_>);
}

/// No trace stream: ordinary runs, with or without a kernel observer.
pub(super) struct Untraced;

impl<X: Exec> Tracing<X> for Untraced {
    const BYTES: bool = false;
    const ITERATIONS: bool = false;

    fn instruction_byte(_: &mut X, _: InstructionByte<'_>) {}
    fn sound_event(_: &mut X, _: SoundEvent) {}
    fn wants_iterations(_: &mut X) -> bool {
        false
    }
    fn iteration(_: &mut X, _: InstructionIteration<'_>) {}
}

/// The stream goes to the policy's observer.
pub(super) struct Traced;

impl<X: Exec> Tracing<X> for Traced
where
    X::Obs: TraceObserver,
{
    const BYTES: bool = X::OBSERVED;
    const ITERATIONS: bool = X::OBSERVED;

    fn instruction_byte(exec: &mut X, byte: InstructionByte<'_>) {
        if let Some(observer) = exec.observer() {
            observer.instruction_byte(byte);
        }
    }
    fn sound_event(exec: &mut X, event: SoundEvent) {
        if let Some(observer) = exec.observer() {
            observer.sound_event(event);
        }
    }
    fn wants_iterations(exec: &mut X) -> bool {
        exec.observer()
            .is_some_and(|observer| observer.iterations())
    }
    fn iteration(exec: &mut X, event: InstructionIteration<'_>) {
        if let Some(observer) = exec.observer() {
            observer.instruction_iteration(event);
        }
    }
}

/// Deliver a probe with the observer's ordinary resume matching: a resumed probe reaches the
/// observer once, flagged. The kernel's default for an armed pass first matches a resumed
/// probe as if it were new, and a Pocket step would then stop where it starts.
#[inline]
pub(super) fn probe<X: Exec>(exec: &mut Execution<'_, X>, event: &ProbeEvent) {
    exec.probe_contextual(event, None, |observer, resumed, _| {
        observer.probe(event, resumed)
    });
}

/// A lent observer without stop requests.
pub(super) struct TraceExec<'a, O>(pub &'a mut O);

impl<O: TraceObserver> Exec for TraceExec<'_, O> {
    type Obs = O;
    const STEPPED: bool = false;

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

/// An armed [`Inspect`] at full speed, with its observer and resume keys.
pub(super) struct NgpInspect<'a, O: Observer>(pub &'a mut Inspect<O>);

impl<O: TraceObserver> Exec for NgpInspect<'_, O> {
    type Obs = O;
    const STEPPED: bool = false;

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

/// [`System::run_until`] for a traced run, with the same checks, recovery and outcomes.
///
/// The kernel's runner enters the board through [`Composition::run_interval`], which is
/// generic over every [`Exec`] and so cannot require a [`TraceObserver`].
pub(super) fn run_traced<X: Exec>(
    system: &mut System<Ngp>,
    exec: &mut X,
    target: Time,
    recovery: &mut Slot<Machine>,
) -> RunOutcome<Reason<X>>
where
    X::Obs: TraceObserver,
{
    let from = system.cut();
    if Ngp::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if exec.stopping() {
        return RunOutcome::InvalidPolicy;
    }
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| recovery.check(system.state()))
    {
        return RunOutcome::StateError(error);
    }
    if target == from {
        return RunOutcome::Reached(target);
    }
    if let Err(error) = system.save(recovery) {
        return RunOutcome::StateError(error);
    }
    let mark = RunMark::take(exec);
    let mut access = system.access(&KEY);
    let mut end = target;
    let mut stopped_by: Option<RunFault> = None;
    // A fault withdraws the interval, and a replay retains the prefix before it.
    loop {
        let mut pass = access.begin_pass();
        let mut run = Execution::new_reference(exec, end, &TABLE);
        let result = pass.machine_mut().run_to::<X, Traced>(&mut run);
        drop(run);
        let Err((at, fault)) = result else {
            pass.commit(end);
            return match stopped_by {
                None => RunOutcome::Reached(end),
                Some(fault) => faulted(end, fault),
            };
        };
        mark.restore(exec);
        if let Err(error) = access.restore_recovery(recovery) {
            return RunOutcome::StateError(error);
        }
        // A replay that faults again without getting shorter cannot make progress, so the
        // machine stays at the entry cut.
        if at.edge < from.edge || (stopped_by.is_some() && at.edge >= end.edge) {
            return faulted(from, fault);
        }
        end = at;
        stopped_by = Some(fault);
    }
}

fn faulted<R>(cut: Time, fault: RunFault) -> RunOutcome<R> {
    match fault {
        RunFault::UnknownHardware(evidence) => RunOutcome::UnknownHardware { cut, evidence },
        RunFault::Media(fault) => RunOutcome::MediaFault { cut, fault },
    }
}
