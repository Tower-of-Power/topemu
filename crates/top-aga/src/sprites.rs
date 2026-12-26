// SPDX-License-Identifier: MPL-2.0
//! Sprite DMA: the vertical state of each sprite, and the sprite pointers.
//!
//! Each sprite has two slots in a line, listed in [`crate::beam`]. They
//! bring either the two control words or the two words of one line of the
//! image. [`SpriteDma::request`] gives the request for the slot allocator;
//! when the allocator grants the slot, [`SpriteDma::fetch`] gives the address
//! and the register the data goes to, and moves the pointer. The caller
//! writes the data to that register: `SPRxPOS` and `SPRxCTL` come back to
//! this module and go to Lisa, the image goes to Lisa only.
//!
//! ```text
//! $120 + 4n SPRxPTH    4-0 address bits 20-16
//! $122 + 4n SPRxPTL    15-1 address bits 15-1
//! $140 + 8n SPRxPOS    15-8 start V7-V0  7 SH10, scan doubling (quirk 7)
//!                      6-0 horizontal, Lisa's
//! $142 + 8n SPRxCTL    15-8 stop V7-V0  6 start V9  5 stop V9
//!                      2 start V8  1 stop V8, the others are Lisa's
//! ```
//!
//! (Official \[1]\[2] for the fields; the `V9` bits are a consensus of
//! \[9]\[11].)
//!
//! # Behaviour and quirks
//!
//! 1. In its first slot of a line a sprite compares the line with its start
//!    and stop. From the start line on it fetches a line of the image in every
//!    line. In the stop line it fetches the next two control words instead.
//!    One line without an image is therefore needed between two uses of a
//!    sprite, and two zero words end the list. (Official \[1].)
//! 2. The stop is stronger than the start. A stop above the start never shows
//!    the image: the next control words come in the stop line. (Consensus
//!    \[9] `custom.cpp:9902-9932` and \[11] `agnus_spritedma.v:238-250`.)
//! 3. In the last line of vertical blank every sprite fetches its control
//!    words, whatever its start and stop. In the lines of vertical blank
//!    before it there is no sprite DMA and nothing is compared. This is
//!    where the list of a field begins. (Consensus \[9]\[10]\[11] for the
//!    behaviour, [`crate::counter`] for the lines.)
//! 4. The comparison does not depend on `DMACON`. With `SPREN` set between
//!    start and stop the image begins in that line. With it clear in a stop
//!    line the new control words are not fetched, and the sprite waits for
//!    the old stop again. Lisa shows the last line fetched for as long as
//!    nothing writes `SPRxCTL`. (Consensus \[9]\[10]\[11]; official \[1] for
//!    the last sentence.)
//! 5. A write to `SPRxPOS` or `SPRxCTL`, by DMA or not, compares the current
//!    line with the old values and then with the new ones. A start equal to
//!    the line in which it is fetched works from the next line, and the
//!    image is one line shorter. (Consensus \[9] `custom.cpp:4099-4150` and
//!    \[11] `agnus_spritedma.v:80-83`.)
//! 6. A slot the sprite does not get moves no pointer. A fetch of the bit
//!    planes that starts between the two slots of a sprite takes the second
//!    only, and the image is then one word behind from the next line on.
//!    (Follows from quirk 2 of [`crate::slot`].)
//! 7. With `SSCAN2` in `FMODE` and `SH10` in `SPRxPOS` the image is fetched
//!    only in the lines whose lowest bit is that of the start; Lisa shows it
//!    again in the others. The control words are fetched in any line.
//!    (Official \[2]; consensus \[9]\[11] for the control words.)
//! 8. What the sprite does in a line is fixed in its first slot. (Single
//!    source \[11]. In \[9] a write between the two slots that reaches the
//!    stop cancels the second one, and \[10] decides each slot by itself,
//!    `U-4968`.)
//! 9. `FMODE` bits 3-2 select 16, 32 or 64-pixel sprites through
//!    [`crate::slot::FetchMode::sprites`]. Each granted slot advances `SPRxPT`
//!    by 2, 4 or 8 bytes with low-bit carry suppression (quirk 10 of
//!    [`crate::slot`]), so 32-pixel and 64-pixel control headers occupy 8 and
//!    16 bytes respectively, with `SPRxPOS` and `SPRxCTL` in the first word of
//!    each slot and the remaining words ignored. Unaligned reads follow
//!    [`crate::slot::FetchMode::read`]. (Official \[2] for widths and control
//!    word placement; single source \[9] `custom.cpp:9159-9217, 12159-12174,
//!    12270-12315` for unaligned reads and `FMODE` 2; \[11]
//!    `agnus_spritedma.v:159-176` uses flat addition. `U-4901`.)
//!
//! # Known unknowns
//!
//! - `U-4901`: unaligned 32 and 64-pixel sprite fetches and `FMODE` 2.
//! - `U-4968`: a write to a pointer, `SPRxPOS` or `SPRxCTL` next to the slot
//!   that uses it.
//!
//! References are numbered in the crate header.

