// SPDX-License-Identifier: MPL-2.0
//! Console address decode and the two RAMs (lib.rs map).

use top_state::Pod;

/// Bytes of scratch RAM at `$0100`.
pub const SCRATCH_SIZE: usize = 240;
/// Words of system RAM at `$0200`.
pub const SYSTEM_SIZE: usize = 352;
/// Words of the Executive ROM at `$1000`.
pub const EXECUTIVE_SIZE: usize = 4096;
/// Words of the Intellivision II Executive extension at `$0400`.
pub const EXTENSION_SIZE: usize = 256;
/// First word of the background table.
pub const BACKGROUND_TABLE: u16 = 0x0200;
/// Address the board supplies at reset.
pub const RESET_ADDRESS: u16 = 0x1000;
/// Address the board supplies for an interrupt.
pub const INTERRUPT_ADDRESS: u16 = 0x1004;
/// Value of an address nothing answers (U-4302).
pub const FLOATING_BUS: u16 = 0xffff;
/// Bits a 10-bit ROM drives.
pub const DECLE_MASK: u16 = 0x03ff;

/// A console device other than the STIC and its graphics memories, with
/// the offset inside it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Region {
    ScratchRam(u16),
    /// Sound chip, by address offset 0..=15 (see [`crate::psg`]).
    Psg(u16),
    SystemRam(u16),
    /// Intellivision II only.
    ExecutiveExtension(u16),
    Executive(u16),
}

/// The console device at `address`, if any. `extension` is true on boards
/// that carry the Executive extension ROM. The STIC is asked first by the
/// board; cartridge and peripherals answer what is left.
#[must_use]
pub const fn region(address: u16, extension: bool) -> Option<Region> {
    match address {
        0x0100..=0x01ef => Some(Region::ScratchRam(address - 0x0100)),
        0x01f0..=0x01ff => Some(Region::Psg(address - 0x01f0)),
        0x0200..=0x035f => Some(Region::SystemRam(address - 0x0200)),
        0x0400..=0x04ff if extension => Some(Region::ExecutiveExtension(address - 0x0400)),
        0x1000..=0x1fff => Some(Region::Executive(address - 0x1000)),
        _ => None,
    }
}

/// The two RAMs on the board.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Ram {
    #[id(1)]
    pub scratch: [u8; SCRATCH_SIZE],
    #[id(2)]
    pub system: [u16; SYSTEM_SIZE],
}

impl Ram {
    /// Deterministic power-on contents (U-4309).
    pub const COLD: Self = Self {
        scratch: [0; SCRATCH_SIZE],
        system: [0; SYSTEM_SIZE],
    };

    /// Reads scratch RAM; bits 15:8 are zero. `offset` comes from
    /// [`region`]; an offset outside the RAM reads the floating bus.
    #[must_use]
    pub fn read_scratch(&self, offset: u16) -> u16 {
        self.scratch
            .as_slice()
            .get(usize::from(offset))
            .map_or(FLOATING_BUS, |byte| u16::from(*byte))
    }

    /// Writes the low byte of `value` to scratch RAM.
    pub fn write_scratch(&mut self, offset: u16, value: u16) {
        if let Some(byte) = self.scratch.get_mut(usize::from(offset)) {
            *byte = value.to_le_bytes()[0];
        }
    }

    /// Reads system RAM. An offset outside the RAM reads the floating bus.
    #[must_use]
    pub fn read_system(&self, offset: u16) -> u16 {
        self.system
            .as_slice()
            .get(usize::from(offset))
            .copied()
            .unwrap_or(FLOATING_BUS)
    }

    /// Writes system RAM.
    pub fn write_system(&mut self, offset: u16, value: u16) {
        if let Some(word) = self.system.get_mut(usize::from(offset)) {
            *word = value;
        }
    }

    /// The twenty background words of card row `row` (0..=11), as the STIC
    /// copies them. Rows outside the table read as zero.
    #[must_use]
    pub fn background_row(&self, row: u8) -> [u16; 20] {
        let mut words = [0; 20];
        let start = usize::from(row) * 20;
        if let Some(source) = self.system.as_slice().get(start..start + 20) {
            words.copy_from_slice(source);
        }
        words
    }
}
