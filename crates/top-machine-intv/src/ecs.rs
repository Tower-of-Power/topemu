// SPDX-License-Identifier: MPL-2.0
//! ECS wiring and the two state instances of ADR-0050 §3. Bus behaviour
//! and sources are in `top_intv::ecs`. Firmware stays with the console
//! images so a power cycle can reattach the same three ROMs.

use alloc::{boxed::Box, vec::Vec};

use top_ay::{AyChip, AySnapshot, AyVariant};
use top_intv::{
    ecs::{BASES, Ecs, PAGE_WORDS, RAM_BYTES, ROM_WORDS, Region},
    memory::DECLE_MASK,
    profile::{FirmwareRole, LaunchError, Model, identities},
};
use top_state::{MemBlock, MemClass, MemId, Pod, file::Schema};

use crate::{FirmwareImage, board::read_sound};

pub(crate) const ECS_PATH: [u8; 4] = [5, 0, 0, 0];
pub(crate) const PSG_PATH: [u8; 4] = [5, 1, 0, 0];
pub(crate) const ECS_SCHEMA: Schema<Ecs> = Schema {
    tag: *b"IVEC",
    version: 2,
    previous: None,
};
pub(crate) const ECS_WIRING: &[u8] =
    b"ECS; 2:1 7:0 E:1, 2KiB RAM, AY-3-8917 at $00F0, controllers or keyboards, six equal channels";

/// Each segment must independently match its assigned digest and length.
/// The order in which the user supplies them does not matter.
pub(crate) fn rom_from_images(images: &[FirmwareImage<'_>]) -> Result<Box<[u16]>, LaunchError> {
    let missing = LaunchError::MissingFirmware(FirmwareRole::EcsRom);
    let mut rom = Vec::with_capacity(ROM_WORDS);
    for address in BASES {
        let known = identities(Model::MasterComponent, FirmwareRole::EcsRom)
            .find(|image| image.address == address)
            .ok_or(missing)?;
        let image = images
            .iter()
            .find(|image| image.sha1 == known.sha1 && image.bytes.len() == PAGE_WORDS * 2)
            .ok_or(missing)?;
        rom.extend(
            image
                .bytes
                .chunks_exact(2)
                .map(|pair| known.order.word([pair[0], pair[1]])),
        );
    }
    Ok(rom.into_boxed_slice())
}

#[derive(Clone, Copy, Pod)]
pub(crate) struct EcsScalars {
    #[id(1)]
    pub(crate) unit: Ecs,
    #[id(2)]
    pub(crate) sound: AySnapshot,
}

impl Default for EcsScalars {
    fn default() -> Self {
        Self {
            unit: Ecs::COLD,
            sound: AySnapshot::cold(AyVariant::Ay38914),
        }
    }
}

pub(crate) struct EcsUnit {
    pub(crate) unit: Ecs,
    pub(crate) sound: AyChip,
    pub(crate) ram: MemBlock,
}

impl EcsUnit {
    pub(crate) fn new(rom: Option<&[u16]>) -> Result<Self, LaunchError> {
        if rom.is_none_or(|words| words.len() != ROM_WORDS) {
            return Err(LaunchError::MissingFirmware(FirmwareRole::EcsRom));
        }
        let id = MemId {
            path: ECS_PATH,
            key: 1,
        };
        Ok(Self {
            unit: Ecs::COLD,
            sound: AyChip::cold(AyVariant::Ay38914),
            ram: MemBlock::new(id, MemClass::Volatile, RAM_BYTES),
        })
    }

    pub(crate) fn scalars(&self) -> EcsScalars {
        EcsScalars {
            unit: self.unit,
            sound: self.sound.snapshot(),
        }
    }

    pub(crate) fn peek(&self, address: u16, rom: Option<&[u16]>) -> Option<u16> {
        match self.unit.region(address)? {
            Region::Psg(offset) => Some(read_sound(
                &mut { self.sound },
                self.unit.pins(self.sound.registers()),
                offset,
            )),
            Region::Ram(offset) => self.ram.get(offset).map(u16::from),
            Region::Rom(offset) => rom?.get(offset).map(|word| word & DECLE_MASK),
        }
    }

    pub(crate) fn read(&mut self, address: u16, rom: Option<&[u16]>) -> Option<u16> {
        if let Some(Region::Psg(offset)) = self.unit.region(address) {
            let pins = self.unit.pins(self.sound.registers());
            return Some(read_sound(&mut self.sound, pins, offset));
        }
        self.peek(address, rom)
    }

    pub(crate) fn write(&mut self, address: u16, data: u16) {
        let low = data.to_le_bytes()[0];
        match self.unit.region(address) {
            Some(Region::Psg(offset)) => {
                self.sound
                    .write_register(crate::psg::REGISTER_ORDER[usize::from(offset)], low);
            }
            Some(Region::Ram(offset)) => self.store(offset, low),
            Some(Region::Rom(_)) | None => self.unit.select(address, data),
        }
    }

    pub(crate) fn store(&mut self, offset: usize, byte: u8) {
        let stored = self.ram.set(offset, byte);
        debug_assert!(stored, "the ECS decoder covers exactly its RAM");
    }
}
