// SPDX-License-Identifier: MPL-2.0
//! CD-ROM² of the PC Engine, under the names the assembly uses.
//!
//! The units, the drive and the specification are in `top_pce::cd`. The
//! tests here are the ones that need a whole console.

pub use top_pce::cd::{
    ARCADE_PRO_FIRMWARE_SHA1, AdpcmView, BusPhase, CdBoard, CdBoot, CdUnit, CdView, CommandRecord,
    FirmwareRole, GamesExpressHardwareError, PhaseRecord, PlayState, SectorRecord, SuperProvider,
    TransferView, audio,
};
pub(super) use top_pce::cd::{BRAM_LEN, Channel, SUPER_RAM, TrayEvent, WORK, adpcm};

#[cfg(test)]
mod tests;
