// SPDX-License-Identifier: MPL-2.0
//! A cartridge on the bus (lib.rs wiring note 6).

use alloc::{boxed::Box, vec, vec::Vec};

use top_intv::cartridge::{MapDescription, MapError, RomSegment, rom::Intellicart};

/// A cartridge plugged into the slot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cartridge(Kind);

#[derive(Clone, Debug, Eq, PartialEq)]
enum Kind {
    Mapped(Box<Mapped>),
    Intellicart(Box<Intellicart>),
}

/// ROM runs and RAM ranges at fixed addresses, with page-switched segments.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Mapped {
    map: MapDescription,
    /// ROM words, as the map's image offsets address them.
    image: Box<[u16]>,
    /// The RAM ranges of the map, one after another.
    ram: Vec<u16>,
    /// The selected page of each 4K segment. Page 0 at power-on (U-4309).
    pages: [u8; 16],
}

fn range_len(start: u16, end: u16) -> usize {
    usize::from(end.saturating_sub(start)) + 1
}

fn segment_of(address: u16) -> usize {
    usize::from(address >> 12)
}

impl Cartridge {
    /// Builds a cartridge from a map and its image.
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
        Ok(Self(Kind::Mapped(Box::new(Mapped {
            map,
            image,
            ram: vec![0; words],
            pages: [0; 16],
        }))))
    }

    /// Plugs in the memory of a `.rom` container.
    #[must_use]
    pub fn from_intellicart(memory: Intellicart) -> Self {
        Self(Kind::Intellicart(Box::new(memory)))
    }

    /// The value the cartridge drives at `address`, if it answers.
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u16> {
        match &self.0 {
            Kind::Mapped(mapped) => mapped.read(address),
            Kind::Intellicart(memory) => memory.read(address),
        }
    }

    /// A processor write: RAM or a page or bank select.
    pub fn write(&mut self, address: u16, data: u16) {
        match &mut self.0 {
            Kind::Mapped(mapped) => mapped.write(address, data),
            Kind::Intellicart(memory) => memory.write(address, data),
        }
    }
}

impl Mapped {
    /// Index into `ram` and the width mask, when `address` is cartridge RAM.
    fn ram_slot(&self, address: u16) -> Option<(usize, u16)> {
        let mut base = 0;
        let mut slot = None;
        for range in &self.map.ram {
            if (range.start..=range.end).contains(&address) {
                let index = base + usize::from(address - range.start);
                slot = Some((index, range.width.mask()));
            }
            base += range_len(range.start, range.end);
        }
        slot
    }

    fn answers(&self, segment: &RomSegment, address: u16) -> bool {
        // A paged run covers whole 4K segments, so the address names the
        // selector to compare with.
        let selected = segment
            .page
            .is_none_or(|page| page == self.pages[segment_of(address)]);
        selected && (segment.start..=segment.end).contains(&address)
    }

    fn read(&self, address: u16) -> Option<u16> {
        if let Some((index, _)) = self.ram_slot(address) {
            return self.ram.get(index).copied();
        }
        let segment = self
            .map
            .rom
            .iter()
            .rev()
            .find(|segment| self.answers(segment, address))?;
        let offset = usize::try_from(segment.image_offset).ok()?;
        let index = offset + usize::from(address - segment.start);
        let word = self.image.get(index)?;
        Some(word & segment.width.mask())
    }

    fn write(&mut self, address: u16, data: u16) {
        if let Some((index, mask)) = self.ram_slot(address) {
            self.ram[index] = data & mask;
        }
        if address & 0x0fff == 0x0fff && data & 0xfff0 == address & 0xf000 | 0x0a50 {
            let [low, _] = data.to_le_bytes();
            self.pages[segment_of(address)] = low & 0x0f;
        }
    }
}
