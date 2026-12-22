// SPDX-License-Identifier: MPL-2.0
//! Timestamped cheat definitions and field writes (ADR-0034).

use top_cheats::gba::{ListError, Operation, Program, RawPatch, Target, Width};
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

// A ROM record always has address bit 27 set. In active records this bit
// instead records whether the latest cheat pass reached the ROM instruction.
const ROM_ACTIVE: u64 = 1 << 59;

impl PatchList {
    pub(super) fn op(&self, index: usize) -> Option<(Operation, usize, bool)> {
        let first = *self.records.as_slice().get(index)?;
        let len = Operation::record_len(first);
        let mut record = [0; 3];
        record[..len].copy_from_slice(self.records.as_slice().get(index..index + len)?);
        let rom = len == 1 && first >> 63 != 0;
        if rom {
            record[0] |= ROM_ACTIVE;
        }
        Operation::from_record(record).map(|op| (op, index + len, !rom || first & ROM_ACTIVE != 0))
    }

    pub(super) fn set_rom_active(&mut self, index: usize, active: bool) {
        self.records[index] = (self.records[index] & !ROM_ACTIVE) | (u64::from(active) << 59);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.records[0] == 0
    }

    fn entries(&self) -> impl Iterator<Item = (usize, Operation, bool)> + '_ {
        let mut index = 0;
        core::iter::from_fn(move || {
            let at = index;
            let (op, next, active) = self.op(index)?;
            index = next;
            Some((at, op, active))
        })
    }

    pub(super) fn rom_patches(&self) -> impl Iterator<Item = RawPatch> + '_ {
        self.entries().filter_map(|(_, op, active)| match op {
            Operation::Patch(patch) if active && patch.kind == Target::Rom => Some(patch),
            _ => None,
        })
    }

    pub(super) fn skip(&self, mut index: usize, count: u32) -> usize {
        for _ in 0..count {
            let Some(&first) = self.records.as_slice().get(index) else {
                break;
            };
            index += Operation::record_len(first);
        }
        index
    }

    fn valid(&self, identity: &GbaIdentity, mapped_rom: bool, pending: bool) -> bool {
        let rom_len = match identity.content {
            GbaContent::Cartridge(media) if !mapped_rom => media.len,
            _ => 0,
        };
        let count = self.entries().count();
        let mut end = 0;
        self.entries().enumerate().all(|(i, (at, op, active))| {
            end = at + Operation::record_len(self.records[at]);
            op.validate(count - i - 1).is_ok()
                && (!pending || active)
                && match op {
                    Operation::Patch(patch) if patch.kind == Target::Rom => {
                        patch.address < 0x0a00_0000
                            && u64::from(patch.address - 0x0800_0000)
                                + u64::from(patch.width.bytes())
                                <= rom_len
                    }
                    Operation::RomHalf { .. } => false,
                    _ => true,
                }
        }) && self.records[end..].iter().all(|&record| record == 0)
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
        self.active.valid(identity, mapped_rom, false)
            && self
                .pending
                .is_none_or(|pending| pending.patches.valid(identity, mapped_rom, true))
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
    List(ListError),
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
        self.queue_cheat_operations(
            at,
            patches
                .iter()
                .copied()
                .map(|patch| (0, Operation::Patch(patch))),
        )
    }

    /// Queue a validated device program for the same timestamped cheat point.
    ///
    /// # Errors
    /// Refuses a foreign cut, overlapping mutation, or incompatible program.
    pub fn queue_gba_cheat_program(
        &mut self,
        at: GbaCut,
        program: &Program,
    ) -> Result<(), GbaCheatError> {
        let id = self
            .machine
            .sys
            .devices
            .cart
            .0
            .as_ref()
            .and_then(|cart| cart.rom().get(0xac..0xb0))
            .and_then(|bytes| bytes.try_into().ok())
            .map(u32::from_le_bytes);
        program.check_game_id(id).map_err(GbaCheatError::List)?;
        self.queue_cheat_operations(at, program.entries())
    }

    fn queue_cheat_operations(
        &mut self,
        at: GbaCut,
        operations: impl ExactSizeIterator<Item = (usize, Operation)>,
    ) -> Result<(), GbaCheatError> {
        if at != self.gba_cut() || at.edge() == u64::MAX {
            return Err(GbaCheatError::WrongCut);
        }
        let machine = &mut self.machine.sys;
        if machine.cheats.pending.is_some() {
            return Err(GbaCheatError::AlreadyQueued);
        }
        let mut operations = operations.peekable();
        if operations.peek().is_some_and(|&(line, _)| line == 0)
            && operations.len() > GBA_MAX_CHEATS
        {
            return Err(GbaCheatError::TooMany);
        }
        let mut list = PatchList::default();
        let mut index = 0;
        for (line, mut op) in operations {
            if let Operation::Patch(patch) = op {
                patch.validate().map_err(GbaCheatError::Invalid)?;
            }
            if let Operation::RomHalf { offset, value } = op {
                let address = 0x0800_0000 | offset;
                let physical = machine
                    .devices
                    .cart
                    .0
                    .as_ref()
                    .and_then(|cart| cart.cheat_address(address, Width::Half));
                if physical != Some(address) {
                    return Err(GbaCheatError::List(ListError {
                        line,
                        reason: "ROM patch is outside the physical cartridge image",
                    }));
                }
                op = Operation::Patch(RawPatch {
                    kind: Target::Rom,
                    address,
                    width: Width::Half,
                    value: u32::from(value),
                });
            } else if let Operation::Patch(patch) = &mut op
                && patch.kind == Target::Rom
            {
                patch.address = machine
                    .devices
                    .cart
                    .0
                    .as_ref()
                    .and_then(|cart| cart.cheat_address(patch.address, patch.width))
                    .ok_or_else(|| {
                        if line == 0 {
                            GbaCheatError::OutsideRom
                        } else {
                            GbaCheatError::List(ListError {
                                line,
                                reason: "ROM patch is outside the unbanked cartridge image",
                            })
                        }
                    })?;
            }
            let record = op.to_record();
            let len = Operation::record_len(record[0]);
            let dest = list.records.get_mut(index..index + len).ok_or_else(|| {
                if line == 0 {
                    GbaCheatError::TooMany
                } else {
                    GbaCheatError::List(ListError {
                        line,
                        reason: "enabled cheat program exceeds machine capacity",
                    })
                }
            })?;
            dest.copy_from_slice(&record[..len]);
            index += len;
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
        !cheats.active.is_empty() || cheats.pending.is_some_and(|set| !set.patches.is_empty())
    }
}
