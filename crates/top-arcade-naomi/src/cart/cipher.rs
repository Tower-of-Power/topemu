// SPDX-License-Identifier: MPL-2.0
//! # The 315-5881 on an M2 cartridge board
//!
//! # Used in
//! NAOMI M2 cartridges whose game has compressed or enciphered data. The label
//! on the chip (317-xxxx-COM or -JPN) names the key inside.
//!
//! # Overview
//! The chip stands beside the ROM sockets, with 64 KiB of work RAM of its own.
//! It reads its source from the ROMs or from that RAM and gives the plain words
//! on one port. [`top_sega_315_5881`] is the chip. This module is the wiring.
//!
//! # Register / port map
//! ```text
//! PIO address latch with bit 30 set (bit 31 advances it, as for the ROM)
//!  4000 0000 | 2xxxx   W   work RAM at the low 16 bits, little-endian word
//!  4001 fff8           W   source address, low half
//!  4001 fffa           W   source address, high half
//!  4001 fffc           W   sequence key
//!  4001 fffe           R   next word of the stream
//! Source address, in words of two bytes, the first byte the high half
//!  0100 xxxx           work RAM at twice the low 15 bits
//!  other               ROM at twice the address, 8 MiB banks
//! ```
//!
//! # Behaviour and quirks
//! 1. A write to any of the three registers starts a new stream \[1]\[2].
//!    `consensus`, as is the port map.
//! 2. The chip reads the ROMs with the address bits as they are. The bank size
//!    that the host selects with bit 29 does not reach it \[1]\[2].
//! 3. The source of a stream wraps in the 64 KiB of work RAM \[1]\[2].
//! 4. A word is ready as soon as the host reads the port (`choice`, U-5848).
//! 5. Address bits 18 to 29 select nothing. For writes this is `consensus`
//!    \[1]\[2]. For reads it is a `choice` (U-5848): one decoder serves both
//!    directions here, while \[1] and \[2] know no read but 4001 fffe.
//!
//! # Known unknowns
//! U-5848: reads at other offsets and by DMA, which answer all ones here, and
//! the contents of the RAM after a reset, which are zeros here as in \[1].
//!
//! # References
//! - \[1] MAME 163c0f30944484b8689670514e2d4e06ffbf1f40,
//!   `src/mame/sega/naomim2.cpp:105–215`.
//! - \[2] Flycast fca27f0acddac84e997ecf4bfb2e6e12a8df8ecc,
//!   `core/hw/naomi/naomi_cart.cpp:1040–1113`.

use super::{M2_MAP_MODE_BIT, population::Board};
use top_sega_315_5881::Sega315_5881;
use top_state::{MemBlock, MemClass, MemId};

#[cfg(test)]
mod tests;

/// Work RAM of the chip in a savestate.
pub const RAM_ID: MemId = MemId {
    path: [6, 0, 2, 0],
    key: 1,
};
const RAM_BYTES: usize = 0x1_0000;

const RAM_SELECT_BIT: u32 = 1 << 17;
const REGISTER_MASK: u32 = 0x1_FFFF;
const SOURCE_LOW: u32 = 0x1_FFF8;
const SOURCE_HIGH: u32 = 0x1_FFFA;
const SEQUENCE: u32 = 0x1_FFFC;
const DATA: u32 = 0x1_FFFE;
/// High half of a source address in the work RAM.
const RAM_SOURCE: u32 = 0x0100;

/// The chip and its work RAM.
pub struct CipherPort {
    chip: Sega315_5881,
    ram: MemBlock,
}

impl CipherPort {
    /// Fit a chip with the key that its label names.
    #[must_use]
    pub fn new(key: u32) -> Self {
        Self {
            chip: Sega315_5881::new(key),
            ram: MemBlock::new(RAM_ID, MemClass::Volatile, RAM_BYTES),
        }
    }

    #[must_use]
    pub const fn chip(&self) -> &Sega315_5881 {
        &self.chip
    }

    /// The chip, to restore a saved position into it.
    pub const fn chip_mut(&mut self) -> &mut Sega315_5881 {
        &mut self.chip
    }

    #[must_use]
    pub const fn ram(&self) -> &MemBlock {
        &self.ram
    }

    pub const fn ram_mut(&mut self) -> &mut MemBlock {
        &mut self.ram
    }

    pub(super) fn reset(&mut self) {
        self.chip.power_on();
        let cleared = self.ram.fill(0, RAM_BYTES, 0);
        debug_assert!(cleared);
    }

    /// A host write while the PIO latch holds `latch`, with bit 30 set.
    pub(super) fn write(&mut self, latch: u32, value: u16) {
        if latch & RAM_SELECT_BIT != 0 {
            let at = latch as usize & (RAM_BYTES - 2);
            let written = self.ram.write(at, &value.to_le_bytes());
            debug_assert!(written);
            return;
        }
        let source = self.chip.state().source();
        let sequence = self.chip.state().sequence();
        let half = u32::from(value);
        match latch & REGISTER_MASK {
            SOURCE_LOW => self.chip.begin((source & 0xFFFF_0000) | half, sequence),
            SOURCE_HIGH => self.chip.begin((source & 0xFFFF) | (half << 16), sequence),
            SEQUENCE => self.chip.begin(source, value),
            _ => {}
        }
    }

    /// A host read while the PIO latch holds `latch`, with bit 30 set.
    pub(super) fn read(&mut self, board: &Board, latch: u32) -> u16 {
        if selects_data(latch) {
            next_word(&mut self.chip, &self.ram, board)
        } else {
            0xFFFF
        }
    }

    /// What [`Self::read`] would give, without a step of the stream.
    pub(super) fn peek(&self, board: &Board, latch: u32) -> u16 {
        if selects_data(latch) {
            next_word(&mut self.chip.clone(), &self.ram, board)
        } else {
            0xFFFF
        }
    }
}

const fn selects_data(latch: u32) -> bool {
    latch & (RAM_SELECT_BIT | REGISTER_MASK) == DATA
}

fn next_word(chip: &mut Sega315_5881, ram: &MemBlock, board: &Board) -> u16 {
    loop {
        let word = source_word(ram, board, chip.state().source());
        if let Some(plain) = chip.clock(word) {
            return plain;
        }
    }
}

fn source_word(ram: &MemBlock, board: &Board, address: u32) -> u16 {
    if address >> 16 == RAM_SOURCE {
        let at = (address as usize * 2) & (RAM_BYTES - 2);
        return u16::from_be_bytes([0, 1].map(|half| ram.bytes()[at + half]));
    }
    let at = address.wrapping_mul(2);
    u16::from_be_bytes([at, at | 1].map(|at| board.byte(at, M2_MAP_MODE_BIT)))
}
