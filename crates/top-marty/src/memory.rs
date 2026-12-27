// SPDX-License-Identifier: MPL-2.0
//! Memories of the board and the bus cycles that reach them \[1, section 4].
//!
//! [`Memory`] owns main memory, sprite memory, the two battery-backed memories
//! and the firmware. Video memory, wave memory, the IC card and the FM-R
//! registers belong to other devices: their cycles go out through [`Windows`].
//!
//! The memories start with the fill of [`PowerOn`], ADR-0003 section 9: main
//! memory by pages (ADR-0071), the others byte by byte. [`Battery`] then puts
//! back what the battery kept. No source says what those two memories hold in a
//! console that was never used: U-4763.
//!
//! Processor and DMA cycles use the same two methods, so both obey the same
//! map and the same protections. A word cycle has an even address, as on the
//! 16-bit data bus; a byte is in the low half of the value.

use alloc::boxed::Box;

use top_state::file::PowerOn;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError};

use crate::Model;
use crate::firmware::Part;
use crate::glyph::Glyph;
use crate::map::{
    BACKUP_RAM_SIZE, Location, RamSize, Region, SETTINGS_RAM_SIZE, SPRITE_RAM_SIZE, Switches,
    decode_with_ram,
};

const MAIN: MemId = id(1);
const SPRITE: MemId = id(2);
const SETTINGS: MemId = battery(1);
const BACKUP: MemId = battery(2);

/// Main memory bytes that hold the non-maskable interrupt vector.
const NMI_VECTOR: core::ops::RangeInclusive<u32> = 0x08..=0x0b;

/// End of the part of the text window that is sprite memory.
const TEXT_END: u32 = 0x3000;
/// Where the 8x8 and 8x16 character fonts are in the font ROM.
const FONT_8X8: u32 = 0x3_d000;
const FONT_8X16: u32 = 0x3_d800;

const fn id(key: u8) -> MemId {
    MemId { path: [0; 4], key }
}

/// The battery-backed memories are a unit of their own in a state (ADR-0055,
/// section 3).
const fn battery(key: u8) -> MemId {
    MemId {
        path: [13, 0, 0, 0],
        key,
    }
}

/// Memory-mapped devices outside [`Memory`].
///
/// The location's region is one of `VramPlanes`, `VramTwoLayers`,
/// `VramOneLayer`, `TextRegisters`, `IcCard` and `WaveRam`. A device also gets
/// the addresses of its window that it does not decode, for example above
/// `CFFA0h`: it answers those with ones and ignores the write. Wave memory only
/// gets byte cycles.
pub trait Windows {
    /// Read a byte (`word` clear) or a word.
    fn read(&mut self, location: Location, word: bool) -> u16;
    /// Write a byte or a word.
    fn write(&mut self, location: Location, value: u16, word: bool);
}

/// Firmware images that the map shows.
#[derive(Clone)]
pub struct Roms {
    model: Model,
    system: Box<[u8]>,
    os: Box<[u8]>,
    font: Box<[u8]>,
    dictionary: Box<[u8]>,
    extension: [Box<[u8]>; 4],
}

impl Roms {
    /// Copy the parts that `source` returns.
    ///
    /// # Errors
    /// The first part that is missing or has the wrong size.
    pub fn new<'a>(source: impl Fn(Part) -> Option<&'a [u8]>) -> Result<Self, Part> {
        Self::for_model(Model::Console, source)
    }

    /// Assemble preidentified parts or synthetic images. For unidentified
    /// files use [`Model::manifest`] and [`crate::firmware::Firmware::roms`].
    ///
    /// # Errors
    /// Returns the first missing or incorrectly sized mapped part.
    pub fn for_model<'a>(
        model: Model,
        source: impl Fn(Part) -> Option<&'a [u8]>,
    ) -> Result<Self, Part> {
        let load = |part: Part| {
            source(part)
                .filter(|image| image.len() == part.size())
                .map(Box::from)
                .ok_or(part)
        };
        Ok(Self {
            model,
            system: load(Part::System)?,
            os: load(Part::Os)?,
            font: load(Part::Font)?,
            dictionary: load(Part::Dictionary)?,
            extension: [
                load(Part::Extension0)?,
                load(Part::Extension1)?,
                load(Part::Extension2)?,
                load(Part::Extension3)?,
            ],
        })
    }

    /// The board these images populate.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }

    /// The images, in the order of [`Part::ALL`].
    pub fn images(&self) -> impl Iterator<Item = &[u8]> {
        [&self.system, &self.os, &self.font, &self.dictionary]
            .into_iter()
            .chain(&self.extension)
            .map(|image| &image[..])
    }
}

