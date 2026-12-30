// SPDX-License-Identifier: MPL-2.0
//! Debugger attribution for the native program image and parallel SRAM.
//! Uses the live beat, aperture, save and mapper decoders. No alternate
//! mapping for boards whose devices or secondary stores own the beat.

use super::{APERTURE, Beat, Cartridge, Mapper, ParallelKind, Save, mapper::WINDOW};
use top_bus::{CycleReq, Size, observe::MdCartByte as Byte};

impl Cartridge {
    /// Mega CD slots can also expose a low-lane backup cartridge.
    #[must_use]
    pub fn debug_cd_origins(&self, req: &CycleReq) -> [Byte; 2] {
        if let Mapper::CdBackup(size) = self.config.board.mapper {
            let write = req.kind.is_write();
            let miss = if write {
                Byte::IgnoredWrite
            } else {
                Byte::Unbacked
            };
            let mut lanes = [miss; 2];
            if self.selects_save(req) {
                let index = ((req.addr - 0x60_0000) as usize / 2) % size.bytes();
                lanes[usize::from(req.size == Size::Word)] = u32::try_from(index)
                    .map_or(Byte::Unknown, |offset| {
                        Byte::Storage(top_bus::observe::mcd::BACKUP, offset)
                    });
            }
            return lanes;
        }
        self.debug_origins(req)
    }

    /// Resolve a CPU beat before its read side effects or write. The first
    /// entry is always the first addressed byte, including odd byte cycles.
    #[must_use]
    pub fn debug_origins(&self, req: &CycleReq) -> [Byte; 2] {
        let Some(beat) = Beat::new(req) else {
            return [Byte::Unknown; 2];
        };
        let board = self.config.board;
        let write = req.kind.is_write();
        if beat.time_port() {
            return [Byte::Unbacked; 2];
        }
        if self.selected_unit(beat.addr).is_some()
            || matches!(board.save, Save::Flash(_))
            || matches!(
                board.mapper,
                Mapper::Xband
                    | Mapper::PapriumReplacement { .. }
                    | Mapper::CdBackup(_)
                    | Mapper::EverDriveCdRam128
                    | Mapper::EverDriveCdRam256
            )
            || (write
                && !matches!(
                    board.mapper,
                    Mapper::Linear
                        | Mapper::Ssf
                        | Mapper::SsfWide8
                        | Mapper::EverDriveX
                        | Mapper::EverDriveV2
                        | Mapper::EverDrivePro
                        | Mapper::MegaSdSsf2
                        | Mapper::MegaSdWritable
                ))
        {
            return [Byte::Unknown; 2];
        }
        // MegaSD intercepts the bus address before aperture translation.
        if board.megasd.is_some()
            && ((write && beat.addr == 0x03_f7fa) || self.scalars.megasd.read(beat.addr).is_some())
        {
            return [Byte::Unbacked; 2];
        }
        let Some(base) = self.logical_address(beat.addr) else {
            if board.mapper == Mapper::Flatmap64 && beat.addr < 2 * APERTURE && !write {
                return [req.addr, req.addr + 1].map(|a| self.program_origin(a & board.rom_mask));
            }
            return [Byte::Unbacked; 2];
        };
        if base >= APERTURE
            || (board.mapper == Mapper::Sf001 && self.scalars.mapper.control & 0x40 != 0)
            || (self.meganet.is_some() && (super::meganet::FIRST..APERTURE).contains(&base))
            || if write {
                self.selected_write_port(Beat { addr: base, ..beat })
            } else {
                self.selected_read_port(base)
            }
        {
            return [Byte::Unbacked; 2];
        }
        let first = base | (req.addr & 1);
        let mut lanes = [self.lane_origin(first, write), Byte::Unbacked];
        if req.size == Size::Word {
            lanes[1] = self.lane_origin(first + 1, write);
        }
        lanes
    }

    fn selected_write_port(&self, beat: Beat) -> bool {
        let board = self.config.board;
        (self.transport.is_some() && self.scalars.transport.overlay_write(board, beat).is_some())
            || (board.jcart && (0x38_0000..APERTURE).contains(&beat.addr))
            || matches!(board.save, Save::Eeprom(e)
                if Self::serial_lines(e.wiring, beat, &self.scalars.serial).is_some())
    }

    fn lane_origin(&self, addr: u32, write: bool) -> Byte {
        let board = self.config.board;
        let miss = if write {
            Byte::IgnoredWrite
        } else {
            Byte::Unbacked
        };
        if let Some((save, writable)) = self.parallel(addr) {
            if let Some(offset) = save.index(addr) {
                if save.kind != ParallelKind::Sram {
                    return Byte::Unknown;
                }
                if write && !writable {
                    return Byte::IgnoredWrite;
                }
                return u32::try_from(offset).map_or(Byte::Unknown, Byte::Sram);
            }
            if !save.other_lane_rom {
                return miss;
            }
        }
        if write && !self.scalars.mapper.writable_rom(board.mapper) {
            return miss;
        }
        if self
            .scalars
            .mapper
            .banked_save(board.mapper, addr)
            .is_some()
        {
            // The backup device is distinct from parallel SRAM.
            return Byte::Unknown;
        }
        if !write && !self.cheats.rom_is_empty() && self.cheats.rom_word(addr & !1).is_some() {
            return Byte::Unknown;
        }
        self.program_index(addr)
            .map_or(miss, |index| self.program_origin(index))
    }

    fn program_origin(&self, offset: u32) -> Byte {
        // Compatibility zero fill and extra writable capacity have no byte
        // in the normalized input. Never fold either into the image.
        if offset as usize >= self.config.image_bytes() {
            return Byte::Unbacked;
        }
        let bank = match self.config.board.mapper {
            Mapper::Ssf
            | Mapper::SsfWide8
            | Mapper::MegaSdSsf2
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::PierSolar { .. } => u16::try_from(offset / WINDOW).ok(),
            _ => None,
        };
        Byte::Program { offset, bank }
    }
}
