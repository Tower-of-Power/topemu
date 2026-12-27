// SPDX-License-Identifier: MPL-2.0
//! 3DO Interactive Multiplayer (`tdo`) — board composition.
//!
//! | Physical unit or connector | Implementation | Kernel or shared core dependency |
//! | --- | --- | --- |
//! | Retail console board and reset decode | `board` (spec), `bus`, `config`, `machine` | Assembly uses the kernel. Board routing owns the XBUS fabric. Profile and firmware data are independent. |
//! | ARM60, MADAM, CLIO, DSPP | `top-arm::armv3`, `top-madam`, `top-clio`, `top-dspp` | None in the chips |
//! | DRAM, VRAM, Slow Bus NVRAM, ROM1 and optional Kanji ROM2 | `bus`, `config`, `nvram` | Board routing and NVRAM boot use the core. |
//! | Video encoder input and audio DAC path | `top-clio`, `video`; `top-dspp`, `audio` | Video output uses the kernel. Audio conversion is independent. |
//! | XBUS internal CD-ROM and external expansion connector | `xbus`, with host registers in `top-clio` | Fabric owns the core-dependent MEI drive. |
//! | Matsushita/MEI CD-ROM drive, tray and disc | `drive` (spec), `drive_impl` | Shared core disc media and frame access |
//! | DE-9 Control Port and downstream daisy-chain connectors | `pbus` (spec), `pbus_chain` | None in the link. MADAM DMA scheduling stays in the assembly. |
//! | Standard pad and headphone controls, mouse/trackball, flightstick, fighting stick and arcade pod | `pbus_chain::devices` | None |
//! | GameGun and optical timing | `pbus_chain::devices`, `pbus_chain::gun` | None |
//! | FMV expansion connector and MPEG cartridge | `pbus` (survey only, #903) | No cartridge implementation |

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

extern crate alloc;

pub mod board;
pub mod bus;
pub mod debug;
pub mod drive;
pub mod drive_impl;
mod ext;
mod faults;
pub mod machine;
mod nvram;
pub mod pbus;
mod stages;
pub mod state;
pub mod video;
pub mod xbus;

#[cfg(test)]
mod audio_tests;
#[cfg(test)]
mod cel_tests;
#[cfg(test)]
mod drive_tests;
#[cfg(test)]
mod gameplay_tests;
#[cfg(test)]
mod open_rom_tests;
#[cfg(test)]
mod opt_tests;
#[cfg(test)]
mod pbus_tests;
#[cfg(test)]
mod play_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod video_tests;

use top_tdo::pbus_chain;
pub use top_tdo::{audio, config};

pub use audio::{
    AUDIO_CHUNK, AUDIO_RATE, AUDIO_VERSION, RESAMPLER_DEN, RESAMPLER_NUM, TDO_AUDIO_SOURCE_ID,
    TdoAudioState,
};
/// The extension traits of `System<Tdo>`, for a glob import.
pub mod prelude {
    pub use super::{TdoDebugExt, TdoExt, TdoStateExt};
}

pub use bus::{
    DRAM_KEY, DRAM_LEN, NVRAM_KEY, NVRAM_LEN, TdoBoardState, UNCLAIMED_WORD, VRAM_KEY, VRAM_LEN,
};
pub use config::{
    DEFAULT_SEED, KANJI_TRIMMED_LEN, ROM_LEN, TdoAsic, TdoBootError, TdoCdSpeed,
    TdoCdSpeedQualification, TdoCelSpeed, TdoClockMultiplier, TdoClockMultiplierError, TdoConfig,
    TdoExecutionProfile, TdoFirmware, TdoFirmwareClass, TdoProfile, qualified_tdo_cd_speeds,
    tdo_cd_speed_native_only_reason, tdo_cd_speed_qualification, validate_tdo_cd_speed,
};
pub use ext::{TdoDebugExt, TdoExt, TdoStateExt};
pub use faults::TdoFaultProbe;
/// Versioned schedule string used by the Play fingerprint.
pub const PLAY_POLICY: &[u8] = machine::play::POLICY;
/// Matching behaviour epoch for a cold boot with this schedule.
pub const PLAY_BEHAVIOUR_EPOCH: u32 = machine::play::BEHAVIOUR_EPOCH;
pub use machine::{
    ARM_MASTER_ID, AUDIO_DMA_MASTER_ID, MADAM_CEL_MASTER_ID, MADAM_SPORT_MASTER_ID,
    MADAM_VDL_MASTER_ID, PBUS_MASTER_ID, Tdo, TdoMachine, XBUS_DMA_MASTER_ID,
};
pub use nvram::{TdoFrameDisposition, TdoNvramProfiles};
pub use pbus_chain::{PBUS_CHUNK, PBUS_SLOTS, PBUS_VERSION, TdoController, TdoPbusState};
pub use state::{
    ARM_CHUNK, ARM_VERSION, BOARD_CHUNK, BOARD_VERSION, TdoFileTools, TdoParameters, TdoScalars,
};
pub use video::{
    TDO_VIDEO_CODES_CAP, TDO_VIDEO_LINES_CAP, TDO_VIDEO_SPANS_CAP, TdoField, TdoRetain,
    TdoVideoArena,
};
pub use xbus::{
    DRIVE_BUF_KEY, DRIVE_BUF_LEN, DRIVE_CHUNK, DRIVE_VERSION, DriveMotion, DriveTiming,
    MAX_DISC_FRAMES, MeiDrive, MeiDriveState, PREGAP_FRAMES, TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY,
    TRAY_OP_NONE, TRAY_OP_OPEN, TdoDisc, TdoDiscError, XBUS_CHUNK, XBUS_DMA_MIN_BEAT_B_TICKS,
    XBUS_VERSION, XbusFabric, XbusFabricState, XbusFault, frame_to_msf, msf_to_frame,
};
