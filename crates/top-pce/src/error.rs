// SPDX-License-Identifier: MPL-2.0
//! Why a machine cannot be built or an input cannot be accepted.

use top_state::StateError;
use top_time::PceTimeError;

use crate::cd::GamesExpressHardwareError;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PceError {
    RomSize,
    SaveImage,
    ExpansionConflict,
    State(StateError),
    Time(PceTimeError),
    Past,
    QueueFull,
    OrdinalExhausted,
    /// The installed topology has no device in that slot that takes the input.
    Device,
    CdMedia,
    CdUnavailable,
    LdFirmwareMissing,
    LdFirmwareInvalid,
    LdMediaMissing,
    LdMediaInvalid,
    /// The Arcade Card Duo adds no 192 KiB, so it needs Super CD-ROM² or
    /// Duo hardware. Original units take the Arcade Card Pro.
    ArcadeDuoNeedsSuperCd,
    /// The Arcade Card is the slot occupant: no banked `HuCard` mapper can
    /// share it.
    ArcadeSlotOccupied,
    GamesExpressHardware(GamesExpressHardwareError),
}
