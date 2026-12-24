// SPDX-License-Identifier: MPL-2.0
//! Cartridge `FlashRAM`: 128 KiB in 8 sectors of 128 pages of 128 bytes
//! (`doc-verified` \[21] where nothing else is said).
//!
//! # Register map
//!
//! Offsets are from the start of the save memory, `0x0800_0000`. The chip has
//! one register, the command, which is write-only and lies at `0x1_0000`. A
//! command is a 32-bit word; the upper byte selects it.
//!
//! ```text
//! 0x3C  the next erase takes the whole chip
//! 0x4B  the next erase takes the sector of the page in bits 9 to 0
//! 0x78  erase; ignored without one of the two above
//! 0xA5  program the page in bits 9 to 0 from the page buffer
//! 0xB4  reads and writes go to the page buffer
//! 0xD2  reads give the status
//! 0xE1  reads give the identifier
//! 0xF0  reads give the data; also the state after power-up
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. The chip takes an address once and counts by itself, see
//!    [`CartridgeBus::latch`](crate::pi::CartridgeBus::latch). A read of the
//!    data goes round inside a block of 32 KiB.
//! 2. The older chips count in 16-bit words: their address is half of the
//!    byte offset. See [`Model::word_address`].
//! 3. Status and identifier do not depend on the address, only on the number
//!    of words read. The status repeats in every word. After the 8 bytes of
//!    the identifier the Macronix chips start again and the Matsushita chip
//!    repeats the last word.
//! 4. A read of the status from offset `0x1_0000` on finds no answer on the
//!    bus, nor does any later read before the next command. The Matsushita
//!    chip does the same with the identifier.
//! 5. Erase and program switch to the status. An erase sets bits, a program
//!    clears them. The page buffer is all ones after power-up and after a
//!    program. A write to it replaces the bytes, except on the Matsushita
//!    chip, where it can only clear bits.
//! 6. Status bits: 7 ready, 3 erase succeeded, 2 program succeeded, 1 erase
//!    in progress, 0 program in progress. On the Macronix chips bits 3 and 2
//!    are set from the start and only a failure clears them; no failure
//!    exists here. On the Matsushita chip success sets them, and a write
//!    while the status is selected clears them.
//! 7. A command during an erase or a program is ignored (`reference` \[22]).
//!
//! The data changes when the operation starts. Until it ends every read gives
//! the status, so nobody can see that.
//!
//! What is not modelled is listed in U-5180.

#![allow(
    clippy::cast_possible_truncation,
    reason = "the constants and the ten bits of a page number fit"
)]

use top_state::pod_struct;

use crate::SAVE_FLASH_BYTES;
use crate::clock::RCP_HZ;

/// Bytes in a page and in the page buffer.
pub const PAGE_BYTES: usize = 128;
const SECTOR_BYTES: usize = 128 * PAGE_BYTES;

/// Offset of the command register, and of the reads without an answer
/// (quirk 4).
const COMMAND: u32 = 0x1_0000;
/// Offsets that the chip decodes.
const OFFSET_MASK: u32 = 0x1_ffff;

/// Status bits (quirk 6).
pub mod status {
    pub const READY: u8 = 1 << 7;
    pub const ERASED: u8 = 1 << 3;
    pub const PROGRAMMED: u8 = 1 << 2;
    pub const ERASING: u8 = 1 << 1;
    pub const PROGRAMMING: u8 = 1 << 0;
}

/// What reads give.
mod mode {
    pub const DATA: u8 = 0;
    pub const STATUS: u8 = 1;
    pub const IDENTIFIER: u8 = 2;
    pub const PAGE: u8 = 3;
}

/// What the next erase takes: nothing, the chip, or `SECTOR` plus a sector.
mod setup {
    pub const NONE: u8 = 0;
    pub const CHIP: u8 = 1;
    pub const SECTOR: u8 = 2;
}

/// The chips that were built into cartridges. Software reads the identifier,
/// and some titles accept a few of them only, so the title decides.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Model {
    Mx29L0000,
    Mx29L0001,
    Mx29L1100,
    /// The default is the choice of \[22]; no source names one.
    #[default]
    Mx29L1101A,
    Mx29L1101B,
    Mx29L1101C,
    Mn63F8Mpn,
}

