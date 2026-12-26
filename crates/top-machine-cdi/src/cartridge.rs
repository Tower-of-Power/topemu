// SPDX-License-Identifier: MPL-2.0
//! The pluggable Digital Video Cartridge (`22ER9141/20`, VMPEG): 1 MiB system
//! RAM, 128 KiB ROM, 512 KiB video decoder DRAM, pixel clock select and
//! decoder DRAM gate (plan ticket G2; ADR-0054 §3 path `[6, 1, 0, 0]`).

extern crate alloc;

use alloc::sync::Arc;

use top_cdi::dvc;
use top_state::{MemBlock, MemClass, MemId};

use crate::board::LaunchError;

/// Instance path of the Digital Video Cartridge (ADR-0054 §3).
pub(crate) const DVC_PATH: [u8; 4] = [6, 1, 0, 0];

const SYSTEM_RAM_ID: MemId = MemId {
    path: DVC_PATH,
    key: 1,
};

const DECODER_DRAM_ID: MemId = MemId {
    path: DVC_PATH,
    key: 2,
};

/// Unmapped or write-only register reads return `$FFFF` (note 5 of the crate
/// header).
const UNDRIVEN_WORD: u16 = 0xffff;
const UNDRIVEN_BYTE: u8 = 0xff;

/// A Digital Video Cartridge fitted in the Mono-I expansion slot.
pub(crate) struct Cartridge {
    rom: Arc<[u8]>,
    system_ram: MemBlock,
    decoder_dram: MemBlock,
    pub(crate) state: dvc::State,
}

impl Cartridge {
    /// Powers on a cartridge with a 128 KiB big-endian CPU-order ROM image
    /// and cleared RAM.
    ///
    /// # Errors
    ///
    /// Refuses a ROM image whose length is not [`dvc::ROM_BYTES`].
    pub(crate) fn new(rom: Arc<[u8]>) -> Result<Self, LaunchError> {
        if rom.len() != dvc::ROM_BYTES {
            return Err(LaunchError::CartridgeRomSize(rom.len()));
        }
        Ok(Self {
            rom,
            system_ram: MemBlock::new(SYSTEM_RAM_ID, MemClass::Volatile, dvc::SYSTEM_RAM_BYTES),
            decoder_dram: MemBlock::new(
                DECODER_DRAM_ID,
                MemClass::Volatile,
                dvc::DECODER_DRAM_BYTES,
            ),
            state: dvc::State::RESET,
        })
    }

    /// The same cartridge after a power cycle: same ROM, cleared RAM, reset
    /// registers.
    pub(crate) fn power_cycled(&self) -> Result<Self, LaunchError> {
        Self::new(Arc::clone(&self.rom))
    }

    /// Resets register state on a board reset; RAM keeps its contents (note 8
    /// of the crate header).
    pub(crate) fn reset(&mut self) {
        self.state.reset();
    }

    #[must_use]
    pub(crate) fn rom(&self) -> &[u8] {
        &self.rom
    }

    #[must_use]
    pub(crate) fn system_ram(&self) -> &[u8] {
        self.system_ram.bytes()
    }

    #[must_use]
    pub(crate) fn decoder_dram(&self) -> &[u8] {
        self.decoder_dram.bytes()
    }

    #[must_use]
    pub(crate) const fn state(&self) -> dvc::State {
        self.state
    }

    pub(crate) fn read_byte(&self, target: dvc::Target) -> u8 {
        match target {
            dvc::Target::SystemRam { offset } => self.system_ram.bytes()[offset as usize],
            dvc::Target::Rom { offset } => self.rom[offset as usize],
            dvc::Target::DecoderDram { offset } if self.state.decoder_dram_unlocked() => {
                self.decoder_dram.bytes()[offset as usize]
            }
            _ => UNDRIVEN_BYTE,
        }
    }

    pub(crate) fn write_byte(&mut self, target: dvc::Target, value: u8) {
        match target {
            dvc::Target::SystemRam { offset } => {
                let stored = self.system_ram.set(offset as usize, value);
                debug_assert!(stored);
            }
            dvc::Target::DecoderDram { offset } if self.state.decoder_dram_unlocked() => {
                let stored = self.decoder_dram.set(offset as usize, value);
                debug_assert!(stored);
            }
            _ => {}
        }
    }

    #[must_use]
    pub(crate) const fn read_register(&self, _target: dvc::Target) -> u16 {
        UNDRIVEN_WORD
    }

    pub(crate) fn write_register(&mut self, target: dvc::Target, value: u16, lanes: u16) {
        self.state.write_register(target, value, lanes);
    }

    pub(crate) fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.system_ram);
        f(&self.decoder_dram);
    }

    pub(crate) fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.system_ram);
        f(&mut self.decoder_dram);
    }
}
