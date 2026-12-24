// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor and what it drives.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use top_gte::Gte;
use top_psx::{ConsoleProfile, DigitalPad, MemoryCard, card::CARD_LEN, map::FIRMWARE_LEN};
use top_psx_cdc::Tray;
use top_r3000::{Coprocessor, Cpu, Step};
use top_time::Time;

use crate::{board::Board, state::Parameters};

/// Why a machine was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// The firmware image does not have 512 KiB. Holds its length.
    FirmwareSize(usize),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FirmwareSize(length) => {
                write!(
                    f,
                    "the firmware has {length} bytes instead of {FIRMWARE_LEN}"
                )
            }
        }
    }
}

impl core::error::Error for BuildError {}

/// Emulated time has reached its end (ADR-0053 §2). The machine did not
/// change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Horizon;

impl fmt::Display for Horizon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the emulated clock has reached its end")
    }
}

impl core::error::Error for Horizon {}

/// The geometry engine in the coprocessor socket.
#[derive(Clone, Debug)]
pub(crate) struct Geometry(pub(crate) Gte);

impl Coprocessor for Geometry {
    fn read_data(&mut self, index: u8) -> u32 {
        self.0.read_data(index)
    }

    fn write_data(&mut self, index: u8, value: u32) {
        self.0.write_data(index, value);
    }

    fn read_control(&mut self, index: u8) -> u32 {
        self.0.read_control(index)
    }

    fn write_control(&mut self, index: u8, value: u32) {
        self.0.write_control(index, value);
    }

    fn command(&mut self, operand: u32) -> u8 {
        self.0.command(operand).cycles
    }
}

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Cpu,
    pub(crate) geometry: Geometry,
    pub(crate) board: Board,
}

impl Machine {
    /// A console with a firmware image. The caller has identified the image
    /// (`top_psx::firmware`); only its size is checked here.
    ///
    /// # Errors
    /// Returns [`BuildError::FirmwareSize`] for an image of another size.
    pub fn new(profile: ConsoleProfile, firmware: Box<[u8]>) -> Result<Self, BuildError> {
        if firmware.len() != FIRMWARE_LEN as usize {
            return Err(BuildError::FirmwareSize(firmware.len()));
        }
        Ok(Self {
            params: Parameters::new(profile, &firmware),
            cpu: Cpu::new(),
            geometry: Geometry(Gte::new()),
            board: Board::new(profile, firmware),
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    #[must_use]
    pub const fn geometry(&self) -> &Gte {
        &self.geometry.0
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    #[cfg(test)]
    pub(crate) const fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }

    /// The present time.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::psx(self.board.edge())
    }

    /// Opens or closes the lid over the empty drive. A console starts with it
    /// closed.
    pub fn set_tray(&mut self, tray: Tray) {
        self.board.set_tray(tray);
    }

    /// Plugs a digital pad into connector 0 or 1, or unplugs it.
    ///
    /// # Panics
    /// Panics for another connector.
    pub fn set_pad(&mut self, connector: usize, pad: Option<DigitalPad>) {
        self.board.front.set_pad(connector, pad);
    }

    /// Sets the pressed buttons of a pad, as [`top_psx::pad::button`] bits.
    /// Nothing happens if no pad is plugged in there.
    pub fn set_buttons(&mut self, connector: usize, pressed: u16) {
        if let Some(pad) = self.board.front.pad_mut(connector) {
            pad.set_buttons(pressed);
        }
    }

    /// Puts a memory card with these contents into slot 0 or 1, or takes the
    /// card out. The program sees a card that was just plugged in.
    ///
    /// # Panics
    /// Panics for another slot.
    pub fn set_card(&mut self, slot: usize, contents: Option<&[u8; CARD_LEN]>) {
        let card = contents.map(|_| MemoryCard::new());
        self.board.front.set_card(slot, card);
        let memory = &mut self.board.card_memory[slot];
        match contents {
            Some(contents) => memory.replace(contents),
            None => memory.erase(),
        }
    }

    /// The contents of the card in slot 0 or 1, if there is one.
    #[must_use]
    pub fn card(&self, slot: usize) -> Option<&[u8]> {
        self.board.front.cards().get(slot)?.as_ref()?;
        Some(self.board.card_memory[slot].bytes())
    }

    /// Presses the reset button (crate note 16).
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        self.geometry = Geometry(Gte::new());
        self.board.reset(self.params.profile());
    }

    /// The stereo frames since the last call, 48,000 a second.
    pub fn take_audio(&mut self) -> Vec<[i16; 2]> {
        core::mem::take(&mut self.board.frames)
    }

    /// Runs one instruction, then one uninterrupted part of a transfer if a
    /// DMA channel can run (ADR-0053 §4).
    ///
    /// # Errors
    /// Returns [`Horizon`] when emulated time has ended.
    pub fn step(&mut self) -> Result<Step, Horizon> {
        self.finish_stop()?;
        self.check_horizon()?;
        let step = self.instruction();
        self.finish_stop()?;
        Ok(step)
    }

    fn finish_stop(&mut self) -> Result<(), Horizon> {
        while self.board.stopped > 0 {
            self.advance()?;
        }
        Ok(())
    }

    const fn check_horizon(&self) -> Result<(), Horizon> {
        if self.board.edge() < self.board.timebase().horizon() {
            Ok(())
        } else {
            Err(Horizon)
        }
    }

    /// Runs one part of a step: an instruction, or some of the time in which
    /// a transfer stops the processor (crate note 12).
    ///
    /// # Errors
    /// Returns [`Horizon`] when emulated time has ended.
    pub fn advance(&mut self) -> Result<(), Horizon> {
        self.check_horizon()?;
        if self.board.stopped > 0 {
            self.board.pass_stop();
        } else {
            self.instruction();
        }
        Ok(())
    }

    fn instruction(&mut self) -> Step {
        self.cpu.set_irq(self.board.cpu_line());
        let step = self.cpu.step(&mut self.board, &mut self.geometry);
        self.board.finish(step.cycles);
        self.board.finish_sound();
        self.board.serve_transfer();
        step
    }

    /// Runs until at least `clocks` system clocks have passed.
    ///
    /// # Errors
    /// Returns [`Horizon`] when emulated time ends first.
    pub fn run(&mut self, clocks: u64) -> Result<(), Horizon> {
        let end = self.board.clock().saturating_add(clocks);
        while self.board.clock() < end {
            self.step()?;
        }
        Ok(())
    }
}