/// What the battery kept of the two memories since the console was last on.
/// `None` for a memory of which nothing was kept.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    pub settings: Option<Box<[u8; SETTINGS_RAM_SIZE as usize]>>,
    pub backup: Option<Box<[u8; BACKUP_RAM_SIZE as usize]>>,
}

/// Fill a block of hardware memory as at power-on.
pub fn power_on_fill(block: &mut MemBlock, power: PowerOn) {
    const BLOCK: u8 = 1;
    /// From this size on, the fill goes by pages.
    const LARGE: usize = 0x10_0000;
    let MemId { path, key } = block.id();
    let (key, size) = (key.into(), block.len());
    let filled = block.update(0, size, |bytes| {
        for (offset, byte) in (0..).zip(bytes) {
            *byte = if size >= LARGE {
                power.page_byte(path, BLOCK, key, offset)
            } else {
                power.byte(path, BLOCK, key, offset)
            };
        }
    });
    debug_assert!(filled);
}

/// Latches of the board that change what a memory cycle does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Latches {
    /// Latches of the map.
    #[id(1)]
    pub switches: Switches,
    /// Port `0020h` bit 7: the vector of the non-maskable interrupt keeps its
    /// value.
    #[id(2)]
    pub protect_vector: bool,
    /// FM-R register `CFF99h` bit 0: character fonts in the text window.
    #[id(3)]
    pub font_window: bool,
    /// The text window was written. Port `05C8h` reports it.
    #[id(4)]
    pub text_written: bool,
    /// FM-R registers `CFF94h`-`CFF97h`: what the font port shows.
    #[id(5)]
    pub glyph: Glyph,
}

impl Latches {
    /// At power-on.
    pub const POWER_ON: Self = Self {
        switches: Switches::POWER_ON,
        protect_vector: false,
        font_window: false,
        text_written: false,
        glyph: Glyph::POWER_ON,
    };

    /// A processor reset, by software or after a shutdown: the low view goes
    /// back to its start, so the reset vector is in the ROM. The protections
    /// stay.
    pub fn processor_reset(&mut self) {
        self.switches = Switches {
            backup_protect: self.switches.backup_protect,
            ..Switches::POWER_ON
        };
        self.font_window = false;
    }

