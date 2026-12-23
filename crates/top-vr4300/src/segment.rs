// SPDX-License-Identifier: MPL-2.0
//! Operating modes and the 32-bit address segments (`official-recalled` \[1]
//! ch. 5).
//!
//! The mode comes from `Status`: kernel when `EXL` or `ERL` is set or `KSU`
//! is 0, supervisor when `KSU` is 1, user when it is 2. `KSU` value 3 is
//! reserved; it is read as kernel here, which is not asserted as hardware
//! behaviour.
//!
//! With 32-bit addressing an address is the sign extension of its low word,
//! and the top three bits of that word select one of five segments: the
//! lower 2 GiB (mapped), two 512 MiB windows on the start of physical memory
//! (one cached, one not), and two mapped segments above them. User mode
//! reaches only the lower 2 GiB; supervisor mode also reaches the first of
//! the two upper mapped segments. An access outside raises an address error.
//!
//! The 64-bit segments (`UX`, `SX` and `KX` set) and the unmapped lower
//! segment under `ERL` are ticket CPU-13.

use crate::cp0::status;

/// Operating mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Kernel,
    Supervisor,
    User,
}

impl Mode {
    /// The mode selected by a `Status` value.
    #[must_use]
    pub const fn from_status(value: u32) -> Self {
        if value & (status::EXL | status::ERL) != 0 {
            return Self::Kernel;
        }
        match (value & status::KSU) >> status::KSU_SHIFT {
            1 => Self::Supervisor,
            2 => Self::User,
            _ => Self::Kernel,
        }
    }
}

/// How a 32-bit address reaches memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    /// Translated through the translation buffer.
    Mapped,
    /// A fixed window on physical memory.
    Direct { physical: u32, cached: bool },
}

/// The segment of a 32-bit address (only the low word is read).
#[must_use]
pub const fn segment(address: u64) -> Segment {
    let low = address as u32;
    match low >> 29 {
        4 => Segment::Direct {
            physical: low - 0x8000_0000,
            cached: true,
        },
        5 => Segment::Direct {
            physical: low - 0xa000_0000,
            cached: false,
        },
        _ => Segment::Mapped,
    }
}

/// Whether `mode` may access `address` with 32-bit addressing. The caller
/// raises the address-error exception when this returns `false`.
#[must_use]
pub const fn allowed(mode: Mode, address: u64) -> bool {
    let low = address as u32;
    if address != low as i32 as u64 {
        return false;
    }
    match mode {
        Mode::Kernel => true,
        Mode::Supervisor => low >> 31 == 0 || low >> 29 == 6,
        Mode::User => low >> 31 == 0,
    }
}