#[cfg(test)]
mod tests;

use top_state::pod_struct;

use crate::beam::{FixedSlot, Slot, fixed_slot};
use crate::blit::ADDRESS_MASK;
use crate::counter::Blank;
use crate::late::{LateWrite, with_high, with_low};
use crate::regs::{Reg, SpriteField};
use crate::slot::FetchMode;

/// `FMODE`: sprite scan doubling (quirk 7).
pub const SSCAN2: u16 = 0x8000;
/// `SPRxPOS`: this sprite is doubled when [`SSCAN2`] is set.
pub const SH10: u16 = 0x0080;

/// [`SpriteDma::turn`]: the sprite does not use its slots.
const NOTHING: u8 = 0;
/// [`SpriteDma::turn`]: the slots bring the control words.
const CONTROL: u8 = 1;
/// [`SpriteDma::turn`]: the slots bring a line of the image.
const IMAGE: u8 = 2;

/// The place of the beam as the sprites see it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Line {
    /// Line within the field.
    pub number: u16,
    /// Vertical blank.
    pub blank: Blank,
}

/// The sprite DMA channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpriteDma {
    /// `SPRxPT`.
    pub pointer: [u32; 8],
    /// `SPRxPOS`.
    pub position: [u16; 8],
    /// `SPRxCTL`.
    pub control: [u16; 8],
    /// Sprites between their start and their stop, bit 0 for sprite 0.
    pub active: u8,
    /// What the slots of the current sprite are for in this line (quirk 8).
    pub turn: u8,
    /// The last write to a pointer.
    pub late: LateWrite,
}

pod_struct!(SpriteDma {
    1 => pointer: [u32; 8],
    2 => position: [u16; 8],
    3 => control: [u16; 8],
    4 => active: u8,
    5 => turn: u8 => 0..3,
    6 => late: LateWrite,
});

impl SpriteDma {
    /// The state after reset.
    pub const RESET: Self = Self {
        pointer: [0; 8],
        position: [0; 8],
        control: [0; 8],
        active: 0,
        turn: 0,
        late: LateWrite::RESET,
    };
}

impl Default for SpriteDma {
    fn default() -> Self {
        Self::RESET
    }
}

impl SpriteDma {
    /// Steps to `slot` and returns the sprites that want it, for
    /// [`crate::slot::Requests::sprites`]. Call it once per colour clock,
    /// also while sprite DMA is off (quirk 4).
    pub fn request(&mut self, slot: Slot, line: Line, fmode: u16) -> u8 {
        self.late.step();
        let Some(FixedSlot::Sprite(sprite, second)) = fixed_slot(slot) else {
            return 0;
        };
        if !second {
            self.turn = self.decide(sprite, line, fmode);
        }
        if self.turn == NOTHING { 0 } else { 1 << sprite }
    }

