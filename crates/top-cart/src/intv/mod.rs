// SPDX-License-Identifier: MPL-2.0
//! Mattel Intellivision cartridge media: the address-map description and the
//! `.cfg` and `.rom` readers.
//!
//! # Used in
//!
//! The cartridge slot of every Intellivision model. The bus behaviour of a
//! cartridge built from these types lives with the board.
//!
//! # Overview
//!
//! Original cartridges are plain address maps: ROM runs of 10 or 16 bits, a
//! little RAM, sometimes page-switched 4K segments (consensus \[1]). An image
//! file holds the words in sequence and says nothing about addresses, so it
//! comes with a text description (`.cfg`, module [`cfg`]) or needs a default.
//! The Intellicart, a RAM cartridge, defined a file that carries both
//! (`.rom`, module [`rom`]) \[2].
//!
//! [`MapDescription`] describes the first kind. The `.rom` file yields a
//! [`rom::Intellicart`] instead: there every window opens on one 64K-word
//! store, so a program can write through one window and read the result
//! through another, which separate ROM runs and RAM ranges cannot express.
//!
//! # Register / port map
//!
//! ```text
//! $xFFF, write $xA5p      page p of the page-switched segment x \[1]
//! $40..$5F, write         Intellicart bank select, bits 7:0 (module rom) \[2]
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Later entries win.** Where ranges of a description overlap, the later
//!    one answers, and RAM answers before ROM (project policy, after the way
//!    the description files are applied).
//! 2. **Default map.** An image without a description takes the map of the
//!    known cartridge with the same content (module `maps`), else one run at
//!    `$5000`, at most 8K words (consensus \[1]\[3]).
//!
//! # Known unknowns
//!
//! No document found so far gives the signature of the encrypted,
//! device-bound files of a later flash cartridge. They are refused as an
//! unknown format ([`rom::RomError::NotThisFormat`]), without an error of
//! their own. The `[vars]` section of a `.cfg` file is returned as text, and
//! its JLP board variables (`jlp`, `jlp_accel`, `jlp_flash`) populate
//! [`Features::jlp`].
//!
//! # References
//!
//! - \[1] Intellivision Wiki, "Cartridge memory maps" and "Entertainment Computer System". <http://wiki.intellivision.us/>
//! - \[2] Joseph Zbiciak, SDK-1600, `doc/programming/intellicart.txt` and `doc/rom_fmt/id_tag.txt`. <http://spatula-city.org/~im14u2c/intv/>
//! - \[3] `TopEmu`, `docs/research/intv/hardware.md` §6.
//! - \[4] jzIntv 1.0 beta 3, `src/icart/icartrom.c` lines 298-440, `src/icart/icartrom.h` lines 29-33, `src/bincfg/bincfg_grmr_real.y`, `src/mem/mem.c` lines 185-205. Read for the file layouts.
//!
//! # Provenance
//!
//! Written from the documents above. \[4] settled the layouts \[2] leaves out;
//! no code was copied or translated.

use alloc::{boxed::Box, vec::Vec};

pub mod cfg;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod maps;
pub mod rom;
#[cfg(test)]
mod tests;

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

/// Words in one JLP flash row (consensus \[3]).
pub const JLP_FLASH_ROW_WORDS: usize = 96;
/// Flash rows in one erasable JLP flash sector.
pub const JLP_FLASH_ROWS_PER_SECTOR: usize = 8;
/// Words in one erasable JLP flash sector (`8 * 96 = 768`).
pub const JLP_FLASH_SECTOR_WORDS: usize = JLP_FLASH_ROW_WORDS * JLP_FLASH_ROWS_PER_SECTOR;
/// Bytes in one erasable JLP flash sector (`768 * 2 = 1,536`, big-endian words).
pub const JLP_FLASH_SECTOR_BYTES: usize = JLP_FLASH_SECTOR_WORDS * 2;
/// Maximum number of JLP flash sectors accepted (`1,024` sectors = `1,572,864` bytes).
pub const JLP_MAX_FLASH_SECTORS: u16 = 1024;
/// Maximum size in bytes of a JLP flash save image.
pub const JLP_MAX_FLASH_BYTES: usize = JLP_MAX_FLASH_SECTORS as usize * JLP_FLASH_SECTOR_BYTES;

