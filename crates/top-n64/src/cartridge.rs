// SPDX-License-Identifier: MPL-2.0
//! The cartridge: ROM, save memory, and the EEPROM on the joybus.
//!
//! 1. The ROM starts at `0x1000_0000` in domain 1 and the save memory at
//!    `0x0800_0000` in domain 2 (`doc-verified` \[1], *Memory map*).
//!    Everything else is a bus without an answer, see [`open_bus`].
//! 2. A cartridge has at most one kind of save memory. The ROM does not say
//!    which, so the content does ([`SaveKind`]).
//! 3. An SRAM of 32 KiB repeats through the whole range. The board with three
//!    of them selects one with address bits 18 up, and each answers in the
//!    first 32 KiB of its 256 KiB (`reference` \[22]).
//! 4. The bytes of the save memory are not part of the state here. The
//!    machine owns them, gives them to a [`Slot`], and hands them out as the
//!    medium of the cartridge.

#![allow(clippy::cast_possible_truncation, reason = "the constants fit")]

use top_joybus::{
    Answer, Clock, Command, EEPROM_4K_BYTES, EEPROM_16K_BYTES, Eeprom, Reply, Request,
};
use top_state::pod_struct;

use crate::clock::RCP_HZ;
use crate::flash::{Flash, Model};
use crate::pi::{CartridgeBus, open_bus};
use crate::{SAVE_FLASH_BYTES, SAVE_SRAM_BYTES};

/// Start of the ROM on the cartridge bus.
pub const ROM_BASE: u32 = 0x1000_0000;
/// Start and last address of the save memory on the cartridge bus.
pub const SAVE_BASE: u32 = 0x0800_0000;
const SAVE_LAST: u32 = 0x0fff_ffff;

/// Banks of the cartridge with more than one SRAM.
const SRAM_BANKS: usize = 3;

/// RCP cycles that the EEPROM stores a block: 6 milliseconds, the longest
/// time that the page gives (`doc-verified` \[23]).
const EEPROM_CYCLES: u32 = (RCP_HZ * 6 / 1000) as u32;

/// The save memory of a cartridge.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SaveKind {
    #[default]
    None,
    Eeprom4k,
    Eeprom16k,
    Sram,
    SramBanked,
    Flash(Model),
}

impl SaveKind {
    /// Bytes of the medium.
    #[must_use]
    pub const fn bytes(self) -> usize {
        match self {
            Self::None => 0,
            Self::Eeprom4k => EEPROM_4K_BYTES,
            Self::Eeprom16k => EEPROM_16K_BYTES,
            Self::Sram => SAVE_SRAM_BYTES,
            Self::SramBanked => SRAM_BANKS * SAVE_SRAM_BYTES,
            Self::Flash(_) => SAVE_FLASH_BYTES,
        }
    }
}

/// The state of the save chips, without their data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Chips {
    pub eeprom: Eeprom,
    /// RCP cycles until the EEPROM has stored its block.
    pub eeprom_left: u32,
    pub flash: Flash,
}

impl Default for Chips {
    fn default() -> Self {
        Self::blank()
    }
}

impl Chips {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            eeprom: Eeprom::default(),
            eeprom_left: 0,
            flash: Flash::default(),
        }
    }
}

pod_struct!(Chips { 1 => eeprom: Eeprom, 2 => eeprom_left: u32, 3 => flash: Flash });

impl Chips {
    /// The chips after power-up.
    #[must_use]
    pub fn new(kind: SaveKind) -> Self {
        let model = match kind {
            SaveKind::Flash(model) => model,
            _ => Model::default(),
        };
        Self {
            eeprom: Eeprom::default(),
            eeprom_left: 0,
            flash: Flash::new(model),
        }
    }

    /// Lets RCP cycles pass.
    pub const fn pass(&mut self, cycles: u32) {
        self.flash.pass(cycles);
        self.eeprom_left = self.eeprom_left.saturating_sub(cycles);
        if self.eeprom_left == 0 {
            self.eeprom.busy = false;
        }
    }

    /// RCP cycles until a chip finishes its work.
    #[must_use]
    pub fn next_event(&self) -> Option<u32> {
        let eeprom = (self.eeprom_left != 0).then_some(self.eeprom_left);
        eeprom.into_iter().chain(self.flash.next_event()).min()
    }
}

