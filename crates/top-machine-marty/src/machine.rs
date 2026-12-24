// SPDX-License-Identifier: MPL-2.0
//! The console: the processor on the board, and a run to a target tick.
//!
//! # Rules
//!
//! 1. **Boundary.** Between two steps of the processor the board looks once at
//!    what waits for it: first the reset, then the level of the interrupt line.
//!    Events at the tick of the boundary count. The console has no source for
//!    the non-maskable interrupt, `consensus` \[3]\[4].
//! 2. **Reset.** A reset of the processor starts at the boundary. The rest of
//!    the board goes on.
//! 3. **Halt.** While the processor waits for an interrupt, the board looks
//!    again at the first processor clock at or after [`Board::wake`].
//! 4. **Shutdown.** The board answers it with a reset.
//! 5. **Target.** A run ends before its target: no cycle and no event at the
//!    target or later has happened. Any split of a run into targets gives the
//!    same machine, picture and sound.
//!
//! \[3] and \[4] are the references of [`top_marty`].

use top_i386::{Cpu, Event, Feature};
use top_marty::{memory::Memory, pad::Unit};
use top_state::MemId;

use crate::board::{Board, Cycles, Launch, Sink};
use crate::state::Parameters;
use crate::step::{Defect, Progress, Steps};

const RECORD: MemId = MemId {
    path: [1, 1, 0, 0],
    key: 1,
};

/// Why a machine cannot go on. Each further run gives the same fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The processor needs something that it does not have yet.
    Missing(Feature),
    /// A defect of the emulator.
    Defect(Defect),
}

/// An FM Towns Marty with empty drives, an empty card slot and no keyboard.
pub struct Machine {
    pub(crate) steps: Steps<Cpu>,
    pub(crate) board: Board,
    /// Target of the last run.
    pub(crate) reached: u64,
    pub(crate) params: Parameters,
}

impl Machine {
    /// Switch the console on.
    #[must_use]
    pub fn new(launch: Launch) -> Self {
        Self {
            params: Parameters::new(&launch),
            steps: Steps::new(Cpu::reset(), 0, RECORD),
            board: Board::new(launch),
            reached: 0,
        }
    }

    /// Run until just before a tick. Does nothing if an earlier run went as far.
    ///
    /// # Errors
    /// The machine cannot go on.
    pub fn run(&mut self, target: u64, sink: &mut impl Sink) -> Result<(), Fault> {
        if target <= self.reached {
            return Ok(());
        }
        while self
            .steps
            .boundary()
            .is_none_or(|boundary| boundary < target)
        {
            let level = self
                .steps
                .boundary()
                .is_some_and(|boundary| self.look(boundary, sink));
            let mut cycles = Cycles {
                board: &mut self.board,
                sink,
            };
            let progress = self.steps.run(level, self.reached, target, &mut cycles);
            match progress.map_err(Fault::Defect)? {
                Progress::Open => break,
                Progress::Complete(Event::Instruction | Event::Interrupt(_)) => {}
                Progress::Complete(Event::Halted) => {
                    self.steps.rest_until(self.board.wake().min(target));
                }
                Progress::Complete(Event::Shutdown) => self.board.shut_down(),
                Progress::Complete(Event::Missing(feature)) => return Err(Fault::Missing(feature)),
            }
        }
        self.board.finish(target - 1, sink);
        self.reached = target;
        Ok(())
    }

    /// Look at what waits for the processor. Returns the level of the interrupt
    /// line.
    fn look(&mut self, boundary: u64, sink: &mut impl Sink) -> bool {
        if self.board.take_reset() {
            if let Some(processor) = self.steps.processor_mut() {
                *processor = Cpu::reset();
            }
            self.steps.rest_until(boundary);
        }
        self.board.interrupt(boundary, sink)
    }

    /// Target of the last run: the tick that comes next.
    #[must_use]
    pub const fn time(&self) -> u64 {
        self.reached
    }

    /// The processor at the start of the open step, or of the next one.
    #[must_use]
    pub const fn processor(&self) -> &Cpu {
        self.steps.processor()
    }

    /// The memories and their map.
    #[must_use]
    pub const fn memory(&self) -> &Memory {
        self.board.memory()
    }

    /// The unit in pad port 0 or 1, to change what the player holds.
    pub const fn unit_mut(&mut self, port: usize) -> &mut Unit {
        &mut self.board.pads_mut().units[port & 1]
    }

    /// Whether software switched the console off. The machine still runs.
    #[must_use]
    pub const fn power_off(&self) -> bool {
        self.board.power_off()
    }
}

#[cfg(test)]
mod speed;
#[cfg(test)]
pub(crate) mod tests;
