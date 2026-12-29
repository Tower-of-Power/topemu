// SPDX-License-Identifier: MPL-2.0
//! # Region array and object lists
//!
//! ## Overview
//!
//! The region array tells the CORE which tiles to render and where each
//! tile's object lists are. The program writes it into texture memory (32-bit
//! view, see reference 2) and points `REGION_BASE` at it. The object lists and
//! the parameters use the same view. The object lists are written by the
//! tile accelerator, or by the program itself, starting at `TA_OL_BASE`.
//! (official \[1] §3.7, confidence high)
//!
//! ## Layouts
//!
//! Region array entry, five words (type 1) or six words (type 2); bit 21 of
//! `FPU_PARAM_CFG` selects the type.
//!
//! | Word | Bits | Content |
//! |---|---|---|
//! | 0 | 31 | last entry of the array |
//! | 0 | 30 | Z clear: set means the depth is kept from the previous entry |
//! | 0 | 29 | pre-sort (type 2 only): set means translucent polygons are taken in list order |
//! | 0 | 28 | flush accumulate: set means the tile is not written out after this entry |
//! | 0 | 13:8 | tile row |
//! | 0 | 7:2 | tile column |
//! | 1 | | opaque list pointer |
//! | 2 | | opaque modifier volume list pointer |
//! | 3 | | translucent list pointer |
//! | 4 | | translucent modifier volume list pointer |
//! | 5 | | punch-through list pointer (type 2 only) |
//!
//! A list pointer has bit 31 set when the list is empty; otherwise bits 23:2
//! are the address of the first object pointer block, relative to the start
//! of texture memory.
//!
//! Object-list entry, one word:
//!
//! | Bits 31:29 | Kind | Other fields |
//! |---|---|---|
//! | `0xx` | triangle strip | 30:25 triangle mask T0..T5, 24 shadow, 23:21 skip, 20:0 parameter offset |
//! | `100` | triangle array | 28:25 triangle count minus one, 24 shadow, 23:21 skip, 20:0 parameter offset |
//! | `101` | quad array | 28:25 quad count minus one, 24 shadow, 23:21 skip, 20:0 parameter offset |
//! | `111` | block link | 28 end of list, 23:2 address of the next object pointer block |
//!
//! ## Behaviour and quirks
//!
//! 1. The parameter offset is in 32-bit words from `PARAM_BASE`. (official
//!    \[1], confidence high)
//! 2. Each vertex in a parameter block has `3 + skip` words: X, Y, Z, then
//!    the U/V, base colour and offset colour words the polygon uses. A
//!    two-volume polygon (shadow bit set, two-volume layout) carries the
//!    extra words twice. (official \[1] §3.7.2, confidence high)
//! 3. Several region array entries may name the same tile: with the flush
//!    bit they render as passes over one tile, which is how a program draws
//!    more than one translucent layer. (official \[1], confidence medium)
//! 4. A type 1 entry has no punch-through pointer and takes its sort mode
//!    from `ISP_FEED_CFG`. (official \[1], confidence high)
//! 5. The value `110` in bits 31:29 of an object-list entry is not documented
//!    (U-5225).
//!
//! ## Known unknowns
//!
//! U-5225.
//!
//! ## References
//!
//! 1. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*,
//!    developer documentation, §3.7 "Region array and object list". Quoted
//!    from memory in this pass; re-read against the document before the
//!    first build.
//! 2. `KallistiOS`, `pvr_buffers.c` and `pvr_misc.c`: the region array and the
//!    background plane are written through `05000000`.
//!    <https://github.com/KallistiOS/KallistiOS>

use crate::geometry::VramGeometry;
use crate::{bit, bits};

/// Tile edge in pixels.
pub const TILE_PIXELS: u32 = 32;
/// Largest tile grid: 40 columns by 15 rows (1280 by 480 pixels).
pub const MAX_TILE_COLUMNS: u32 = 40;
/// See [`MAX_TILE_COLUMNS`].
pub const MAX_TILE_ROWS: u32 = 15;

/// Word 0 of a region array entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionControl(pub u32);

impl RegionControl {
    /// Bit 31.
    #[must_use]
    pub const fn last(self) -> bool {
        bit(self.0, 31)
    }

    /// Bit 30: the depth of the previous entry is kept.
    #[must_use]
    pub const fn keep_z(self) -> bool {
        bit(self.0, 30)
    }

    /// Bit 29, type 2 entries only.
    #[must_use]
    pub const fn pre_sort(self) -> bool {
        bit(self.0, 29)
    }

    /// Bit 28: the tile is not written out after this entry.
    #[must_use]
    pub const fn no_flush(self) -> bool {
        bit(self.0, 28)
    }

