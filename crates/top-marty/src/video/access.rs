// SPDX-License-Identifier: MPL-2.0
//! Processor and DMA access to video memory \[1, section 4] (quirks 31, 37 and
//! 38): the two linear windows, the write mask at ports `0458h`-`045Bh`, and the
//! waits.

use top_state::{MemBlock, Pod, StateError};

use super::layer::{VRAM_SIZE, View};
use crate::clock::CPU;
use crate::map::{Location, Region};

/// Processor hold of a read cycle, beyond the two clocks of a cycle.
pub const READ_WAIT: u64 = wait(1298);
/// The same for a write cycle.
pub const WRITE_WAIT: u64 = wait(868);
/// The same for the second and later cycles of one read operand, which overlap
/// the cycle before.
pub const NEXT_READ_WAIT: u64 = wait(1298 - 458);

/// Grid ticks in a number of 1/256 processor clocks, to the nearest tick. The
/// numbers above are fitted to measured loops, `single-source (Geartowns)`
/// \[1, section 3.3].
const fn wait(parts: u64) -> u64 {
    (parts * CPU + 128) / 256
}

/// Place in video memory of a bus cycle, in the order that the layers read.
/// None outside the two linear windows.
#[must_use]
pub const fn locate(Location { region, offset }: Location) -> Option<usize> {
    match region {
        Region::VramTwoLayers => Some(offset as usize & (VRAM_SIZE - 1)),
        Region::VramOneLayer => Some(View::Whole.locate(offset)),
        _ => None,
    }
}

/// Read a byte, or a word at an even place. The mask has no effect.
#[must_use]
pub fn read(vram: &MemBlock, place: usize, word: bool) -> u16 {
    let byte = |place| vram.get(place).unwrap_or(0xff);
    let high = if word { byte(place | 1) } else { 0 };
    u16::from_le_bytes([byte(place), high])
}

/// The write mask: a bit that is zero keeps the bit in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct WriteMask {
    /// Port `0458h`. Bit 0 selects the half that the data ports reach.
    #[id(1)]
    index: u8,
    /// One byte for each byte of a 32-bit group.
    #[id(2)]
    bytes: [u8; 4],
}

impl Default for WriteMask {
    fn default() -> Self {
        Self {
            index: 0,
            bytes: [0xff; 4],
        }
    }
}

impl WriteMask {
    /// All four lanes in memory order, regardless of the selected word.
    #[must_use]
    pub const fn bytes(&self) -> [u8; 4] {
        self.bytes
    }

    /// Read a port.
    #[must_use]
    pub fn read_port(&self, port: u16) -> u8 {
        match port {
            0x0458 => self.index,
            0x045a | 0x045b => self.bytes[self.selected(port)],
            _ => 0xff,
        }
    }

    /// Write a port.
    pub fn write_port(&mut self, port: u16, value: u8) {
        match port {
            0x0458 => self.index = value & 3,
            0x045a | 0x045b => self.bytes[self.selected(port)] = value,
            _ => {}
        }
    }

    const fn selected(self, port: u16) -> usize {
        (self.index as usize & 1) * 2 + (port as usize & 1)
    }

    /// Write a byte, or a word at an even place, through the mask.
    pub fn write(&self, vram: &mut MemBlock, place: usize, value: u16, word: bool) {
        let old = read(vram, place, word);
        let mask = u16::from_le_bytes([self.bytes[place & 3], self.bytes[(place | 1) & 3]]);
        let bytes = ((old & !mask) | (value & mask)).to_le_bytes();
        let written = vram.write(place, &bytes[..=usize::from(word)]);
        debug_assert!(written, "a place outside video memory");
    }

    /// Check a loaded state.
    ///
    /// # Errors
    /// No sequence of accesses leads to the state.
    pub fn validate(&self) -> Result<(), StateError> {
        if self.index < 4 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

#[cfg(test)]
mod tests;
