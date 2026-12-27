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
use top_marty::{memory::Memory, pad::Unit, rtc::Rtc};
use top_state::MemId;

use crate::board::{Board, Cycles, Launch, Sink};
use crate::disk::Disk;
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

/// The end of a run that a fault stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// Start of the step with the fault, or of the run if that is later. A
    /// machine at the target before the run reaches this tick without the
    /// fault.
    pub at: u64,
    pub fault: Fault,
}

/// An FM Towns Marty with an empty CD drive, an empty card slot and no keyboard.
pub struct Machine {
    pub(crate) steps: Steps<Cpu>,
    pub(crate) board: Board,
    /// Target of the last run.
    pub(crate) reached: u64,
    pub(crate) params: Parameters,
}

impl Machine {
    /// Switch the console on.
    ///
    /// # Errors
    /// Returns the board's error for unsupported hardware or media.
    pub fn new(launch: Launch) -> Result<Self, top_state::StateError> {
        let clock = launch.enhancements.cpu_clock.period();
        Ok(Self {
            params: Parameters::new(&launch),
            steps: Steps::with_clock(Cpu::reset(), 0, clock, RECORD),
            board: Board::new(launch)?,
            reached: 0,
        })
    }

    /// The board selected at launch.
    #[must_use]
    pub const fn model(&self) -> crate::Model {
        self.board.model()
    }

    /// The opt-in enhancements selected at launch.
    #[must_use]
    pub const fn enhancements(&self) -> crate::Enhancements {
        self.board.enhancements()
    }

    /// Run until just before a tick. Does nothing if an earlier run went as far.
    /// Returns the steps that the processor completed.
    ///
    /// # Errors
    /// The machine cannot go on.
    pub fn run(&mut self, target: u64, sink: &mut impl Sink) -> Result<u64, Stopped> {
        let mut completed = 0;
        if target <= self.reached {
            return Ok(completed);
        }
        while self
            .steps
            .boundary()
            .is_none_or(|boundary| boundary < target)
        {
            let at = self.steps.boundary().unwrap_or(0).max(self.reached);
            let stopped = |fault| Stopped { at, fault };
            let level = self
                .steps
                .boundary()
                .is_some_and(|boundary| self.look(boundary, sink));
            let mut cycles = Cycles {
                board: &mut self.board,
                sink,
            };
            let progress = self.steps.run(level, self.reached, target, &mut cycles);
            match progress.map_err(|defect| stopped(Fault::Defect(defect)))? {
                Progress::Open => break,
                Progress::Complete(Event::Instruction | Event::Interrupt(_)) => {}
                Progress::Complete(Event::Halted) => {
                    self.steps.rest_until(self.board.wake().min(target));
                }
                Progress::Complete(Event::Shutdown) => self.board.shut_down(),
                Progress::Complete(Event::Missing(feature)) => {
                    return Err(stopped(Fault::Missing(feature)));
                }
            }
            completed += 1;
        }
        self.board.finish(target - 1, sink);
        self.reached = target;
        Ok(completed)
    }

    /// Start of the open step, or of the next one.
    pub(crate) const fn step_start(&self) -> u64 {
        self.steps.state().boundary()
    }

    /// Look at what waits for the processor. Returns the level of the interrupt
    /// line.
    pub(crate) fn look(&mut self, boundary: u64, sink: &mut impl Sink) -> bool {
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

    /// The clock chip, at the last tick of the last run.
    #[must_use]
    pub const fn clock(&self) -> &Rtc {
        self.board.rtc()
    }

    /// The drive's disk position, including writes. None on a board without a drive.
    #[must_use]
    pub fn disk(&self) -> Option<&Disk> {
        self.board.drive.as_ref().map(|drive| &drive.disk)
    }

    /// The units and held levels at this cut, also after loading a state.
    #[must_use]
    pub const fn units(&self) -> &[Unit; 2] {
        &self.board.pads.units
    }

    /// Switch off and on without changing the media or consulting the host.
    ///
    /// # Errors
    /// Refuses a disk whose own writes cannot be put back.
    pub fn power_cycle(&self) -> Result<Launch, crate::ImageError> {
        let mut pads = self.board.pads;
        pads.reset();
        let disk = self.disk();
        let mut floppy = disk.and_then(Disk::image).cloned().map(Disk::from);
        if let (Some(disk), Some(copy)) = (disk, &mut floppy) {
            copy.load_overlay(&disk.overlay())?;
        }
        let [settings, backup] = self.memory().battery_backed();
        Ok(Launch {
            ram: self.memory().ram_size(),
            roms: self.memory().roms().clone(),
            serial_rom: self.board.system.serial_rom(),
            battery: crate::Battery {
                settings: Some(copy_memory(settings.bytes())?),
                backup: Some(copy_memory(backup.bytes())?),
            },
            clock: crate::Start::Kept {
                chip: self.clock().kept(),
                away: 0,
            },
            floppy,
            units: pads.units,
            power: self.params.power,
            enhancements: self.params.enhancements,
        })
    }

    /// The unit in pad port 0 or 1, to change what the player holds.
    pub const fn unit_mut(&mut self, port: usize) -> &mut Unit {
        &mut self.board.pads_mut().units[port & 1]
    }

    /// Whether the running field gave a line of a picture whose two fields show
    /// different lines.
    pub(crate) fn interlaced(&self) -> bool {
        self.board.video.given.interlaced()
    }

    /// Whether software switched the console off. The machine still runs.
    #[must_use]
    pub const fn power_off(&self) -> bool {
        self.board.power_off()
    }
}

fn copy_memory<const N: usize>(
    bytes: &[u8],
) -> Result<alloc::boxed::Box<[u8; N]>, crate::ImageError> {
    alloc::boxed::Box::<[u8]>::from(bytes)
        .try_into()
        .map_err(|_| crate::ImageError::Inconsistent)
}

#[cfg(test)]
mod speed;
#[cfg(test)]
pub(crate) mod tests;
