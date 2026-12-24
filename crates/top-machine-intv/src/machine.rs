// SPDX-License-Identifier: MPL-2.0
//! The processor and the board, stepped one instruction at a time.

use top_cp1610::{Cpu, Event, Step};
use top_intv::profile::{BoardProfile, LaunchError};

use crate::{Board, Cartridge, Firmware};

/// An Intellivision at an instruction boundary.
#[derive(Clone, Debug)]
pub struct Machine {
    cpu: Cpu,
    board: Board,
}

impl Machine {
    /// Powers the machine on and runs the reset entry.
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
        self.cpu.reset(&mut self.board);
    }

    /// Runs one instruction, one interrupt entry, or one bus request to its
    /// end.
    pub fn step(&mut self) -> Step {
        let lines = self.board.lines();
        let step = self.cpu.step(&mut self.board, lines);
        if step.event == Event::BusGranted {
            return Step {
                cycles: self.board.grant_bus(),
                ..step
            };
        }
        step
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
