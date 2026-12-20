// SPDX-License-Identifier: MPL-2.0
//! 3DO Interactive Multiplayer (`tdo`) — board composition.
//!
//! Placeholder for M-3DO (epic #422). Research cuts place subsystem hardware
//! specifications into the submodules below.

pub mod board;
pub mod bus;
pub mod config;
pub mod drive;
pub mod machine;
mod nvram;
pub mod pbus;
mod pbus_chain;
pub mod state;
pub mod xbus;

#[cfg(test)]
mod tests;

pub use bus::{
    DRAM_KEY, DRAM_LEN, NVRAM_KEY, NVRAM_LEN, TdoBoardState, UNCLAIMED_WORD, VRAM_KEY, VRAM_LEN,
};
pub use config::{
    DEFAULT_SEED, KANJI_TRIMMED_LEN, ROM_LEN, TdoAsic, TdoBootError, TdoClockMultiplier, TdoConfig,
    TdoFirmware, TdoFirmwareClass, TdoProfile,
};
pub use machine::{PBUS_MASTER_ID, Tdo, TdoMachine};
pub use nvram::{TdoFrameDisposition, TdoNvramProfiles};
pub use pbus_chain::{PBUS_CHUNK, PBUS_SLOTS, PBUS_VERSION, TdoPbusState};
pub use state::{
    ARM_CHUNK, ARM_VERSION, BOARD_CHUNK, BOARD_VERSION, TdoFileTools, TdoParameters, TdoScalars,
};
pub use xbus::{
    DRIVE_CHUNK, DRIVE_VERSION, EmptyDrive, EmptyDriveState, XBUS_CHUNK, XBUS_VERSION, XbusFabric,
    XbusFabricState, XbusFault,
};
