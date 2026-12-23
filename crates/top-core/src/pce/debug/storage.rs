// SPDX-License-Identifier: MPL-2.0
//! Debugger access to backing RAM. Writes bypass guest bus ports and latches.

use top_state::{MemBlock, MemId, Stateful};

use super::{Pce, PceSpace, System};
use crate::pce::{PceExt, PceStorageExt, board, cd, expansion::Expansion, mapper, video};

impl PceStorageExt for System<Pce> {
    fn pce_debug_bytes(&self, space: PceSpace) -> Option<&[u8]> {
        let devices = &self.machine().devices;
        match space {
            PceSpace::Wram => Some(devices.wram.bytes()),
            PceSpace::Card => Some(devices.card.bytes()),
            PceSpace::ArcadeRam => self.pce_arcade_ram(),
            PceSpace::CardRam => devices.card.ram().map(MemBlock::bytes),
            PceSpace::BackupRam => self.pce_bram(),
            PceSpace::CdWorkRam => self.pce_cd_work_ram(),
            PceSpace::SuperRam => self.pce_super_ram(),
            PceSpace::AdpcmRam => self.pce_adpcm_ram(),
            _ => None,
        }
    }

    fn pce_debug_storage_id(&self, space: PceSpace) -> Option<MemId> {
        let devices = &self.machine().devices;
        Some(match space {
            PceSpace::Wram => board::WRAM,
            PceSpace::Card => mapper::ROM,
            PceSpace::ArcadeRam => mapper::arcade::RAM,
            PceSpace::CardRam => devices.card.ram()?.id(),
            PceSpace::BackupRam => devices.expansion.bram()?.0.id(),
            PceSpace::CdWorkRam => cd::board::WORK,
            PceSpace::SuperRam => cd::board::SUPER_RAM,
            PceSpace::AdpcmRam => cd::adpcm::RAM,
            _ => return None,
        })
    }

    fn pce_storage_space(&self, id: MemId) -> Option<PceSpace> {
        Some(match id {
            board::WRAM => PceSpace::Wram,
            mapper::ROM => PceSpace::Card,
            mapper::RAM | mapper::TENNOKOE_RAM => PceSpace::CardRam,
            cd::board::WORK => PceSpace::CdWorkRam,
            cd::board::SUPER_RAM => PceSpace::SuperRam,
            cd::adpcm::RAM => PceSpace::AdpcmRam,
            mapper::arcade::RAM => PceSpace::ArcadeRam,
            video::VRAM => PceSpace::Vram,
            video::VRAM1 => PceSpace::Vram1,
            video::SATB => PceSpace::Satb,
            video::SATB1 => PceSpace::Satb1,
            video::PALETTE => PceSpace::Palette,
            other
                if self
                    .machine()
                    .devices
                    .expansion
                    .bram()
                    .is_some_and(|(ram, _)| ram.id() == other) =>
            {
                PceSpace::BackupRam
            }
            _ => return None,
        })
    }

    fn pce_debug_write(&mut self, space: PceSpace, offset: usize, bytes: &[u8]) -> bool {
        if space == PceSpace::Card {
            return false;
        }
        let Some(old) = offset
            .checked_add(bytes.len())
            .and_then(|end| self.pce_debug_bytes(space)?.get(offset..end))
        else {
            return false;
        };
        if old == bytes {
            return true;
        }
        self.access(&board::owner::KEY)
            .edit_with(
                |_| (),
                |machine| {
                    let devices = &mut machine.devices;
                    let changed = match space {
                        PceSpace::Wram => devices.wram.write(offset, bytes),
                        PceSpace::CardRam => devices
                            .card
                            .ram_mut()
                            .is_some_and(|ram| ram.write(offset, bytes)),
                        PceSpace::BackupRam => devices
                            .expansion
                            .bram_mut()
                            .is_some_and(|(ram, _)| ram.write(offset, bytes)),
                        PceSpace::ArcadeRam => match &mut devices.expansion {
                            Expansion::Cd(cd) => cd
                                .arcade
                                .as_mut()
                                .is_some_and(|card| card.ram.write(offset, bytes)),
                            _ => false,
                        },
                        PceSpace::CdWorkRam | PceSpace::SuperRam | PceSpace::AdpcmRam => {
                            let id = match space {
                                PceSpace::CdWorkRam => cd::board::WORK,
                                PceSpace::SuperRam => cd::board::SUPER_RAM,
                                _ => cd::adpcm::RAM,
                            };
                            let mut changed = false;
                            machine.blocks_mut(|ram| {
                                if ram.id() == id {
                                    changed = ram.write(offset, bytes);
                                }
                            });
                            changed
                        }
                        _ => false,
                    };
                    Ok((changed, changed))
                },
            )
            .unwrap_or(false)
    }
}
