// SPDX-License-Identifier: MPL-2.0
//! The two caches (`official` \[1] ch. 11 and the `CACHE` instruction in
//! ch. 16; the rules marked (S) are also `hardware-verified` \[3],
//! `cop0/icache_cache.rs`, `cop0/icache_functional.rs` and
//! `cop0/dcache_cache.rs`).
//!
//! - Both are direct mapped, with 512 lines: 32 bytes for instructions and
//!   16 bytes for data. The virtual address selects the line and the tag is
//!   the physical page number.
//! - A line keeps its data until something replaces it. A store that is not
//!   cached, or a transfer by another device, does not change it (S).
//! - The data cache holds stores until its line is replaced or a `CACHE`
//!   operation writes it back (S).
//! - A line that becomes invalid keeps its page number, and loading the tag
//!   shows it (S). Loading the tag of a clean data line shows it as dirty
//!   (S).
//! - Writing back an instruction line that hits is unconditional (S).
//! - A reset does not change the caches.
//!
//! The contents at power-on are undefined; here every line is invalid and
//! zero. The operation codes that the manual does not list have no effect
//! here, which is not asserted as hardware behaviour (U-5104).

use top_state::pod_struct;

use crate::bus::{Access, Bus, DATA_LINE, INSTRUCTION_LINE, Port};

/// Lines of each cache.
pub const LINES: usize = 512;
/// Doublewords of an instruction line.
const INSTRUCTION_WORDS: usize = INSTRUCTION_LINE as usize / 8;
/// Doublewords of a data line.
const DATA_WORDS: usize = DATA_LINE as usize / 8;

/// Page number in a tag, in the layout of `TagLo`.
const PAGE: u32 = 0x0fff_ff00;
/// State of a tag: the line is valid.
const VALID: u32 = 2 << 6;
/// State of a tag: the data line differs from memory. Only with [`VALID`].
const DIRTY: u32 = 1 << 6;
const STATE: u32 = VALID | DIRTY;

/// Position of an access: the low bits of its virtual address, which select
/// the line, and its physical address.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    pub index: u32,
    pub physical: u32,
    pub cached: bool,
}

impl Place {
    /// The page number of the physical address as a tag holds it.
    const fn page(self) -> u32 {
        (self.physical >> 12) << 8
    }
}

/// Whether a tag is valid and holds the page of `place`.
const fn hits(tag: u32, place: Place) -> bool {
    tag & VALID != 0 && tag & PAGE == place.page()
}

/// Physical address of a line from its tag and its number.
const fn address(tag: u32, line: usize, bytes: u32) -> u32 {
    (tag & PAGE) << 4 | (line as u32 * bytes) & 0xfff
}

/// The instruction cache, 16 KiB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstructionCache {
    /// Tags in the layout of `TagLo`.
    pub tags: [u32; LINES],
    pub data: [u64; LINES * INSTRUCTION_WORDS],
}

/// The data cache, 8 KiB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DataCache {
    /// Tags in the layout of `TagLo`.
    pub tags: [u32; LINES],
    pub data: [u64; LINES * DATA_WORDS],
}

impl Default for InstructionCache {
    fn default() -> Self {
        Self {
            tags: [0; LINES],
            data: [0; LINES * INSTRUCTION_WORDS],
        }
    }
}

impl Default for DataCache {
    fn default() -> Self {
        Self {
            tags: [0; LINES],
            data: [0; LINES * DATA_WORDS],
        }
    }
}

impl InstructionCache {
    pub(crate) const fn line(place: Place) -> usize {
        (place.index / INSTRUCTION_LINE) as usize % LINES
    }

    pub(crate) const fn offset(place: Place) -> usize {
        (place.physical % INSTRUCTION_LINE / 4) as usize
    }

    fn fill(&mut self, port: &mut Port<'_, impl Bus>, place: Place) {
        let line = Self::line(place);
        let start = line * INSTRUCTION_WORDS;
        port.fill(
            Access::InstructionFill,
            place.physical & !(INSTRUCTION_LINE - 1),
            &mut self.data[start..start + INSTRUCTION_WORDS],
        );
        self.tags[line] = place.page() | VALID;
    }

    /// The word at `place` if the cache holds it.
    pub(crate) fn peek(&self, place: Place) -> Option<u32> {
        let line = Self::line(place);
        hits(self.tags[line], place).then(|| self.word(line, Self::offset(place)))
    }

    pub(crate) const fn word(&self, line: usize, offset: usize) -> u32 {
        let pair = self.data[line * INSTRUCTION_WORDS + offset / 2];
        (pair >> (32 * (!offset & 1))) as u32
    }

    /// The instruction word at `place`.
    pub(crate) fn fetch(&mut self, port: &mut Port<'_, impl Bus>, place: Place) -> u32 {
        let line = Self::line(place);
        if !hits(self.tags[line], place) {
            self.fill(port, place);
        }
        self.word(line, Self::offset(place))
    }

