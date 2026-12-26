// SPDX-License-Identifier: MPL-2.0
//! The processor and the board, stepped one machine cycle at a time.

use top_cp1610::{Cpu, Event, Snapshot};
use top_intv::profile::{BoardProfile, LaunchError};
use top_state::StateError;

use crate::{
    Board, Cartridge, Firmware, Units, board::Wired, output::BoardSink, state::Parameters,
};

/// An Intellivision at the start of a machine cycle.
pub struct Machine {
    cpu: Cpu,
    board: Board,
    params: Parameters,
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
        Self::power_on_with_units(
            profile,
            firmware,
            Units {
                cartridge,
                speech_rom: None,
            },
        )
    }

    /// Powers the machine on with optional pass-through peripherals.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware of the wrong size.
    pub fn power_on_with_units(
        profile: BoardProfile,
        firmware: Firmware,
        units: Units,
    ) -> Result<Self, LaunchError> {
        let board = Board::new_with_units(profile, firmware, units)?;
        let mut machine = Self {
            cpu: Cpu::cold(),
            params: Parameters::new(
                board.profile(),
                board.firmware(),
                board.cartridge(),
                board.voice(),
            ),
            board,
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
        self.cycle_with(&mut ())
    }

    /// [`Self::cycle`], delivering the picture and sound that end in it.
    pub fn cycle_with(&mut self, output: &mut impl BoardSink) -> Option<Event> {
        let lines = self.board.lines();
        let mut bus = Wired {
            board: &mut self.board,
            output,
        };
        self.cpu.cycle(&mut bus, lines)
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

    pub(crate) const fn params(&self) -> &Parameters {
        &self.params
    }

    pub(crate) fn restore_cpu(&mut self, state: &Snapshot) -> Result<(), StateError> {
        self.cpu.restore(state)
    }

    /// The board, for input: `board_mut().controllers`.
    pub fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }
}
