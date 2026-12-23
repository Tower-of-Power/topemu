// SPDX-License-Identifier: MPL-2.0
//! Admitted debugger mutation primitives for the Atari Lynx (`#429`,
//! `docs/debug-mutation.md` §§2–4).
//!
//! Two kinds of change reach the machine between runs: physical storage bytes
//! (64 KiB DRAM, Bank-1 NVRAM / `LNX2` persistent RAM, and Microwire `93Cxx`
//! serial EEPROM) through the `MemBlock` write barrier, and 65SC02 registers
//! (`PC`, `A`, `X`, `Y`, `S`, `P`) between instructions. Every call validates
//! the entire batch before mutating anything so a refusal leaves live state
//! untouched, drops no-op components without bumping `debug_epoch`, and bumps
//! `debug_epoch` exactly once per changing batch.
//!
//! Nothing here synthesizes a bus cycle, shifts the `74HC164`/`74HC4040`
//! cartridge counters, pops `SERDAT`, latches Suzy `UNSAFE`, or fabricates
//! durable disk writes.

use alloc::vec::Vec;
pub use top_6502::{DebugPokeError, DebugRegister};

/// A writable physical storage view on the Atari Lynx.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxMemorySpace {
    /// Physical 64 KiB DRAM (`$0000..=$FFFF`), bypassing `MAPCTL` overlays.
    Dram,
    /// Cartridge Bank-1 NVRAM / `LNX2` persistent RAM in save-file bank order.
    CartNvram,
    /// Serial Microwire `93C46`–`93C86` EEPROM array, when fitted.
    Eeprom,
}

/// One submitted physical byte range in an atomic mutation batch.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMemoryWrite {
    pub space: LynxMemorySpace,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch with exact before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LynxMemoryChange {
    pub space: LynxMemorySpace,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed 65SC02 register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LynxRegisterChange {
    pub register: DebugRegister,
    pub before: u16,
    pub after: u16,
}

/// Why a Lynx core mutation was refused. A refusal leaves machine state untouched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LynxMutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// Out-of-range target, overlapping batch ranges, or out-of-range register value.
    InvalidTarget,
    /// Storage is absent (unfitted NVRAM/EEPROM) or the 65SC02 is not between instructions.
    Unavailable,
}

impl From<DebugPokeError> for LynxMutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}
