// SPDX-License-Identifier: MPL-2.0
//! The neutral description of a cartridge's address map (lib.rs note 7,
//! plan D7). The `.cfg`, `.rom` and hash-table readers all produce it; the
//! readers are plan tickets D5 to D7.

use alloc::vec::Vec;

/// Width of a memory on the cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Width {
    Eight,
    Ten,
    Sixteen,
}

impl Width {
    /// The bits a memory of this width drives and stores.
    #[must_use]
    pub const fn mask(self) -> u16 {
        match self {
            Self::Eight => 0x00ff,
            Self::Ten => 0x03ff,
            Self::Sixteen => 0xffff,
        }
    }
}

/// A run of ROM words mapped at a fixed address range.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RomSegment {
    /// First word of the run inside the image.
    pub image_offset: u32,
    /// First address, inclusive.
    pub start: u16,
    /// Last address, inclusive.
    pub end: u16,
    pub width: Width,
    /// For a page-switched 4K segment, the page (0..=15) this run answers
    /// as. A write of `$xA5p` to `$xFFF` selects page `p` of segment `x`.
    pub page: Option<u8>,
}

/// A run of cartridge RAM.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct RamRange {
    /// First address, inclusive.
    pub start: u16,
    /// Last address, inclusive.
    pub end: u16,
    pub width: Width,
}

/// Whether a cartridge uses a peripheral.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Use {
    #[default]
    No,
    Optional,
    Required,
}

/// Peripherals and board features a cartridge asks for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Features {
    pub voice: Use,
    pub ecs: Use,
    /// The cartridge is a JLP board (plan ticket I1).
    pub jlp: bool,
}

/// Why a map description is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum MapError {
    /// A range ends before it starts.
    Reversed,
    /// A ROM run reaches past the end of the image.
    PastImage,
    /// A range covers addresses the console itself answers.
    ConsoleConflict,
    /// A paged run is not a whole 4K segment or its page is above 15.
    BadPage,
}

/// The address map of one cartridge.
#[derive(Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct MapDescription {
    pub rom: Vec<RomSegment>,
    pub ram: Vec<RamRange>,
    pub features: Features,
}

/// Addresses the console answers itself and no cartridge may claim:
/// everything below `$0400` that the board decodes, the Executive, and the
/// graphics memories.
const fn console_owned(start: u16, end: u16) -> bool {
    const OWNED: [(u16, u16); 3] = [(0x0000, 0x03ff), (0x1000, 0x1fff), (0x3000, 0x3fff)];
    let mut index = 0;
    while index < OWNED.len() {
        let (low, high) = OWNED[index];
        if start <= high && end >= low {
            return true;
        }
        index += 1;
    }
    false
}

impl MapDescription {
    /// The default map of an image without a description: one 10-bit run
    /// at `$5000`, at most 8K words.
    #[must_use]
    pub fn standard(image_words: u32) -> Self {
        let words = image_words.min(0x2000);
        let mut rom = Vec::new();
        if let Some(last) = words.checked_sub(1) {
            rom.push(RomSegment {
                image_offset: 0,
                start: 0x5000,
                end: 0x5000 + u16::try_from(last).unwrap_or(0x1fff),
                width: Width::Ten,
                page: None,
            });
        }
        Self {
            rom,
            ram: Vec::new(),
            features: Features::default(),
        }
    }

    /// Checks the description against an image of `image_words` words.
    /// Overlap between cartridge ranges is allowed: later entries win, as
    /// in the file formats.
    ///
    /// # Errors
    /// Returns the first [`MapError`] found.
    pub fn validate(&self, image_words: u32) -> Result<(), MapError> {
        for segment in &self.rom {
            if segment.end < segment.start {
                return Err(MapError::Reversed);
            }
            let length = u32::from(segment.end - segment.start) + 1;
            if segment
                .image_offset
                .checked_add(length)
                .is_none_or(|end| end > image_words)
            {
                return Err(MapError::PastImage);
            }
            if console_owned(segment.start, segment.end) {
                return Err(MapError::ConsoleConflict);
            }
            if segment.page.is_some_and(|page| {
                page > 15 || segment.start & 0x0fff != 0 || segment.end & 0x0fff != 0x0fff
            }) {
                return Err(MapError::BadPage);
            }
        }
        for range in &self.ram {
            if range.end < range.start {
                return Err(MapError::Reversed);
            }
            if console_owned(range.start, range.end) {
                return Err(MapError::ConsoleConflict);
            }
        }
        Ok(())
    }
}