impl Model {
    /// The four words that an identifier read gives.
    #[must_use]
    pub const fn identifier(self) -> [u16; 4] {
        let (maker, device) = match self {
            Self::Mx29L0000 => (0xc2, 0x00),
            Self::Mx29L0001 => (0xc2, 0x01),
            Self::Mx29L1100 => (0xc2, 0x1e),
            Self::Mx29L1101A => (0xc2, 0x1d),
            Self::Mx29L1101B => (0xc2, 0x84),
            Self::Mx29L1101C => (0xc2, 0x8e),
            Self::Mn63F8Mpn => (0x32, 0xf1),
        };
        [0x1111, 0x8001, maker, device]
    }

    /// Whether the chip counts in 16-bit words (quirk 2).
    #[must_use]
    pub const fn word_address(self) -> bool {
        matches!(self, Self::Mx29L0000 | Self::Mx29L0001 | Self::Mx29L1100)
    }

    const fn matsushita(self) -> bool {
        matches!(self, Self::Mn63F8Mpn)
    }

    /// RCP cycles of an erase of a sector, an erase of the chip and a program.
    /// The page gives them for the MX29L1100 and the MN63F8MPN; the other
    /// Macronix chips take those of the first (`reference` \[22]).
    const fn cycles(self) -> [u32; 3] {
        /// RCP cycles in 100 microseconds.
        const UNIT: u32 = (RCP_HZ / 10_000) as u32;
        if self.matsushita() {
            [2800 * UNIT, 3000 * UNIT, 3 * UNIT]
        } else {
            [850 * UNIT, 850 * UNIT, 35 * UNIT]
        }
    }
}

/// The state of the chip except its data, which the cartridge owns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Flash {
    mode: u8,
    setup: u8,
    status: u8,
    /// Reads find no answer until the next command (quirk 4).
    silent: bool,
    /// Upper half of a command.
    command: u16,
    /// Byte offset that the chip has reached in the burst.
    position: u32,
    /// Words read in the burst.
    words: u32,
    page: [u8; PAGE_BYTES],
    /// RCP cycles until the operation ends; 0 when there is none.
    left: u32,
}

impl Default for Flash {
    fn default() -> Self {
        Self::new(Model::default())
    }
}

impl Flash {
    /// The chip after power-up.
    #[must_use]
    pub const fn new(model: Model) -> Self {
        let good = if model.matsushita() {
            0
        } else {
            status::ERASED | status::PROGRAMMED
        };
        Self {
            mode: mode::DATA,
            setup: setup::NONE,
            status: status::READY | good,
            silent: false,
            command: 0,
            position: 0,
            words: 0,
            page: [0xff; PAGE_BYTES],
            left: 0,
        }
    }

    /// Lets RCP cycles pass.
    pub const fn pass(&mut self, cycles: u32) {
        if self.left == 0 {
            return;
        }
        self.left = self.left.saturating_sub(cycles);
        if self.left == 0 {
            if self.status & status::ERASING != 0 {
                self.status |= status::ERASED;
            }
            if self.status & status::PROGRAMMING != 0 {
                self.status |= status::PROGRAMMED;
            }
            self.status &= !(status::ERASING | status::PROGRAMMING);
            self.status |= status::READY;
        }
    }

    /// RCP cycles until the operation in progress ends.
    #[must_use]
    pub const fn next_event(&self) -> Option<u32> {
        if self.left == 0 {
            None
        } else {
            Some(self.left)
        }
    }

    /// Takes the offset of a burst.
    pub const fn latch(&mut self, model: Model, offset: u32) {
        let offset = offset & OFFSET_MASK & !1;
        self.position = if model.word_address() {
            (offset << 1) & OFFSET_MASK
        } else {
            offset
        };
        self.words = 0;
    }

