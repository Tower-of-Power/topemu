// SPDX-License-Identifier: MPL-2.0
//! Admitted debugger mutation of the Atari 2600 (`docs/debug-mutation.md` §4.4).
//!
//! Two kinds of change reach the machine between runs: bytes of the 128-byte RIOT RAM and
//! of the cartridge RAM, and 6507 registers between two instructions. Each call validates
//! the whole batch first and applies it second, so a refusal changes nothing. A changing
//! call bumps the debug epoch once. Nothing here is a bus access: no cycle, strobe or
//! cartridge hotspot is produced.
//!
//! The 6507 has no prefetch queue, so a RAM byte that an instruction is about to fetch
//! needs no patch: the fetch reads storage when its cycle strobes. The TIA and RIOT
//! registers, the cartridge ROM and every hotspot are refused. They are ports, and a poke
//! would invent a bus effect.

use alloc::vec::Vec;
pub use top_6502::{DebugPokeError, DebugRegister};

/// A writable physical storage view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600Memory {
    /// The 128 bytes of RIOT RAM, logical `$0080..=$00FF`.
    Ram,
    /// The cartridge's RAM, in bank order. Absent on a cartridge without RAM.
    CartRam,
}

/// The number of bytes of RIOT RAM.
pub const RAM_LEN: usize = 0x80;

/// One submitted byte range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600MemoryWrite {
    pub space: A2600Memory,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// One changed range of an admitted batch, with the stored before and after images.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct A2600MemoryChange {
    pub space: A2600Memory,
    pub offset: u64,
    pub before: Vec<u8>,
    pub after: Vec<u8>,
}

/// One changed register, after masking.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A2600RegisterChange {
    pub register: DebugRegister,
    pub before: u16,
    pub after: u16,
}

/// Why a mutation was refused. A refusal changes nothing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A2600MutationError {
    /// The machine stands at a provisional cut.
    Provisional,
    /// The target is outside the writable views, overlaps another write of the batch or
    /// does not fit its register.
    InvalidTarget,
    /// The 6507 is inside an instruction, an interrupt or reset sequence, or jammed.
    Unavailable,
}

impl From<DebugPokeError> for A2600MutationError {
    fn from(error: DebugPokeError) -> Self {
        match error {
            DebugPokeError::Unavailable => Self::Unavailable,
            DebugPokeError::InvalidTarget => Self::InvalidTarget,
        }
    }
}