/// How a JLP board's 16-bit RAM (`$8040..=$9F7F`) and hardware accelerators
/// (`$9F80..=$9FFF`) start at power-on and whether software may toggle them via
/// `$8033` (`$4A5A`) and `$8034` (`$6A7A`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum JlpMode {
    /// No JLP RAM or accelerators (`jlp = 0` / `jlp_accel = 0`).
    #[default]
    Disabled,
    /// JLP RAM and accelerators enabled at power-on; `$8033`/`$8034` ignored (`1`).
    Enabled,
    /// JLP RAM and accelerators disabled at power-on; switchable via `$8033`/`$8034` (`2`).
    SwitchableOff,
    /// JLP RAM and accelerators enabled at power-on; switchable via `$8033`/`$8034` (`3`).
    SwitchableOn,
}

impl JlpMode {
    /// Decodes the numeric `.cfg` `[vars]` value (`0..=3`) for `jlp` / `jlp_accel`.
    #[must_use]
    pub const fn from_var(value: u16) -> Option<Self> {
        match value {
            0 => Some(Self::Disabled),
            1 => Some(Self::Enabled),
            2 => Some(Self::SwitchableOff),
            3 => Some(Self::SwitchableOn),
            _ => None,
        }
    }

    /// Canonical tag byte used in launch geometry hashes.
    #[must_use]
    pub const fn tag(self) -> u8 {
        match self {
            Self::Disabled => 0,
            Self::Enabled => 1,
            Self::SwitchableOff => 2,
            Self::SwitchableOn => 3,
        }
    }

    /// Whether JLP RAM and hardware accelerators start active at power-on/reset.
    #[must_use]
    pub const fn active_at_power_on(self) -> bool {
        matches!(self, Self::Enabled | Self::SwitchableOn)
    }

    /// Whether writes to `$8033` (`$4A5A`) and `$8034` (`$6A7A`) toggle JLP RAM
    /// and hardware accelerators.
    #[must_use]
    pub const fn switchable(self) -> bool {
        matches!(self, Self::SwitchableOff | Self::SwitchableOn)
    }
}

/// JLP board configuration declared for a cartridge (plan ticket I1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct JlpConfig {
    pub mode: JlpMode,
    /// Number of 768-word (8-row) non-volatile flash sectors allocated to save data.
    pub flash_sectors: u16,
}

impl JlpConfig {
    /// Cartridge without JLP hardware.
    pub const NONE: Self = Self {
        mode: JlpMode::Disabled,
        flash_sectors: 0,
    };

    /// Whether the cartridge carries a JLP board (RAM/accelerators and/or flash).
    #[must_use]
    pub const fn enabled(self) -> bool {
        !matches!(self.mode, JlpMode::Disabled) || self.flash_sectors > 0
    }

    /// Total number of 96-word flash rows (`0` when no flash is allocated).
    #[must_use]
    pub const fn flash_rows(self) -> u16 {
        const ROWS_PER_SECTOR: u16 = 8;
        const _: () = assert!(ROWS_PER_SECTOR as usize == JLP_FLASH_ROWS_PER_SECTOR);
        self.flash_sectors.saturating_mul(ROWS_PER_SECTOR)
    }

    /// Total size in bytes of the raw JLP flash save image (`0` when no flash).
    #[must_use]
    pub const fn flash_bytes(self) -> usize {
        self.flash_sectors as usize * JLP_FLASH_SECTOR_BYTES
    }
}

/// Peripherals and board features a cartridge asks for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Features {
    pub voice: Use,
    pub ecs: Use,
    /// JLP board configuration (plan ticket I1).
    pub jlp: JlpConfig,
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
    /// The declared JLP flash sector count exceeds [`JLP_MAX_FLASH_SECTORS`].
    BadJlpFlash,
}

/// The address map of one cartridge.
#[derive(Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct MapDescription {
    pub rom: Vec<RomSegment>,
    pub ram: Vec<RamRange>,
    pub features: Features,
}

/// The words of a plain image: two bytes each, high byte first. `None` when
/// the length is odd or beyond one word for each address of sixteen pages.
#[must_use]
pub fn image_words(bytes: &[u8]) -> Option<Box<[u16]>> {
    if bytes.len() % 2 != 0 || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(
        bytes
            .chunks_exact(2)
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect(),
    )
}

/// Sixteen pages of the whole 64K-word address space.
pub const MAX_IMAGE_BYTES: usize = 16 << 17;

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
        if self.features.jlp.flash_sectors > JLP_MAX_FLASH_SECTORS {
            return Err(MapError::BadJlpFlash);
        }
        Ok(())
    }
}