    /// Bits 13:8.
    #[must_use]
    pub const fn tile_y(self) -> u32 {
        bits(self.0, 8, 6)
    }

    /// Bits 7:2.
    #[must_use]
    pub const fn tile_x(self) -> u32 {
        bits(self.0, 2, 6)
    }
}

/// One list pointer word of a region array entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListPointer(pub u32);

impl ListPointer {
    /// The pointer word of a list with no objects.
    pub const EMPTY: Self = Self(0x8000_0000);

    /// Byte address of the first object pointer block, or `None` when the
    /// list is empty.
    #[must_use]
    pub const fn address(self) -> Option<u32> {
        if bit(self.0, 31) {
            None
        } else {
            Some(self.0 & 0x00FF_FFFC)
        }
    }

    /// Byte address of the first object pointer block wrapped to `geometry`,
    /// or `None` when the list is empty.
    #[must_use]
    pub const fn address_in(self, geometry: VramGeometry) -> Option<u32> {
        if bit(self.0, 31) {
            None
        } else {
            Some(geometry.wrap_word(self.0))
        }
    }
}

/// A decoded region array entry. `lists` is indexed by the list type number
/// of `param::ListType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionEntry {
    pub control: RegionControl,
    pub lists: [ListPointer; 5],
}

impl RegionEntry {
    /// Size of a type 1 entry in 32-bit words.
    pub const WORDS_TYPE1: usize = 5;
    /// Size of a type 2 entry in 32-bit words.
    pub const WORDS_TYPE2: usize = 6;

    /// Decodes an entry. A type 1 entry reads five words and has an empty
    /// punch-through list.
    #[must_use]
    pub const fn parse(words: &[u32; 6], type2: bool) -> Self {
        let punch_through = if type2 {
            ListPointer(words[5])
        } else {
            ListPointer::EMPTY
        };
        Self {
            control: RegionControl(words[0]),
            lists: [
                ListPointer(words[1]),
                ListPointer(words[2]),
                ListPointer(words[3]),
                ListPointer(words[4]),
                punch_through,
            ],
        }
    }
}

/// A decoded object-list entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectEntry {
    /// Up to six triangles of one strip; bit `5 - n` of `mask` enables
    /// triangle `n` (T0 is bit 30 of the word).
    TriangleStrip {
        mask: u32,
        shadow: bool,
        skip: u32,
        param_offset: u32,
    },
    /// `count` independent triangles (1 to 16).
    TriangleArray {
        count: u32,
        shadow: bool,
        skip: u32,
        param_offset: u32,
    },
    /// `count` quads (1 to 16); the tile accelerator emits these for sprites.
    QuadArray {
        count: u32,
        shadow: bool,
        skip: u32,
        param_offset: u32,
    },
    /// Continue in another object pointer block, or stop.
    Link { end_of_list: bool, next: u32 },
    /// Bits 31:29 are `110` (quirk 5).
    Undocumented(u32),
}

impl ObjectEntry {
    /// Decodes one object-list word.
    #[must_use]
    pub const fn parse(word: u32) -> Self {
        let shadow = bit(word, 24);
        let skip = bits(word, 21, 3);
        let param_offset = bits(word, 0, 21);
        let count = bits(word, 25, 4) + 1;
        match bits(word, 29, 3) {
            0..=3 => Self::TriangleStrip {
                mask: bits(word, 25, 6),
                shadow,
                skip,
                param_offset,
            },
            4 => Self::TriangleArray {
                count,
                shadow,
                skip,
                param_offset,
            },
            5 => Self::QuadArray {
                count,
                shadow,
                skip,
                param_offset,
            },
            7 => Self::Link {
                end_of_list: bit(word, 28),
                next: word & 0x00FF_FFFC,
            },
            _ => Self::Undocumented(word),
        }
    }

    /// For a non-terminal [`Self::Link`], returns the next object pointer
    /// block address wrapped to `geometry`.
    #[must_use]
    pub const fn next_in(self, geometry: VramGeometry) -> Option<u32> {
        match self {
            Self::Link {
                end_of_list: false,
                next,
            } => Some(geometry.wrap_word(next)),
            _ => None,
        }
    }
}

/// Number of 32-bit words per vertex in a stored parameter block (quirk 2).
/// `two_volume` is true when the block has the two-volume layout; that it
/// doubles the skipped words is confidence medium.
#[must_use]
pub const fn vertex_words(skip: u32, two_volume: bool) -> u32 {
    if two_volume { 3 + 2 * skip } else { 3 + skip }
}
