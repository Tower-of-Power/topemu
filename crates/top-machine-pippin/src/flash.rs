// SPDX-License-Identifier: MPL-2.0
//! The flash storage of the board (crate note 30): an `Am29F010` with one byte
//! in the top lane of each word.
//!
//! # Wires
//!
//! ```text
//! chip address lines 16 to 0   address lines 18 to 2 of the processor
//! chip data lines 7 to 0       lines 0 to 7 of the top byte lane: reversed
//! ```
//!
//! `reference` (MAME `43299ee9`, `apple/pippin.cpp` 21-24 and 142-163;
//! U-5080). The other three lanes have no chip: they read ones, and what is
//! written there is lost (`choice`, as for an address that nothing answers).
//! An access of more than one word is one access to the chip for each word,
//! in the order of the addresses.

use top_am29f010::{Flash, State};
use top_ppc::Size;
use top_state::{MemBlock, MemId};
use top_time::PippinTimebase;

/// Ticks in a microsecond.
pub(crate) const MICROSECOND: u64 = PippinTimebase::TICKS_PER_SECOND / 1_000_000;
const _: () = assert!(MICROSECOND * 1_000_000 == PippinTimebase::TICKS_PER_SECOND);

/// The chip on its byte lane.
pub struct Storage(Flash);

impl Storage {
    pub(crate) fn new() -> Self {
        let array = MemId {
            path: [9, 0, 0, 0],
            key: 1,
        };
        Self(Flash::new(array, MICROSECOND))
    }

    #[must_use]
    pub const fn chip(&self) -> &Flash {
        &self.0
    }

    pub(crate) fn set_image(&mut self, image: &[u8]) -> bool {
        self.0.set_image(image)
    }

    pub(crate) const fn array_mut(&mut self) -> &mut MemBlock {
        self.0.array_mut()
    }

    pub(crate) const fn load(&mut self, state: State) {
        self.0.load_state(state);
    }

    /// Runs the chip to tick `now` and the changes on it.
    pub(crate) fn run(&mut self, now: u64) {
        self.0.run(now);
    }

    /// Reads at the tick to which the chip has run.
    pub(crate) fn read(&mut self, offset: u32, size: Size) -> u64 {
        (offset..offset + size.bytes()).fold(0, |value, at| {
            let byte = if at % 4 == 0 {
                self.0.read(at / 4).reverse_bits()
            } else {
                0xFF
            };
            value << 8 | u64::from(byte)
        })
    }

    /// Writes at tick `now`, to which the chip has run.
    pub(crate) fn write(&mut self, now: u64, offset: u32, size: Size, value: u64) {
        let bytes = value.to_be_bytes();
        let bytes = &bytes[8 - size.bytes() as usize..];
        for (at, byte) in (offset..).zip(bytes) {
            if at % 4 == 0 {
                self.0.write(now, at / 4, byte.reverse_bits());
            }
        }
    }
}

#[cfg(test)]
#[path = "flash_tests.rs"]
mod tests;
