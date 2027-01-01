// SPDX-License-Identifier: MPL-2.0
//! The 4 KiB instruction cache (specification notes 10 and 11).

use crate::decode::{Op, Word, decode};
use top_state::pod_struct;

/// Words held by the cache.
pub const CACHE_WORDS: usize = 1024;

/// Lines of four words.
pub const CACHE_LINES: usize = 256;

const WORD_MASK: usize = CACHE_WORDS - 1;
const LINE_MASK: usize = CACHE_LINES - 1;
const _: () = assert!(CACHE_WORDS.is_power_of_two() && CACHE_LINES.is_power_of_two());

/// Physical address bits kept in a tag.
const TAG_ADDRESS: u32 = 0x1fff_f000;

/// Valid bits, one per word of the line, in the low bits of a tag entry.
const TAG_VALID: u32 = 0x0000_000f;

/// Cache contents: the words, and per line the tag with its valid bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ICache {
    pub(crate) data: [u32; CACHE_WORDS],
    pub(crate) tags: [u32; CACHE_LINES],
}

impl Default for ICache {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Whether fetches from `address` go through the cache: every segment
/// below `0xA000_0000` does (note 10).
#[must_use]
pub(crate) const fn cached(address: u32) -> bool {
    address < 0xa000_0000
}

pub(crate) const fn word_index(address: u32) -> usize {
    (address >> 2) as usize & WORD_MASK
}

const fn line_index(address: u32) -> usize {
    (address >> 4) as usize & LINE_MASK
}

const fn valid_bit(address: u32) -> u32 {
    1 << ((address >> 2) & 3)
}

impl ICache {
    /// A cache with every line invalid.
    pub const EMPTY: Self = Self {
        data: [0; CACHE_WORDS],
        tags: [0; CACHE_LINES],
    };

    /// The cached word for `address`, if its line holds that address and
    /// the word is valid.
    #[must_use]
    #[inline]
    pub fn lookup(&self, address: u32) -> Option<u32> {
        let valid = valid_bit(address);
        let entry = self.tags[line_index(address)];
        let hit = entry & (TAG_ADDRESS | valid) == (address & TAG_ADDRESS) | valid;
        hit.then(|| self.data[word_index(address)])
    }

    /// Starts a refill. A line that already holds the tag of `address` keeps
    /// its valid words; any other line starts with none.
    pub(crate) fn claim(&mut self, address: u32) {
        let entry = &mut self.tags[line_index(address)];
        if *entry & TAG_ADDRESS != address & TAG_ADDRESS {
            *entry = address & TAG_ADDRESS;
        }
    }

    /// Stores one refilled word and marks it valid.
    pub(crate) fn fill(&mut self, address: u32, word: u32) {
        self.data[word_index(address)] = word;
        self.tags[line_index(address)] |= valid_bit(address);
    }

    /// Writes a tag entry: the address bits come from `address`, the four
    /// valid bits from the low bits of `value` (note 11).
    pub(crate) fn write_tag(&mut self, address: u32, value: u32) {
        self.tags[line_index(address)] = (address & TAG_ADDRESS) | (value & TAG_VALID);
    }

    /// Reads a tag entry: valid bits in 3..0, bit 4 set when the tag matches
    /// `address`, the stored word in the bits above (note 11).
    #[must_use]
    pub(crate) fn read_tag(&self, address: u32) -> u32 {
        let entry = self.tags[line_index(address)];
        let matches = entry & TAG_ADDRESS == address & TAG_ADDRESS;
        (self.peek(address) & !0x1f) | (u32::from(matches) << 4) | (entry & TAG_VALID)
    }

    /// The stored word that `address` selects, whatever its tag says.
    #[must_use]
    pub(crate) fn peek(&self, address: u32) -> u32 {
        self.data[word_index(address)]
    }

    /// Replaces the bytes of the stored word selected by `mask`.
    pub(crate) fn poke(&mut self, address: u32, value: u32, mask: u32) {
        let index = word_index(address);
        self.data[index] = (self.data[index] & !mask) | (value & mask);
    }
}

/// The cache in the form that a fetch wants: one comparison answers it, and
/// the word is decoded. It follows from the contents and is not state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Ready {
    /// The physical address of each stored word, [`Ready::NONE`] if it is not
    /// valid.
    pub(crate) keys: [u32; CACHE_WORDS],
    pub(crate) ops: [Op; CACHE_WORDS],
}

impl Ready {
    /// No address has these low bits.
    const NONE: u32 = u32::MAX;

    /// That of [`ICache::EMPTY`].
    pub(crate) const EMPTY: Self = Self {
        keys: [Self::NONE; CACHE_WORDS],
        // The operation of the word zero.
        ops: [Op::Sll; CACHE_WORDS],
    };

    pub(crate) fn of(cache: &ICache) -> Self {
        let mut ready = Self::EMPTY;
        for line in (0..0x1000).step_by(16) {
            ready.update(cache, line);
        }
        ready
    }

    /// Follows a change of the line that `address` selects.
    pub(crate) fn update(&mut self, cache: &ICache, address: u32) {
        let entry = cache.tags[line_index(address)];
        let first = address & 0xff0;
        for at in (first..first + 16).step_by(4) {
            let index = word_index(at);
            let valid = entry & valid_bit(at) != 0;
            self.keys[index] = if valid {
                (entry & TAG_ADDRESS) | at
            } else {
                Self::NONE
            };
            self.ops[index] = decode(Word(cache.data[index]));
        }
    }
}

pod_struct!(ICache {
    1 => data: [u32; CACHE_WORDS],
    2 => tags: [u32; CACHE_LINES],
});
