// SPDX-License-Identifier: MPL-2.0
//! A cartridge on the bus (lib.rs wiring note 6).

use alloc::{boxed::Box, vec::Vec};

use top_intv::cartridge::{
    MapDescription, MapError, RomSegment, Width,
    rom::{HOME_BANKS, Intellicart, select_bank},
};
use top_state::{MemBlock, MemClass, MemId, Pod};

/// Instance path of the cartridge (ADR-0050 §3).
pub(crate) const SLOT_PATH: [u8; 4] = [4, 0, 0, 0];

const RAM: MemId = MemId {
    path: SLOT_PATH,
    key: 1,
};

/// A cartridge plugged into the slot.
pub struct Cartridge {
    kind: Kind,
    latches: Latches,
    /// Words that can change, high byte first: the RAM ranges of a map one
    /// after another, or the whole store of an Intellicart that has a window
    /// for writes.
    ram: Option<MemBlock>,
}

enum Kind {
    Mapped {
        map: MapDescription,
        /// ROM words, as the map's image offsets address them.
        image: Box<[u16]>,
    },
    Intellicart(Box<Intellicart>),
}

/// The bank and page registers of a cartridge. The ones a cartridge does not
/// have stay at their power-on value.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Latches {
    /// The selected page of each 4K segment. Page 0 at power-on (U-4309).
    #[id(1)]
    pages: [u8; 16],
    #[id(2)]
    banks: [u8; 32],
}

impl Latches {
    pub(crate) const COLD: Self = Self {
        pages: [0; 16],
        banks: HOME_BANKS,
    };
}

/// What of the latches a cartridge can change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LatchKind {
    None,
    Pages,
    Banks,
}

impl LatchKind {
    /// Whether a cartridge of this kind can hold these latches.
    pub(crate) fn allows(self, latches: &Latches) -> bool {
        let pages_free = self == Self::Pages;
        let banks_free = self == Self::Banks;
        (pages_free || latches.pages == Latches::COLD.pages)
            && (banks_free || latches.banks == Latches::COLD.banks)
            && latches.pages.iter().all(|page| *page < 16)
    }
}

fn range_len(start: u16, end: u16) -> usize {
    usize::from(end.saturating_sub(start)) + 1
}

fn segment_of(address: u16) -> usize {
    usize::from(address >> 12)
}