    /// One `CACHE` operation, bits 20..18 of the instruction.
    pub(crate) fn operate(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        code: u32,
        place: Place,
        tag_lo: &mut u32,
    ) {
        let line = Self::line(place);
        let hit = hits(self.tags[line], place);
        match code {
            // Index_Invalidate, Hit_Invalidate.
            0 => self.tags[line] &= PAGE,
            4 if hit => self.tags[line] &= PAGE,
            // Index_Load_Tag, Index_Store_Tag.
            1 => *tag_lo = self.tags[line],
            2 => self.tags[line] = *tag_lo & (PAGE | VALID),
            // Fill.
            5 => self.fill(port, place),
            // Hit_Write_Back.
            6 if hit => {
                let start = line * INSTRUCTION_WORDS;
                port.write_back(
                    Access::InstructionWriteBack,
                    address(self.tags[line], line, INSTRUCTION_LINE),
                    &self.data[start..start + INSTRUCTION_WORDS],
                );
            }
            _ => {}
        }
    }
}

impl DataCache {
    const fn line(place: Place) -> usize {
        (place.index / DATA_LINE) as usize % LINES
    }

    /// Word position within a resident line, without a fill or write-back.
    pub(crate) fn hit(&self, place: Place) -> Option<usize> {
        let line = Self::line(place);
        hits(self.tags[line], place).then(|| Self::position(place))
    }

    const fn position(place: Place) -> usize {
        Self::line(place) * DATA_WORDS + (place.physical % DATA_LINE / 8) as usize
    }

    /// Writes a line to memory when it differs from it. The line stays
    /// valid.
    fn clean(&mut self, port: &mut Port<'_, impl Bus>, line: usize) {
        let tag = self.tags[line];
        if tag & STATE == STATE {
            let start = line * DATA_WORDS;
            port.write_back(
                Access::DataWriteBack,
                address(tag, line, DATA_LINE),
                &self.data[start..start + DATA_WORDS],
            );
            self.tags[line] &= !DIRTY;
        }
    }

    /// Brings the line of `place` in and returns the doubleword's position.
    /// Returns `None` when another line had to be written back first: that was
    /// the request of this part, and the next part fills the line.
    fn find(&mut self, port: &mut Port<'_, impl Bus>, place: Place) -> Option<usize> {
        let line = Self::line(place);
        let start = line * DATA_WORDS;
        if !hits(self.tags[line], place) {
            self.clean(port, line);
            if port.used {
                return None;
            }
            port.fill(
                Access::DataFill,
                place.physical & !(DATA_LINE - 1),
                &mut self.data[start..start + DATA_WORDS],
            );
            self.tags[line] = place.page() | VALID;
        }
        Some(Self::position(place))
    }

    /// Loads `bytes` bytes into the low bits of the result, or returns `None`
    /// as [`Self::find`] does.
    pub(crate) fn read(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        place: Place,
        bytes: u32,
    ) -> Option<u64> {
        let at = self.find(port, place)?;
        Some(self.read_at(at, place.physical, bytes))
    }

    pub(crate) const fn read_at(&self, at: usize, physical: u32, bytes: u32) -> u64 {
        let (shift, mask) = lane(physical, bytes);
        self.data[at] >> shift & mask
    }

    /// Stores the low `bytes` bytes of `value`, or returns `None` as
    /// [`Self::find`] does.
    pub(crate) fn write(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        place: Place,
        bytes: u32,
        value: u64,
    ) -> Option<()> {
        let at = self.find(port, place)?;
        self.write_at(at, place.physical, bytes, value);
        Some(())
    }

    pub(crate) fn write_at(&mut self, at: usize, physical: u32, bytes: u32, value: u64) {
        let (shift, mask) = lane(physical, bytes);
        self.data[at] = self.data[at] & !(mask << shift) | (value & mask) << shift;
        self.tags[at / DATA_WORDS] |= DIRTY;
    }

    /// One `CACHE` operation, bits 20..18 of the instruction.
    pub(crate) fn operate(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        code: u32,
        place: Place,
        tag_lo: &mut u32,
    ) {
        let line = Self::line(place);
        let hit = hits(self.tags[line], place);
        match code {
            // Index_Write_Back_Invalidate.
            0 => {
                self.clean(port, line);
                self.tags[line] &= PAGE;
            }
            // Index_Load_Tag: a valid line reads as dirty.
            1 => {
                let tag = self.tags[line];
                let state = if tag & VALID == 0 { 0 } else { STATE };
                *tag_lo = tag & PAGE | state;
            }
            // Index_Store_Tag.
            2 => self.tags[line] = *tag_lo & (PAGE | STATE),
            // Create_Dirty_Exclusive: the data is not loaded.
            3 => {
                if !hit {
                    self.clean(port, line);
                }
                self.tags[line] = place.page() | STATE;
            }
            // Hit_Invalidate: changes are lost.
            4 if hit => self.tags[line] &= PAGE,
            // Hit_Write_Back_Invalidate.
            5 if hit => {
                self.clean(port, line);
                self.tags[line] &= PAGE;
            }
            // Hit_Write_Back.
            6 if hit => self.clean(port, line),
            _ => {}
        }
    }
}

/// Shift and mask of `bytes` bytes at an address inside a doubleword. The
/// access does not cross the doubleword.
const fn lane(physical: u32, bytes: u32) -> (u32, u64) {
    (8 * (8 - bytes - physical % 8), u64::MAX >> (64 - 8 * bytes))
}

pod_struct!(InstructionCache {
    1 => tags: [u32; LINES], 2 => data: [u64; LINES * INSTRUCTION_WORDS],
});
pod_struct!(DataCache { 1 => tags: [u32; LINES], 2 => data: [u64; LINES * DATA_WORDS] });
