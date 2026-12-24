// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor and what it drives.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use top_gte::Gte;
use top_psx::{ConsoleProfile, DigitalPad, map::FIRMWARE_LEN};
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

    /// The stereo samples since the last call, 44,100 a second.
    pub fn take_audio(&mut self) -> Vec<[i16; 2]> {
        self.board.drain_audio().map(|(_, sample)| sample).collect()
    }

    /// Runs one instruction, then one part of a transfer if a DMA channel
    /// can run (ADR-0053 §4).
    ///
    /// # Errors
    /// Returns [`Horizon`] when emulated time has ended.
    pub fn step(&mut self) -> Result<Step, Horizon> {
        if self.board.edge() >= self.board.timebase().horizon() {
            return Err(Horizon);
        }
        self.cpu.set_irq(self.board.cpu_line());
        let step = self.cpu.step(&mut self.board, &mut self.geometry);
        self.board.finish(step.cycles);
        self.board.serve_transfer();
        Ok(step)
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