fn word(block: &MemBlock, index: usize) -> Option<u16> {
    let bytes = block.bytes().get(index * 2..index * 2 + 2)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

impl Cartridge {
    /// The same cartridge with its power-on contents.
    #[must_use]
    pub(crate) fn replugged(&self) -> Self {
        match &self.kind {
            Kind::Mapped { map, image } => {
                Self::new(map.clone(), image.clone()).expect("the map fitted before")
            }
            Kind::Intellicart(memory) => Self::from_intellicart((**memory).clone()),
        }
    }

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
        Ok(Self {
            kind: Kind::Mapped { map, image },
            latches: Latches::COLD,
            ram: (words != 0).then(|| MemBlock::new(RAM, MemClass::Volatile, words * 2)),
        })
    }

    /// Plugs in the memory of a `.rom` container.
    #[must_use]
    pub fn from_intellicart(memory: Intellicart) -> Self {
        let ram = memory.writable().then(|| {
            let base: Vec<u8> = memory
                .image()
                .iter()
                .flat_map(|word| word.to_be_bytes())
                .collect();
            MemBlock::media_backed(RAM, base.into_boxed_slice())
        });
        Self {
            kind: Kind::Intellicart(Box::new(memory)),
            latches: Latches::COLD,
            ram,
        }
    }

    /// Position in the image of the word that answers at `address` now. `None`
    /// for the RAM of a map and where the cartridge does not answer. A word of
    /// an Intellicart keeps its position when the program can overwrite it.
    #[must_use]
    pub fn image_offset(&self, address: u16) -> Option<usize> {
        match &self.kind {
            Kind::Mapped { map, .. } => {
                if ram_slot(map, address).is_some() {
                    return None;
                }
                Some(self.rom_word(map, address)?.0)
            }
            Kind::Intellicart(memory) => {
                Some(usize::from(memory.read_slot(&self.latches.banks, address)?))
            }
        }
    }

    /// Image position and width mask of a mapped ROM word. The later run
    /// wins.
    fn rom_word(&self, map: &MapDescription, address: u16) -> Option<(usize, u16)> {
        let segment = map
            .rom
            .iter()
            .rev()
            .find(|segment| self.latches.opens(segment, address))?;
        let offset = usize::try_from(segment.image_offset).ok()?;
        let offset = offset + usize::from(address - segment.start);
        Some((offset, segment.width.mask()))
    }

    /// Index of the RAM word a write at `address` changes and the bits it
    /// keeps.
    pub(crate) fn ram_target(&self, address: u16) -> Option<(usize, u16)> {
        match &self.kind {
            Kind::Mapped { map, .. } => ram_slot(map, address),
            Kind::Intellicart(memory) => memory
                .write_slot(&self.latches.banks, address)
                .map(|(slot, mask)| (usize::from(slot), mask)),
        }
    }

    /// Stores a word in RAM. Pages and banks stay as they are.
    pub(crate) fn store(&mut self, address: u16, data: u16) {
        if let (Some((index, mask)), Some(ram)) = (self.ram_target(address), &mut self.ram) {
            let stored = ram.set16w(index, data & mask);
            debug_assert!(stored, "the block covers every slot");
        }
    }

    /// The value the cartridge drives at `address`, if it answers.
    #[must_use]
    pub fn read(&self, address: u16) -> Option<u16> {
        match &self.kind {
            Kind::Mapped { map, image } => {
                if let Some((index, _)) = ram_slot(map, address) {
                    return word(self.ram.as_ref()?, index);
                }
                let (offset, mask) = self.rom_word(map, address)?;
                Some(image.get(offset)? & mask)
            }
            Kind::Intellicart(memory) => {
                let slot = usize::from(memory.read_slot(&self.latches.banks, address)?);
                match &self.ram {
                    Some(store) => word(store, slot),
                    None => memory.image().get(slot).copied(),
                }
            }
        }
    }

    /// A processor write: RAM or a page or bank select.
    pub fn write(&mut self, address: u16, data: u16) {
        match &self.kind {
            Kind::Mapped { .. } => {
                if address & 0x0fff == 0x0fff && data & 0xfff0 == address & 0xf000 | 0x0a50 {
                    let [low, _] = data.to_le_bytes();
                    self.latches.pages[segment_of(address)] = low & 0x0f;
                }
            }
            Kind::Intellicart(_) => select_bank(&mut self.latches.banks, address, data),
        }
        self.store(address, data);
    }

    pub(crate) const fn latches(&self) -> Latches {
        self.latches
    }

    pub(crate) fn set_latches(&mut self, latches: Latches) {
        self.latches = latches;
    }

    pub(crate) const fn latch_kind(&self) -> LatchKind {
        match self.kind {
            Kind::Mapped { .. } => LatchKind::Pages,
            Kind::Intellicart(_) => LatchKind::Banks,
        }
    }

    pub(crate) const fn ram(&self) -> Option<&MemBlock> {
        self.ram.as_ref()
    }

    pub(crate) const fn ram_mut(&mut self) -> Option<&mut MemBlock> {
        self.ram.as_mut()
    }

    /// The words the cartridge was launched with.
    pub(crate) fn image(&self) -> &[u16] {
        match &self.kind {
            Kind::Mapped { image, .. } => image,
            Kind::Intellicart(memory) => memory.image(),
        }
    }

    /// Gives `sink` everything besides the image that decides how the
    /// cartridge answers. Two different layouts never give the same bytes.
    pub(crate) fn describe(&self, mut sink: impl FnMut(&[u8])) {
        match &self.kind {
            Kind::Mapped { map, .. } => {
                sink(&[1]);
                sink(&(map.rom.len() as u64).to_be_bytes());
                for segment in &map.rom {
                    sink(&segment.image_offset.to_be_bytes());
                    sink(&segment.start.to_be_bytes());
                    sink(&segment.end.to_be_bytes());
                    let (paged, page) = segment.page.map_or((0, 0), |page| (1, page));
                    sink(&[width_tag(segment.width), paged, page]);
                }
                for range in &map.ram {
                    sink(&range.start.to_be_bytes());
                    sink(&range.end.to_be_bytes());
                    sink(&[width_tag(range.width)]);
                }
            }
            Kind::Intellicart(memory) => {
                sink(&[2]);
                sink(memory.attributes());
            }
        }
    }
}

const fn width_tag(width: Width) -> u8 {
    match width {
        Width::Eight => 8,
        Width::Ten => 10,
        Width::Sixteen => 16,
    }
}

/// Index of a cartridge RAM word and the bits it keeps, when `address` is
/// cartridge RAM. The later range wins.
fn ram_slot(map: &MapDescription, address: u16) -> Option<(usize, u16)> {
    let mut base = 0;
    let mut slot = None;
    for range in &map.ram {
        if (range.start..=range.end).contains(&address) {
            let index = base + usize::from(address - range.start);
            slot = Some((index, range.width.mask()));
        }
        base += range_len(range.start, range.end);
    }
    slot
}

impl Latches {
    fn opens(&self, segment: &RomSegment, address: u16) -> bool {
        // A paged run covers whole 4K segments, so the address names the
        // selector to compare with.
        let selected = segment
            .page
            .is_none_or(|page| page == self.pages[segment_of(address)]);
        selected && (segment.start..=segment.end).contains(&address)
    }
}