    /// What `sprite` does in `line` (quirks 1 to 3 and 7).
    fn decide(&mut self, sprite: u8, line: Line, fmode: u16) -> u8 {
        if line.blank == Blank::Inside {
            return NOTHING;
        }
        self.compare(sprite, line);
        let (start, stop) = self.lines(sprite);
        if line.blank == Blank::Last || line.number == stop {
            CONTROL
        } else if self.active & (1 << sprite) == 0 {
            NOTHING
        } else {
            let doubled = fmode & SSCAN2 != 0 && self.position[usize::from(sprite & 7)] & SH10 != 0;
            if doubled && (line.number ^ start) & 1 != 0 {
                NOTHING
            } else {
                IMAGE
            }
        }
    }

    /// The first line of the image of `sprite` and the line after the last.
    #[must_use]
    pub fn lines(&self, sprite: u8) -> (u16, u16) {
        let index = usize::from(sprite & 7);
        let (position, control) = (self.position[index], self.control[index]);
        let start = (position >> 8) | ((control & 0x04) << 6) | ((control & 0x40) << 3);
        let stop = (control >> 8) | ((control & 0x02) << 7) | ((control & 0x20) << 4);
        (start, stop)
    }

    /// Compares `line` with the start and the stop of `sprite`.
    fn compare(&mut self, sprite: u8, line: Line) {
        if line.blank == Blank::Inside {
            return;
        }
        let (start, stop) = self.lines(sprite);
        let bit = 1 << (sprite & 7);
        if line.number == start {
            self.active |= bit;
        }
        if line.number == stop || line.blank == Blank::Last {
            self.active &= !bit;
        }
    }

    /// The access of a slot the allocator has granted to `sprite`: returns
    /// its address and the register that gets the data, and moves the pointer
    /// past one fetch in `mode` (quirk 9).
    pub fn fetch(&mut self, sprite: u8, second: bool, mode: FetchMode) -> (u32, Reg) {
        let index = sprite & 7;
        let pointer = &mut self.pointer[usize::from(index)];
        let address = self.late.overrides(index).unwrap_or(*pointer);
        *pointer = mode.advance_pointer(address, 0);
        let field = match (self.turn == CONTROL, second) {
            (true, false) => SpriteField::Position,
            (true, true) => SpriteField::Control,
            (false, false) => SpriteField::DataA,
            (false, true) => SpriteField::DataB,
        };
        (address, Reg::sprite(index, field))
    }

    /// A write to `SPRxPOS` of `sprite` in `line`, by DMA or not (quirk 5).
    pub fn write_position(&mut self, sprite: u8, value: u16, line: Line) {
        self.compare(sprite, line);
        self.position[usize::from(sprite & 7)] = value;
        self.compare(sprite, line);
    }

    /// A write to `SPRxCTL` of `sprite` in `line`, by DMA or not (quirk 5).
    pub fn write_control(&mut self, sprite: u8, value: u16, line: Line) {
        self.compare(sprite, line);
        self.control[usize::from(sprite & 7)] = value;
        self.compare(sprite, line);
    }

    /// A write to `SPRxPTH` of `sprite` in the slot of the last
    /// [`Self::request`].
    pub fn write_pointer_high(&mut self, sprite: u8, value: u16) {
        self.write_pointer(sprite, |pointer| with_high(pointer, value));
    }

    /// A write to `SPRxPTL` of `sprite`, as [`Self::write_pointer_high`].
    pub fn write_pointer_low(&mut self, sprite: u8, value: u16) {
        self.write_pointer(sprite, |pointer| with_low(pointer, value));
    }

    fn write_pointer(&mut self, sprite: u8, change: impl Fn(u32) -> u32) {
        let pointer = &mut self.pointer[usize::from(sprite & 7)];
        self.late.record(sprite & 7, *pointer);
        *pointer = change(*pointer) & ADDRESS_MASK;
    }
}