/// The cartridge in the slot, as the machine plugs it into the board.
#[derive(Debug)]
pub struct Slot<'a> {
    /// The ROM in the byte order of the console: the first byte is the upper
    /// half of the first bus word.
    pub rom: &'a [u8],
    pub kind: SaveKind,
    /// The medium, of [`SaveKind::bytes`] bytes.
    pub save: &'a mut [u8],
    pub chips: &'a mut Chips,
    /// Optional battery-backed real-time clock on joybus channel 4
    /// (commands `0x06` to `0x08`).
    pub clock: Option<&'a mut Clock>,
}

impl Slot<'_> {
    /// Answers on the joybus channel of the cartridge.
    pub fn answer(&mut self, request: Request<'_>, reply: &mut Reply) -> Answer {
        let has_eeprom = matches!(self.kind, SaveKind::Eeprom4k | SaveKind::Eeprom16k);
        if !has_eeprom && self.clock.is_none() {
            return Answer::NoDevice;
        }
        let Request::Command(sent) = request else {
            // What the reset signal does to the chips is not documented. It
            // does nothing here.
            return Answer::Silent;
        };
        if matches!(
            sent.first().copied().and_then(Command::decode),
            Some(Command::ClockInfo | Command::ReadClock | Command::WriteClock)
        ) {
            // Wait on U-5199 for whether an absent clock replies zeroes or stays silent.
            return match self.clock.as_deref_mut() {
                Some(clock) => clock.answer(sent, reply).into(),
                None => Answer::Silent,
            };
        }
        if !has_eeprom {
            return Answer::NoDevice;
        }
        let was_busy = self.chips.eeprom.busy;
        let length = self.chips.eeprom.answer(sent, reply, self.save);
        if self.chips.eeprom.busy && !was_busy {
            self.chips.eeprom_left = EEPROM_CYCLES;
        }
        length.into()
    }

    /// Place in the medium of an SRAM address, or `None` where no chip
    /// answers (rule 3).
    const fn sram(&self, offset: u32) -> Option<usize> {
        let inside = offset as usize % SAVE_SRAM_BYTES;
        match self.kind {
            SaveKind::Sram => Some(inside),
            SaveKind::SramBanked => {
                let bank = (offset >> 18) as usize;
                if bank < SRAM_BANKS && offset & 0x3_ffff < SAVE_SRAM_BYTES as u32 {
                    Some(bank * SAVE_SRAM_BYTES + inside)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// What an address selects.
enum Target {
    Rom(usize),
    Save(u32),
    Nothing,
}

const fn target(address: u32) -> Target {
    match address {
        SAVE_BASE..=SAVE_LAST => Target::Save(address - SAVE_BASE),
        ROM_BASE.. => Target::Rom((address - ROM_BASE) as usize),
        _ => Target::Nothing,
    }
}

impl CartridgeBus for Slot<'_> {
    fn latch(&mut self, address: u32) {
        if let (Target::Save(offset), SaveKind::Flash(model)) = (target(address), self.kind) {
            self.chips.flash.latch(model, offset);
        }
    }

    fn read(&mut self, address: u32) -> u16 {
        let word = |bytes: &[u8], offset: usize| {
            let word = bytes.get(offset..offset.checked_add(2)?)?;
            Some(u16::from_be_bytes([word[0], word[1]]))
        };
        let answer = match (target(address), self.kind) {
            (Target::Rom(offset), _) => word(self.rom, offset),
            (Target::Save(offset), SaveKind::Flash(model)) => {
                self.chips.flash.read(model, offset, self.save)
            }
            (Target::Save(offset), _) => {
                self.sram(offset).and_then(|offset| word(self.save, offset))
            }
            (Target::Nothing, _) => None,
        };
        answer.unwrap_or_else(|| open_bus(address))
    }

    fn write(&mut self, address: u32, value: u16) {
        let Target::Save(offset) = target(address) else {
            return;
        };
        if let SaveKind::Flash(model) = self.kind {
            self.chips.flash.write(model, offset, value, self.save);
        } else if let Some(offset) = self.sram(offset) {
            if let Some(bytes) = self.save.get_mut(offset..offset + 2) {
                bytes.copy_from_slice(&value.to_be_bytes());
            }
        }
    }
}
