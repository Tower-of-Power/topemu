// SPDX-License-Identifier: MPL-2.0
//! The processor and the board, stepped one machine cycle at a time.

use top_cp1610::{Cpu, Event};
use top_intv::profile::{BoardProfile, LaunchError};

use crate::{Board, Cartridge, Firmware};

/// An Intellivision at the start of a machine cycle.
#[derive(Clone, Debug)]
pub struct Machine {
    cpu: Cpu,
    board: Board,
}

impl Machine {
    /// Powers the machine on, at the start of the reset sequence.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware of the wrong size.
    pub fn power_on(
        profile: BoardProfile,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
    ) -> Result<Self, LaunchError> {
        let mut machine = Self {
            cpu: Cpu::cold(),
            board: Board::new(profile, firmware, cartridge)?,
        };
        machine.reset();
        Ok(machine)
    }

    /// Hardware reset: the processor takes the reset address from the board.
    /// Memories, video registers and the cartridge keep their contents.
    pub fn reset(&mut self) {
        self.board.arm_reset();
        self.cpu.reset();
    }

    /// Runs one machine cycle (ADR-0050 §4). Returns what the processor
    /// finished in it, if anything.
    pub fn cycle(&mut self) -> Option<Event> {
        let lines = self.board.lines();
        self.cpu.cycle(&mut self.board, lines)
    }

    /// Runs to the next instruction boundary.
    pub fn step(&mut self) -> Event {
        loop {
            if let Some(event) = self.cycle() {
                return event;
            }
        }
    }

    /// The processor.
    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    /// The board.
    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// The board, for input: `board_mut().controllers`.
    pub fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }
}