    /// Check a loaded copy.
    ///
    /// # Errors
    /// A latch has a bit that its register does not store.
    pub fn validate(&self) -> Result<(), StateError> {
        let Switches {
            dictionary_bank,
            backup_protect,
            ..
        } = self.switches;
        self.glyph.validate()?;
        if dictionary_bank & !0x0f == 0 && backup_protect & !0x0e == 0 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

/// The memories, their latches and the firmware.
pub struct Memory {
    ram: RamSize,
    main: MemBlock,
    sprite: MemBlock,
    settings: MemBlock,
    backup: MemBlock,
    roms: Roms,
    /// Written by the ports and registers that own each latch.
    pub latches: Latches,
}

impl Memory {
    /// Memories and latches of a standard console at power-on.
    #[must_use]
    pub fn new(roms: Roms, power: PowerOn) -> Self {
        Self::with_ram(roms, power, RamSize::default())
    }

    /// Switch on with the fitted main memory. The card shares its fill and
    /// state block with the on-board memory.
    #[must_use]
    pub fn with_ram(roms: Roms, power: PowerOn, ram: RamSize) -> Self {
        let block = |id, class, size: u32| {
            let mut block = MemBlock::new(id, class, size as usize);
            power_on_fill(&mut block, power);
            block
        };
        Self {
            ram,
            main: block(MAIN, MemClass::Volatile, ram.bytes()),
            sprite: block(SPRITE, MemClass::Volatile, SPRITE_RAM_SIZE),
            settings: block(SETTINGS, MemClass::Durable, SETTINGS_RAM_SIZE),
            backup: block(BACKUP, MemClass::Durable, BACKUP_RAM_SIZE),
            roms,
            latches: Latches::POWER_ON,
        }
    }

    /// Main memory fitted at power-on.
    #[must_use]
    pub const fn ram_size(&self) -> RamSize {
        self.ram
    }

    /// The same physical map for bus timing, processor, DMA and inspection.
    #[must_use]
    pub const fn decode(&self, address: u32) -> Location {
        decode_with_ram(address, self.latches.switches, self.ram)
    }

    /// Put back what the battery kept, at power-on.
    pub fn put_back(&mut self, battery: &Battery) {
        let Battery { settings, backup } = battery;
        for (block, kept) in [
            (&mut self.settings, settings.as_ref().map(|kept| &kept[..])),
            (&mut self.backup, backup.as_ref().map(|kept| &kept[..])),
        ] {
            if let Some(kept) = kept {
                let done = block.update(0, kept.len(), |bytes| bytes.copy_from_slice(kept));
                debug_assert!(done);
            }
        }
    }

    /// The firmware.
    #[must_use]
    pub const fn roms(&self) -> &Roms {
        &self.roms
    }

    /// Main and sprite memory, for a state.
    #[must_use]
    pub const fn volatile(&self) -> [&MemBlock; 2] {
        [&self.main, &self.sprite]
    }

    /// The same, to fill them.
    pub const fn volatile_mut(&mut self) -> [&mut MemBlock; 2] {
        [&mut self.main, &mut self.sprite]
    }

    /// The battery-backed memories, settings and backup, for a state and for the
    /// files of the player.
    #[must_use]
    pub const fn battery_backed(&self) -> [&MemBlock; 2] {
        [&self.settings, &self.backup]
    }

    /// The same, to fill them.
    pub const fn battery_backed_mut(&mut self) -> [&mut MemBlock; 2] {
        [&mut self.settings, &mut self.backup]
    }

    /// Sprite memory, for the sprite engine and the text layer.
    #[must_use]
    pub fn sprite_ram(&self) -> &[u8] {
        self.sprite.bytes()
    }

    /// A byte of the settings memory, for its ports.
    #[must_use]
    pub fn setting(&self, offset: u16) -> u8 {
        self.byte(Location {
            region: Region::SettingsRam,
            offset: u32::from(offset),
        })
    }

    /// Write a byte of the settings memory from its ports.
    pub fn set_setting(&mut self, offset: u16, value: u8) {
        self.set_byte(
            Location {
                region: Region::SettingsRam,
                offset: u32::from(offset),
            },
            value,
        );
    }

    /// Read an FM-R register of the fonts at an offset from `CFF80h`: `14h` to
    /// `17h`, `19h` and `1Ch` to `1Eh`. The others belong to the video board and
    /// the timers. `readback` is [`Output::readback`], U-4751.
    ///
    /// [`Output::readback`]: crate::video::output::Output::readback
    pub fn read_font_register(&mut self, offset: u16, readback: bool) -> u8 {
        let value = self.peek_font_register(offset, readback);
        if offset == 0x17 {
            self.latches.glyph.step();
        }
        value
    }

    /// The value that a read gives, without the step to the next row.
    #[must_use]
    pub fn peek_font_register(&self, offset: u16, readback: bool) -> u8 {
        let glyph = self.latches.glyph;
        let place = glyph.place();
        match offset {
            // The second level of kanji is present.
            0x14 => 0x80,
            0x16 => self.roms.font[place],
            0x17 => self.roms.font[place + 1],
            0x19 if readback => u8::from(self.latches.font_window),
            0x1c | 0x1d if readback => glyph.code()[usize::from(offset & 1)],
            0x1e if readback => glyph.row(),
            _ => 0xff,
        }
    }

    /// Write an FM-R register of the fonts, as for the read.
    pub fn write_font_register(&mut self, offset: u16, value: u8, readback: bool) {
        match offset {
            0x14 => self.latches.glyph.set_high(value),
            0x15 => self.latches.glyph.set_low(value),
            0x17 => self.latches.glyph.step(),
            0x19 => self.latches.font_window = value & 1 != 0,
            0x1e if readback => self.latches.glyph.set_row(value),
            _ => {}
        }
    }

    /// Read the text-window write flag without clearing it.
    #[must_use]
    pub const fn peek_text_written(&self) -> u8 {
        if self.latches.text_written { 0xff } else { 0 }
    }

    /// Read a byte of physical memory without side effects. Regions owned by
    /// external windows (video RAM, text registers, IC card, wave RAM) are
    /// answered by `window`.
    #[must_use]
    pub fn peek_byte(&self, address: u32, window: impl Fn(Location) -> u8) -> u8 {
        let location = self.decode(address);
        match location.region {
            Region::VramPlanes
            | Region::VramTwoLayers
            | Region::VramOneLayer
            | Region::TextRegisters
            | Region::IcCard
            | Region::WaveRam => window(location),
            _ => self.byte(location),
        }
    }

    /// Read port `05C8h`: ones if the text window was written since the last
    /// read. U-4745.
    pub fn take_text_written(&mut self) -> u8 {
        if core::mem::take(&mut self.latches.text_written) {
            0xff
        } else {
            0
        }
    }

    /// One read cycle. `address` is even when `word` is set.
    pub fn read(&self, address: u32, word: bool, windows: &mut impl Windows) -> u16 {
        debug_assert!(!word || address & 1 == 0);
        let location = self.decode(address);
        match location.region {
            Region::VramPlanes
            | Region::VramTwoLayers
            | Region::VramOneLayer
            | Region::TextRegisters
            | Region::IcCard => windows.read(location, word),
            // A word cycle uses the low lane only; a byte cycle works at any
            // address, so an odd operand still reaches its odd bytes.
            Region::WaveRam => windows.read(location, false) & 0xff,
            _ => {
                let low = self.byte(location);
                let high = if word {
                    self.byte(Location {
                        offset: location.offset | 1,
                        ..location
                    })
                } else {
                    0
                };
                u16::from_le_bytes([low, high])
            }
        }
    }

    /// One write cycle. `address` is even when `word` is set.
    pub fn write(&mut self, address: u32, value: u16, word: bool, windows: &mut impl Windows) {
        debug_assert!(!word || address & 1 == 0);
        let location = self.decode(address);
        match location.region {
            Region::VramPlanes
            | Region::VramTwoLayers
            | Region::VramOneLayer
            | Region::TextRegisters
            | Region::IcCard => windows.write(location, value, word),
            Region::WaveRam => windows.write(location, value & 0xff, false),
            _ => {
                let [low, high] = value.to_le_bytes();
                self.set_byte(location, low);
                if word {
                    self.set_byte(
                        Location {
                            offset: location.offset | 1,
                            ..location
                        },
                        high,
                    );
                }
            }
        }
    }

    fn byte(&self, Location { region, offset }: Location) -> u8 {
        let at = offset as usize;
        let byte = match region {
            Region::MainRam => self.main.get(at),
            Region::SpriteRam => self.sprite.get(at),
            Region::SettingsRam => self.settings.get(at),
            Region::BackupRam => self.backup.get(at),
            Region::SystemRom => self.roms.system.get(at).copied(),
            Region::OsRom => self.roms.os.get(at).copied(),
            Region::FontRom => self.roms.font.get(at).copied(),
            Region::DictionaryRom => self.roms.dictionary.get(at).copied(),
            Region::ExtensionRom => self
                .roms
                .extension
                .get(at >> 19)
                .and_then(|part| part.get(at & 0x7_ffff))
                .copied(),
            Region::Text => self.text(offset),
            _ => None,
        };
        // Open bus.
        byte.unwrap_or(0xff)
    }

    /// The text window: sprite memory, or fonts over its second half.
    fn text(&self, offset: u32) -> Option<u8> {
        let font = |base: u32| {
            self.roms
                .font
                .get((base + (offset & 0xfff)) as usize)
                .copied()
        };
        match offset {
            0..=0x0fff => self.sprite.get(offset as usize),
            0x2000..=0x2fff if self.latches.font_window => font(FONT_8X8),
            0x3000..=0x3fff if self.latches.font_window => font(FONT_8X16),
            0x1000..TEXT_END if !self.latches.font_window => self.sprite.get(offset as usize),
            _ => None,
        }
    }

    fn set_byte(&mut self, Location { region, offset }: Location, value: u8) {
        let at = offset as usize;
        let stored = match region {
            Region::MainRam if self.latches.protect_vector && NMI_VECTOR.contains(&offset) => true,
            Region::MainRam => self.main.set(at, value),
            Region::SpriteRam => self.sprite.set(at, value),
            Region::SettingsRam => self.settings.set(at, value),
            Region::BackupRam if self.latches.switches.backup_writable(offset) => {
                self.backup.set(at, value)
            }
            // The fonts hide the memory from reads only.
            Region::Text if offset < TEXT_END => {
                self.latches.text_written = true;
                self.sprite.set(at, value)
            }
            _ => true,
        };
        debug_assert!(stored);
    }
}

#[cfg(test)]
pub(crate) mod tests;
