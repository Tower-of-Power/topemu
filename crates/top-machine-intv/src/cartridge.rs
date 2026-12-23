// SPDX-License-Identifier: MPL-2.0
//! A cartridge on the bus: a map description, its image and its RAM.

use alloc::{boxed::Box, vec, vec::Vec};

use top_intv::cartridge::{MapDescription, MapError};

/// A cartridge plugged into the slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cartridge {
    map: MapDescription,
    /// ROM words, as the map's image offsets address them.
    image: Box<[u16]>,
    /// The RAM ranges of the map, one after another.
    ram: Vec<u16>,
}

fn range_len(start: u16, end: u16) -> usize {
    usize::from(end.saturating_sub(start)) + 1
}

impl Cartridge {
    /// Builds a cartridge from a validated map and its image.
    ///
    /// # Errors
    /// Returns the map's first [`MapError`].
    pub fn new(map: MapDescription, image: Box<[u16]>) -> Result<Self, MapError> {
        map.validate(u32::try_from(image.len()).unwrap_or(u32::MAX))?;
        let words: usize = map
            .ram
            .iter()
            .map(|range| range_len(range.start, range.end))
            .sum();
        Ok(Self {
            map,
            image,
            ram: vec![0; words],
        })
    }

    /// The map this cartridge was built from.
    #[must_use]
    pub const fn map(&self) -> &MapDescription {
        &self.map
    }

    /// Index into `ram` and the width mask, when `address` is cartridge RAM.
    fn ram_slot(&self, address: u16) -> Option<(usize, u16)> {
        let mut base = 0;
        for range in &self.map.ram {
            if (range.start..=range.end).contains(&address) {
                return Some((
                    base + usize::from(address - range.start),
                    range.width.mask(),
                ));
            }
            base += range_len(range.start, range.end);
        }
        None
    }

    /// The value the cartridge drives at `address`, if it answers. RAM
    /// takes precedence over ROM, and a later ROM run over an earlier one.
    /// Page-switched runs do not answer yet (plan ticket D8).
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u16> {
        if let Some((index, mask)) = self.ram_slot(address) {
            return self.ram.get(index).map(|word| word & mask);
        }
        self.map
            .rom
            .iter()
            .rev()
            .filter(|segment| segment.page.is_none())
            .find(|segment| (segment.start..=segment.end).contains(&address))
            .and_then(|segment| {
                let offset = usize::try_from(segment.image_offset).ok()?;
                let index = offset.checked_add(usize::from(address - segment.start))?;
                self.image
                    .get(index)
                    .map(|word| word & segment.width.mask())
            })
    }

    /// Stores `data` when `address` is cartridge RAM.
    pub fn write(&mut self, address: u16, data: u16) {
        let Some((index, mask)) = self.ram_slot(address) else {
            return;
        };
        if let Some(word) = self.ram.get_mut(index) {
            *word = data & mask;
        }
    }
}
