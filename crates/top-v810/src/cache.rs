// SPDX-License-Identifier: MPL-2.0
//! Instruction cache and raw CHCW image layout (spec §5).

use crate::ICACHE_ENTRIES;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    tag: u32,
    valid: u8,
    words: [u32; 2],
}

impl Entry {
    /// Reset and CHCW clear invalidate both sub-blocks (register map, §5). The tag and
    /// words of an invalid entry are only visible through a cache dump. Zero
    /// keeps that dump deterministic; the raw payload is open (U-1702).
    const EMPTY: Self = Self {
        tag: 0,
        valid: 0,
        words: [0; 2],
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Cache {
    entries: [Entry; ICACHE_ENTRIES],
}

pub(crate) const DATA_WORDS: u16 = (ICACHE_ENTRIES * 2) as u16;
pub(crate) const IMAGE_WORDS: u16 = DATA_WORDS + ICACHE_ENTRIES as u16;

const TAG_MASK: u32 = 0x003f_ffff;

impl Cache {
    pub(crate) const EMPTY: Self = Self {
        entries: [Entry::EMPTY; ICACHE_ENTRIES],
    };

    fn split(address: u32) -> (usize, u32, usize) {
        (
            ((address >> 3) & 127) as usize,
            address >> 10,
            ((address >> 2) & 1) as usize,
        )
    }

    pub(crate) fn lookup(&self, address: u32) -> Option<u16> {
        let (index, tag, slot) = Self::split(address);
        let entry = self.entries[index];
        (entry.tag == tag && entry.valid & (1 << slot) != 0)
            .then(|| halfword(entry.words[slot], address))
    }

    /// Overlay one debugger byte on a hit without allocating a line or
    /// changing the valid bits or neighbouring latched bytes.
    pub(crate) fn debug_edit_byte(&mut self, address: u32, byte: u8) {
        let (index, tag, slot) = Self::split(address);
        let entry = &mut self.entries[index];
        if entry.tag == tag && entry.valid & (1 << slot) != 0 {
            let mut bytes = entry.words[slot].to_le_bytes();
            bytes[(address & 3) as usize] = byte;
            entry.words[slot] = u32::from_le_bytes(bytes);
        }
    }

    pub(crate) fn occupancy(&self) -> (u16, u16) {
        self.entries
            .iter()
            .fold((0, 0), |(entries, blocks), entry| {
                (
                    entries + u16::from(entry.valid != 0),
                    blocks + u16::from(entry.valid & 1) + u16::from(entry.valid >> 1),
                )
            })
    }

    pub(crate) fn replaced_subblocks(&self, address: u32) -> u8 {
        let (index, tag, _) = Self::split(address);
        let entry = self.entries[index];
        if entry.tag == tag {
            0
        } else {
            (entry.valid & 1) + (entry.valid >> 1)
        }
    }

    pub(crate) fn fill(&mut self, address: u32, data: u32) {
        let (index, tag, slot) = Self::split(address);
        let entry = &mut self.entries[index];
        if entry.tag != tag {
            entry.tag = tag;
            entry.valid = 0;
        }
        entry.words[slot] = data;
        entry.valid |= 1 << slot;
    }

    pub(crate) fn clear(&mut self, value: u32) {
        let start = (value >> 20) as usize;
        if start < ICACHE_ENTRIES {
            let count = ((value >> 8) & 0xfff).min(ICACHE_ENTRIES as u32) as usize;
            for step in 0..count {
                self.entries[(start + step) & (ICACHE_ENTRIES - 1)] = Entry::EMPTY;
            }
        }
    }

    pub(crate) fn image_word(&self, index: u16) -> u32 {
        let index = usize::from(index);
        if index < usize::from(DATA_WORDS) {
            self.entries[index / 2].words[index % 2]
        } else {
            let entry = self.entries[index - usize::from(DATA_WORDS)];
            entry.tag | (u32::from(entry.valid) << 22)
        }
    }

    pub(crate) fn load_image_word(&mut self, index: u16, value: u32) {
        let index = usize::from(index);
        if index < usize::from(DATA_WORDS) {
            self.entries[index / 2].words[index % 2] = value;
        } else {
            let entry = &mut self.entries[index - usize::from(DATA_WORDS)];
            entry.tag = value & TAG_MASK;
            entry.valid = ((value >> 22) & 3) as u8;
        }
    }
}

pub(crate) const fn halfword(word: u32, address: u32) -> u16 {
    (word >> ((address & 2) * 8)) as u16
}

top_state::pod_struct!(Entry {
    1 => tag: u32 => 0..0x0040_0000, 2 => valid: u8 => 0..4, 3 => words: [u32; 2],
});
top_state::pod_struct!(Cache { 1 => entries: [Entry; ICACHE_ENTRIES] });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_different_tag_displaces_valid_subblocks() {
        let mut cache = Cache::EMPTY;
        cache.fill(0, 0);
        cache.fill(4, 0);
        assert_eq!(cache.occupancy(), (1, 2));
        assert_eq!(cache.replaced_subblocks(4), 0);
        assert_eq!(cache.replaced_subblocks(0x400), 2);
        cache.fill(0x400, 0);
        assert_eq!(cache.occupancy(), (1, 1));
        cache.clear(1 << 8);
        assert_eq!(cache.occupancy(), (0, 0));
        assert_eq!(cache.replaced_subblocks(0), 0);
    }
}
