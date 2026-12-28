// SPDX-License-Identifier: MPL-2.0
//! Cartridge boards and the Mode 1 expansion aperture. With a cartridge in
//! the console, the unit decodes `$400000-$7FFFFF`; a board that decodes the
//! same range cannot be combined with it. Decode evidence is in the header of
//! `crates/top-core/src/mcd/mod.rs`.

/// Why a cartridge board profile conflicts with Mode 1 Mega CD decode
/// (`$400000–$7FFFFF`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CdCartridgeConflict {
    /// Linear 64 Mbit (`Flatmap64`) maps `$000000–$7FFFFF`, overlapping CD.
    Flatmap64,
    /// CD-boot backup RAM cartridge decodes `$400000–$7FFFFF` (Mode 2 only).
    CdBackupCart,
    /// Realtec mappers decode control writes at `$400000–$404000`.
    RealtecExpansionRegisters,
    /// `EverDrive` Pro can swap cartridge and expansion apertures (`$400000–$7FFFFF`).
    ApertureSwapMapper,
    /// Parallel save window extends into `$400000–$7FFFFF`.
    SaveInExpansionWindow { start: u32, end: u32 },
    /// Flash aperture or upper-ROM decode extends into `$400000–$7FFFFF`.
    FlashInExpansionWindow { aperture: u32, upper_rom: bool },
}

/// Validate that a resolved cartridge PCB profile does not overlap the Mode 1
/// Mega CD expansion aperture (`$400000–$7FFFFF`).
///
/// # Errors
/// Returns the specific overlap reason when the cartridge decode conflicts with
/// Mode 1 CD attachment.
pub const fn check_cartridge_conflict(board: top_cart::Board) -> Result<(), CdCartridgeConflict> {
    use top_cart::{Mapper, Save};
    match board.mapper {
        Mapper::Flatmap64 => return Err(CdCartridgeConflict::Flatmap64),
        Mapper::CdBackup(_) | Mapper::EverDriveCdRam128 | Mapper::EverDriveCdRam256 => {
            return Err(CdCartridgeConflict::CdBackupCart);
        }
        Mapper::RealtecPins | Mapper::RealtecSpan => {
            return Err(CdCartridgeConflict::RealtecExpansionRegisters);
        }
        Mapper::EverDrivePro => return Err(CdCartridgeConflict::ApertureSwapMapper),
        _ => {}
    }
    match board.save {
        Save::Parallel(p) if p.end >= 0x40_0000 => {
            Err(CdCartridgeConflict::SaveInExpansionWindow {
                start: p.start,
                end: p.end,
            })
        }
        Save::Flash(f) if f.upper_rom || f.aperture > 0x40_0000 => {
            Err(CdCartridgeConflict::FlashInExpansionWindow {
                aperture: f.aperture,
                upper_rom: f.upper_rom,
            })
        }
        _ => Ok(()),
    }
}
