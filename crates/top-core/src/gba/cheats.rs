// SPDX-License-Identifier: MPL-2.0
//! Timestamped raw cheat definitions and field writes (ADR-0034).

use top_cheats::gba::{RawPatch, Target, Width};
use top_state::Pod;

use super::{Gba, GbaContent, GbaCut, GbaIdentity, System};

/// Maximum number of enabled raw patches in a standalone set.
pub const GBA_MAX_CHEATS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Pod)]
pub(super) struct PatchList {
    #[id(1)]
    records: [u64; GBA_MAX_CHEATS],
}

impl Default for PatchList {
    fn default() -> Self {
        Self {
            records: [0; GBA_MAX_CHEATS],
        }
    }
}

impl PatchList {
    fn decode(record: u64) -> Option<RawPatch> {
        let bytes = record.to_le_bytes();
        let kind = if bytes[7] & 0x80 == 0 {
            Target::Ram
        } else {
            Target::Rom
        };
        let width = match (bytes[7] >> 4) & 7 {
            1 => Width::Byte,
            2 => Width::Half,
            4 => Width::Word,
            _ => return None,
        };
        let address = u32::from_le_bytes(bytes[4..].try_into().ok()?) & 0x0fff_ffff;
        let value = u32::from_le_bytes(bytes[..4].try_into().ok()?);
        Some(RawPatch {
            kind,
            address,
            width,
            value,
        })
    }

    fn encode(patch: RawPatch) -> u64 {
        let metadata =
            u32::from(patch.width as u8) << 28 | (u32::from(patch.kind == Target::Rom) << 31);
        u64::from(patch.value) | (u64::from(patch.address | metadata) << 32)
    }

    pub(super) fn patches(&self) -> impl Iterator<Item = RawPatch> + '_ {
        self.records.iter().copied().map_while(Self::decode)
    }

    fn valid(&self, identity: &GbaIdentity, mapped_rom: bool) -> bool {
        let rom_len = match identity.content {
            GbaContent::Cartridge(media) if !mapped_rom => media.len,
            _ => 0,
        };
        let count = self
            .records
            .iter()
            .take_while(|&&record| record != 0)
            .count();
        self.records[..count].iter().all(|&record| {
            Self::decode(record).is_some_and(|patch| {
                patch.validate().is_ok()
                    && (patch.kind == Target::Ram
                        || patch.address < 0x0a00_0000
                            && u64::from(patch.address - 0x0800_0000)
                                + u64::from(patch.width as u8)
                                <= rom_len)
            })
        }) && self.records[count..].iter().all(|&record| record == 0)
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Pending {
    #[id(1)]
    pub(super) at: u64,
    #[id(2)]
    pub(super) patches: PatchList,
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct Cheats {
    #[id(1)]
    pub(super) active: PatchList,
    #[id(2)]
    pub(super) pending: Option<Pending>,
}

impl Cheats {
    pub(super) fn valid(&self, identity: &GbaIdentity, mapped_rom: bool) -> bool {
        self.active.valid(identity, mapped_rom)
            && self
                .pending
                .is_none_or(|pending| pending.patches.valid(identity, mapped_rom))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GbaCheatError {
    WrongCut,
    AlreadyQueued,
    TooMany,
    Invalid(top_cheats::DecodeError),
    OutsideRom,
    Refused,
}

impl System<Gba> {
    /// Queue a replacement for the complete enabled set at the current cut.
    ///
    /// # Errors
    /// Refuses a foreign cut, overlapping mutation, or invalid patch set.
    pub fn queue_gba_cheats(
        &mut self,
        at: GbaCut,
        patches: &[RawPatch],
    ) -> Result<(), GbaCheatError> {
        if at != self.gba_cut() || at.edge() == u64::MAX {
            return Err(GbaCheatError::WrongCut);
        }
        let machine = &mut self.machine.sys;
        if machine.cheats.pending.is_some() {
            return Err(GbaCheatError::AlreadyQueued);
        }
        if patches.len() > GBA_MAX_CHEATS {
            return Err(GbaCheatError::TooMany);
        }
        let mut list = PatchList::default();
        for (record, &patch) in list.records.iter_mut().zip(patches) {
            patch.validate().map_err(GbaCheatError::Invalid)?;
            let mut patch = patch;
            if patch.kind == Target::Rom {
                let cart = machine
                    .devices
                    .cart
                    .0
                    .as_ref()
                    .ok_or(GbaCheatError::OutsideRom)?;
                patch.address = cart
                    .cheat_address(patch.address, patch.width)
                    .ok_or(GbaCheatError::OutsideRom)?;
            }
            *record = PatchList::encode(patch);
        }
        machine.cheats.pending = Some(Pending {
            at: at.edge(),
            patches: list,
        });
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// Whether the current or pending set changes the ordinary machine.
    #[must_use]
    pub fn gba_live_cheats(&self) -> bool {
        let cheats = &self.machine.sys.cheats;
        cheats.active.patches().next().is_some()
            || cheats
                .pending
                .is_some_and(|set| set.patches.patches().next().is_some())
    }
}