    /// Reads the next word of the burst, which is at `offset` for the
    /// interface. `None` is a bus without an answer.
    pub fn read(&mut self, model: Model, offset: u32, data: &[u8]) -> Option<u16> {
        let upper = offset & OFFSET_MASK >= COMMAND;
        let selected =
            self.mode == mode::STATUS || self.mode == mode::IDENTIFIER && model.matsushita();
        self.silent |= upper && selected;
        if self.silent {
            return None;
        }
        let word = self.words;
        self.words = self.words.wrapping_add(1);
        let position = self.position as usize;
        self.advance();
        Some(match self.mode {
            mode::STATUS => u16::from(self.status),
            mode::IDENTIFIER => {
                let index = if model.matsushita() {
                    word.min(3)
                } else {
                    word & 3
                };
                model.identifier()[index as usize]
            }
            mode::PAGE => word_at(&self.page, position % PAGE_BYTES),
            _ => word_at(data, position),
        })
    }

    /// Writes the next word of the burst, which is at `offset` for the
    /// interface.
    pub fn write(&mut self, model: Model, offset: u32, value: u16, data: &mut [u8]) {
        let position = (self.position as usize % PAGE_BYTES) & !1;
        self.advance();
        match offset & OFFSET_MASK {
            COMMAND => self.command = value,
            offset if offset == COMMAND + 2 => self.execute(model, value, data),
            _ if self.mode == mode::PAGE => {
                let bytes = &mut self.page[position..position + 2];
                for (byte, new) in bytes.iter_mut().zip(value.to_be_bytes()) {
                    *byte = if model.matsushita() { *byte & new } else { new };
                }
            }
            _ if self.mode == mode::STATUS && model.matsushita() => {
                self.status &= !(status::ERASED | status::PROGRAMMED);
            }
            _ => {}
        }
    }

    /// Moves on by one word, inside 32 KiB (quirk 1).
    const fn advance(&mut self) {
        self.position = self.position & !0x7fff | (self.position + 2) & 0x7fff;
    }

    /// Runs the command whose lower half is `low`.
    fn execute(&mut self, model: Model, low: u16, data: &mut [u8]) {
        self.silent = false;
        if self.left != 0 {
            return;
        }
        let page = usize::from(low & 0x3ff);
        let [sector_cycles, chip_cycles, program_cycles] = model.cycles();
        match self.command >> 8 {
            0x3c => self.setup = setup::CHIP,
            0x4b => self.setup = setup::SECTOR + (page / 128) as u8,
            0x78 => {
                let (bytes, cycles) = match self.setup {
                    setup::NONE => return,
                    setup::CHIP => (0..SAVE_FLASH_BYTES, chip_cycles),
                    sector => {
                        let start = usize::from(sector - setup::SECTOR) * SECTOR_BYTES;
                        (start..start + SECTOR_BYTES, sector_cycles)
                    }
                };
                if let Some(bytes) = data.get_mut(bytes) {
                    bytes.fill(0xff);
                }
                self.setup = setup::NONE;
                self.start(status::ERASING, cycles);
            }
            0xa5 => {
                let start = page * PAGE_BYTES;
                if let Some(bytes) = data.get_mut(start..start + PAGE_BYTES) {
                    for (byte, new) in bytes.iter_mut().zip(self.page) {
                        *byte &= new;
                    }
                }
                self.page = [0xff; PAGE_BYTES];
                self.start(status::PROGRAMMING, program_cycles);
            }
            0xb4 => self.mode = mode::PAGE,
            0xd2 => self.mode = mode::STATUS,
            0xe1 => self.mode = mode::IDENTIFIER,
            0xf0 => self.mode = mode::DATA,
            _ => {}
        }
    }

    const fn start(&mut self, busy: u8, cycles: u32) {
        self.mode = mode::STATUS;
        self.status = self.status & !status::READY | busy;
        self.left = cycles;
    }
}

/// The big-endian word at an even offset; past the end it reads as zero.
fn word_at(bytes: &[u8], offset: usize) -> u16 {
    bytes
        .get(offset..offset + 2)
        .map_or(0, |word| u16::from_be_bytes([word[0], word[1]]))
}

pod_struct!(Flash {
    1 => mode: u8 => 0..4,
    2 => setup: u8 => 0..10,
    3 => status: u8,
    4 => silent: bool,
    5 => command: u16,
    6 => position: u32 => 0..0x2_0000,
    7 => words: u32,
    8 => page: [u8; PAGE_BYTES],
    9 => left: u32,
});
