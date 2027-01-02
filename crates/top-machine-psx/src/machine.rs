// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor and what it drives.

use alloc::{boxed::Box, vec::Vec};
use core::fmt;

use top_disc::{DiscSet, LidAction, LidError, MediaFault};
use top_gte::Gte;
use top_psx::{
    ConsoleProfile, DigitalPad, MemoryCard, SerialTransceiver, card::CARD_LEN, map::FIRMWARE_LEN,
};
use top_r3000::{Coprocessor, Cpu, Step};
use top_time::Time;

use crate::{
    console::{self, Board},
    debug::{CdEvent, mode2},
    state::Parameters,
};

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

/// Why the machine did not go on. It stands at the end of a part of a step,
/// and nothing of the next part has happened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Halt {
    /// Emulated time has reached its end (ADR-0053 §2).
    Horizon,
    /// The host could not read a frame of the disc (crate note 18). Another
    /// call tries again.
    Media(MediaFault),
}

impl fmt::Display for Halt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Horizon => f.write_str("the emulated clock has reached its end"),
            Self::Media(fault) => {
                write!(
                    f,
                    "frame {} of {} cannot be read: {}",
                    fault.frame, fault.path, fault.reason
                )
            }
        }
    }
}

impl core::error::Error for Halt {}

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
    /// A console with a firmware image and a set of discs, the first of which
    /// is in the drive. The caller has identified the image
    /// (`top_psx::firmware`); only its size is checked here.
    ///
    /// # Errors
    /// Returns [`BuildError::FirmwareSize`] for an image of another size.
    pub fn new(
        profile: ConsoleProfile,
        firmware: Box<[u8]>,
        discs: DiscSet,
    ) -> Result<Self, BuildError> {
        if firmware.len() != FIRMWARE_LEN as usize {
            return Err(BuildError::FirmwareSize(firmware.len()));
        }
        Ok(Self {
            params: Parameters::new(profile, &firmware, &discs),
            cpu: Cpu::new(),
            geometry: Geometry(Gte::new()),
            board: console::board(&profile, firmware, discs),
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

    /// Hardware profile of this console (board revision, region, ports).
    #[must_use]
    pub const fn profile(&self) -> ConsoleProfile {
        *self.params.profile()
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

    /// Does one thing to the lid and the disc under it. A console starts with
    /// the lid closed.
    ///
    /// # Errors
    /// Refuses to move a disc under a closed lid, and a disc that is not in
    /// the set of this launch. Nothing changes then.
    pub fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        let now = self.board.edge();
        self.board.endpoint.move_lid(action, now)?;
        self.board.sync_interrupts();
        Ok(())
    }

    /// Whether the lid is open, and the position in the set of the disc in
    /// the drive.
    #[must_use]
    pub const fn lid(&self) -> (bool, Option<u8>) {
        let lid = &self.board.endpoint.lid;
        (lid.is_open(), lid.disc())
    }

    /// Plugs a digital pad into connector 0 or 1, or unplugs it.
    ///
    /// # Panics
    /// Panics for another connector.
    pub fn set_pad(&mut self, connector: usize, pad: Option<DigitalPad>) {
        self.board.endpoint.front.set_pad(connector, pad);
    }

    /// Sets the pressed buttons of a pad, as [`top_psx::pad::button`] bits.
    /// Nothing happens if no pad is plugged in there.
    pub fn set_buttons(&mut self, connector: usize, pressed: u16) {
        if let Some(pad) = self.board.endpoint.front.pad_mut(connector) {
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
        self.board.endpoint.front.set_card(slot, card);
        let memory = &mut self.board.endpoint.card_memory[slot];
        match contents {
            Some(contents) => memory.replace(contents),
            None => memory.erase(),
        }
        self.board.endpoint.card_units[slot] = [0; 32];
    }

    /// Puts the card with this tag into slot 0 or 1, as [`Self::set_card`].
    ///
    /// # Panics
    /// Panics for another slot.
    pub fn insert_card(&mut self, slot: usize, unit: [u8; 32], contents: &[u8; CARD_LEN]) {
        self.set_card(slot, Some(contents));
        self.board.endpoint.card_units[slot] = unit;
    }

    /// The contents of the card in slot 0 or 1, if there is one.
    #[must_use]
    pub fn card(&self, slot: usize) -> Option<&[u8]> {
        self.board.endpoint.front.cards().get(slot)?.as_ref()?;
        Some(self.board.endpoint.card_memory[slot].bytes())
    }

    /// Presses the reset button (crate note 16).
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        self.geometry = Geometry(Gte::new());
        self.board.reset();
    }

    /// Moves the reset button. The console starts again as it goes down
    /// (crate note 16). Returns whether it did.
    pub fn set_reset_button(&mut self, down: bool) -> bool {
        let pressed = down && !self.board.endpoint.reset_held;
        self.board.endpoint.reset_held = down;
        if pressed {
            self.reset();
        }
        pressed
    }

    /// Whether the reset button is down.
    #[must_use]
    pub const fn reset_button(&self) -> bool {
        self.board.endpoint.reset_held
    }

    /// The pressed buttons of the pad in connector 0 or 1, as
    /// [`top_psx::pad::button`] bits, if there is a pad.
    #[must_use]
    pub fn buttons(&self, connector: usize) -> Option<u16> {
        let pads = self.board.endpoint.front.pads();
        pads.get(connector)?.as_ref().map(DigitalPad::buttons)
    }

    /// The same console switched off and on (crate note 20).
    pub(crate) fn switched_on(&self) -> Self {
        let params = self.params.detached();
        Self {
            cpu: Cpu::new(),
            geometry: Geometry(Gte::new()),
            board: console::switched_on(&self.board, params.profile()),
            params,
        }
    }

    /// Attached SIO1 transceiver when running on the serial link bench.
    #[must_use]
    pub const fn serial_link(&self) -> Option<&SerialTransceiver> {
        self.board.endpoint.serial_link.as_ref()
    }

    /// Data sector in the drive pipeline (0 newest, 1 previous).
    #[must_use]
    pub fn cd_sector(&self, age: usize) -> Option<&[u8; mode2::SECTOR_BYTES]> {
        self.board.endpoint.cd_sector(age)
    }

    /// Pending response at this edge, including one caused by opening the lid.
    #[must_use]
    pub fn cd_response(&self) -> Option<CdEvent> {
        self.board.endpoint.cd_response(self.board.edge())
    }

    /// The stereo frames since the last call, 48,000 a second.
    pub fn take_audio(&mut self) -> Vec<[i16; 2]> {
        core::mem::take(&mut self.board.frames)
    }

    /// Runs one instruction, then one uninterrupted part of a transfer if a
    /// DMA channel can run (ADR-0053 §4).
    ///
    /// # Errors
    /// Returns [`Halt`] if the machine cannot go on. The instruction may have
    /// run by then, with a part of its transfer still to come.
    pub fn step(&mut self) -> Result<Step, Halt> {
        self.finish_stop()?;
        self.ready()?;
        let step = self.instruction();
        self.board.endpoint.end_part();
        self.finish_stop()?;
        Ok(step)
    }

    fn finish_stop(&mut self) -> Result<(), Halt> {
        while self.board.stopped > 0 {
            self.advance()?;
        }
        Ok(())
    }

    /// Whether the next part can run. The disc is read here, before anything
    /// happens in it.
    pub(crate) fn ready(&mut self) -> Result<(), Halt> {
        if self.board.edge() < self.board.timebase().horizon() {
            self.board.endpoint.fetch().map_err(Halt::Media)
        } else {
            Err(Halt::Horizon)
        }
    }

    /// Runs one part of a step: an instruction, or some of the time in which
    /// a transfer stops the processor (crate note 12).
    ///
    /// # Errors
    /// Returns [`Halt`] if the machine cannot go on.
    pub fn advance(&mut self) -> Result<(), Halt> {
        self.ready()?;
        if self.board.stopped > 0 {
            self.board.pass_stop();
        } else {
            self.instruction();
        }
        self.board.endpoint.end_part();
        Ok(())
    }

    /// Runs one part of a step like [`Machine::advance`], or many in place of
    /// one: a stretch of instructions that no device takes part in, or words
    /// of a write to the graphics chip, up to the first that reaches `target`,
    /// a tick of the time grid ([`top_psx::board`], notes 22 and 23). Returns
    /// the number of parts that it stands for.
    pub(crate) fn advance_to(&mut self, target: u64) -> Result<u32, Halt> {
        self.ready()?;
        if self.board.stopped > 0 {
            let parts = self.board.pass_words(target);
            self.board.endpoint.end_part();
            return Ok(parts);
        }
        self.board.begin_stretch(target);
        self.cpu.set_irq(self.board.cpu_line());
        let steps = self.cpu.run(&mut self.board, &mut self.geometry);
        // The stretch has charged every clock already.
        self.finish_instruction(0);
        self.board.endpoint.end_part();
        Ok(steps)
    }

    fn instruction(&mut self) -> Step {
        self.cpu.set_irq(self.board.cpu_line());
        let step = self.cpu.step(&mut self.board, &mut self.geometry);
        self.finish_instruction(step.cycles);
        step
    }

    /// Brings the devices to the end of an instruction and begins the transfer
    /// that comes after it.
    pub(crate) fn finish_instruction(&mut self, cycles: u32) {
        self.board.finish(cycles);
        self.board.finish_sound();
        self.board.serve_transfer();
    }

    /// Runs until at least `clocks` system clocks have passed.
    ///
    /// # Errors
    /// Returns [`Halt`] if the machine stops before that.
    pub fn run(&mut self, clocks: u64) -> Result<(), Halt> {
        let end = self.board.clock().saturating_add(clocks);
        while self.board.clock() < end {
            self.step()?;
        }
        Ok(())
    }
}
