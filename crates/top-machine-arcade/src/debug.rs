// SPDX-License-Identifier: MPL-2.0
//! Debugger access to a board: its processors, its address spaces, the events
//! of an observed run and the board's part of the kernel's stoppable run.
//!
//! A board takes part when it has an implementation of [`Debuggable`] and its
//! `advance` reports to an observed [`Execution`]. The events of a processor
//! have its index in [`Debuggable::cpus`] as master:
//!
//! 1. Before an instruction: an `After` at [`STACK`] with the stack pointer
//!    in the low half of the data and the first word of the instruction in
//!    the high half, then `Insn`.
//! 2. After a data access: an `After` with the address on the bus of the
//!    processor. If that leads to a memory with its own space, a second
//!    `After` has the address there.

use alloc::vec::Vec;
use top_core::{
    CycleKind, Exec, Execution, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, RunFault, Size,
    run::{Pass, StopPlan},
};
use top_time::Time;

use crate::{Arcade, ArcadeMachine, Sink};

/// Instruction set of a processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Isa {
    T11,
    Mos6502,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    pub name: &'static str,
    pub isa: Isa,
    /// Index of its bus in [`Debuggable::spaces`].
    pub bus: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Space {
    pub name: &'static str,
    /// Number of bytes.
    pub size: u32,
    /// Whether a debugger can write every byte.
    pub memory: bool,
}

/// Why an edit was refused. Nothing changed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditError {
    /// No such target, or a value that does not fit.
    Invalid,
    /// The processor does not accept it at this cut.
    Busy,
}

/// The space of the event that comes before an instruction.
pub const STACK: u8 = 0xff;

/// The address of an access as an event carries it.
#[must_use]
pub const fn event_address(space: u8, address: u32) -> u32 {
    ((space as u32) << 24) | address
}

/// A board that a debugger can enter. Reads have no effect on it.
pub trait Debuggable {
    /// The processors, by master number.
    fn cpus(&self) -> &'static [Cpu];
    /// The address spaces. The first is the durable memory of the board.
    fn spaces(&self) -> &'static [Space];
    /// `None` past the end of the space.
    fn peek(&self, space: u8, address: u32) -> Option<u8>;
    /// Writes a byte of a memory, also through a bus that leads to it.
    /// Returns whether it did.
    fn poke(&mut self, space: u8, address: u32, data: u8) -> bool;
    fn registers(&self, cpu: u8) -> Vec<(&'static str, u16)>;
    /// Writes a register by the name that [`Self::registers`] gives.
    ///
    /// # Errors
    /// Refuses an unknown name, a value that does not fit, and a processor
    /// that is inside an instruction.
    fn set_register(&mut self, cpu: u8, name: &str, value: u32) -> Result<(), EditError>;
    /// Whether the processor is between two instructions.
    fn between_instructions(&self, cpu: u8) -> bool;
    /// When the processor does something next, from the cut on.
    fn next_at(&self, cpu: u8) -> u64;
    /// Line and dot of the beam.
    fn beam(&self) -> (u16, u16);
    /// When the next line starts.
    fn next_line(&self) -> u64;
}

impl ArcadeMachine {
    /// The debugger access of a board that has one.
    #[must_use]
    pub fn debuggable(&self) -> Option<&dyn Debuggable> {
        match self {
            Self::AtariSystem2(cabinet) => Some(&**cabinet),
            _ => None,
        }
    }

    pub(crate) fn debuggable_mut(&mut self) -> Option<&mut dyn Debuggable> {
        match self {
            Self::AtariSystem2(cabinet) => Some(&mut **cabinet),
            _ => None,
        }
    }
}

/// A sink that can take back what it got after a mark.
pub trait Retain: Sink {
    type Mark;
    fn mark(&self) -> Self::Mark;
    fn rewind(&mut self, mark: &Self::Mark);
}

/// A data access, as a board reports it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Access {
    pub master: u8,
    pub bus: u8,
    pub address: u32,
    pub place: Option<(u8, u32)>,
    pub size: Size,
    pub data: u32,
    pub write: bool,
    pub pc: Option<u32>,
    pub at: u64,
}

pub(crate) fn report_access<X: Exec>(run: &mut Execution<'_, X>, access: &Access) {
    if !X::OBSERVED {
        return;
    }
    let bus = Some((access.bus, access.address));
    for (space, address) in [bus, access.place].into_iter().flatten() {
        run.probe(&ProbeEvent::After {
            master: access.master,
            addr: event_address(space, address),
            size: access.size,
            pc: access.pc,
            data: access.data,
            kind: if access.write {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            at: access.at,
        });
    }
}

pub(crate) fn report_instruction<X: Exec>(
    run: &mut Execution<'_, X>,
    master: u8,
    pc: u16,
    [stack, opcode]: [u16; 2],
    at: u64,
) {
    if !X::OBSERVED {
        return;
    }
    run.probe(&ProbeEvent::After {
        master,
        addr: event_address(STACK, 0),
        size: Size::Long,
        pc: None,
        data: (u32::from(opcode) << 16) | u32::from(stack),
        kind: CycleKind::Write,
        at,
    });
    run.probe(&ProbeEvent::Insn {
        master,
        pc: pc.into(),
        at,
    });
}

/// The board's part of the kernel's stoppable driver.
pub(crate) struct Stops<'a, S> {
    pub output: &'a mut S,
}

impl<O, R, S> StopPlan<Arcade, O, R> for Stops<'_, S>
where
    O: Observer<Reason = Vec<RuleMatch<R>>> + Rewind,
    S: Retain,
{
    type OutputMark = S::Mark;

    fn mark_output(&mut self) -> S::Mark {
        self.output.mark()
    }

    fn rewind_output(&mut self, mark: &S::Mark) {
        self.output.rewind(mark);
    }

    fn execute(
        &mut self,
        machine: &mut ArcadeMachine,
        run: &mut Execution<'_, Inspect<O>>,
        _: Time,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        if run.pass() == Pass::Ties {
            machine.advance(run, &mut ());
        } else {
            machine.advance(run, self.output);
        }
        Ok(())
    }

    fn equality_target(&self, _: &ArcadeMachine, cut: Time) -> Option<Time> {
        cut.edge.checked_add(1).map(Time::arcade)
    }
}
