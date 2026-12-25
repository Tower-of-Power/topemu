// SPDX-License-Identifier: MPL-2.0
//! Operating modes and the address segments (`official` \[1] ch. 5 and 6;
//! the borders are `hardware-verified` \[3], `privilege/mod.rs` and
//! `tlb64/exceptions.rs`).
//!
//! The mode comes from `Status`: kernel when `EXL` or `ERL` is set or `KSU`
//! is 0, supervisor when `KSU` is 1, user when it is 2. `KSU` value 3 is
//! reserved; it is read as kernel here, which is not asserted as hardware
//! behaviour.
//!
//! Each mode has a bit that selects 64-bit addressing. Without it an address
//! must be the sign extension of its low word. The top three bits of that
//! word select one of five segments: the lower 2 GiB (mapped), two 512 MiB
//! windows on the start of physical memory (one cached, one not), and two
//! mapped segments above them.
//!
//! With 64-bit addressing the top two bits select a region:
//!
//! - 0, 1 and 3: mapped, 2^40 bytes. The last of them ends 2^31 bytes
//!   earlier.
//! - 2: eight windows on all 2^32 bytes of physical memory. Bits 61..59
//!   select the window; number 2 is not cached.
//! - The upper 2 GiB of all addresses are the upper four 32-bit segments.
//!
//! User mode reaches region 0. Supervisor mode also reaches region 1 and,
//! with both address sizes, the first of the two upper mapped segments.
//! Every other access is an address error.
//!
//! While `Status.ERL` is set, the lower 2 GiB are a window on physical
//! memory that is neither mapped nor cached (`official` \[1] ch. 5).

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

    /// Whether a `Status` value gives this mode 64-bit addressing.
    #[must_use]
    pub const fn is_wide(self, value: u32) -> bool {
        let bit = match self {
            Self::Kernel => status::KX,
            Self::Supervisor => status::SX,
            Self::User => status::UX,
        };
        value & bit != 0
    }
}

/// Cache use of a window on physical memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cache {
    Used,
    NotUsed,
    /// Selected by `Config.K0`.
    Configured,
}

/// How an address reaches memory.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Segment {
    /// Translated through the translation buffer.
    Mapped,
    /// A fixed window on physical memory.
    Direct { physical: u32, cache: Cache },
}

/// Bytes of a 64-bit mapped region.
const REGION: u64 = 1 << 40;
/// Bytes at the end of the last region that no segment covers.
const REGION_END: u64 = 1 << 31;
/// Bits 58..32, zero in the windows on physical memory.
const WINDOW_ZERO: u64 = 0x07ff_ffff_0000_0000;

/// The segment that holds `address` under a `Status` value, or `None` when
/// the access is an address error.
#[must_use]
pub const fn segment(value: u32, address: u64) -> Option<Segment> {
    let mode = Mode::from_status(value);
    let low = address as u32;
    if address == low as i32 as u64 && (low >> 31 != 0 || !mode.is_wide(value)) {
        return compatible(mode, value, low);
    }
    if !mode.is_wide(value) {
        return None;
    }
    let offset = address & 0x3fff_ffff_ffff_ffff;
    let reachable = match (address >> 62, mode) {
        (0, Mode::Kernel) if value & status::ERL != 0 && address < REGION_END => {
            return Some(Segment::Direct {
                physical: low,
                cache: Cache::NotUsed,
            });
        }
        (0, _) | (1, Mode::Kernel | Mode::Supervisor) => offset < REGION,
        (2, Mode::Kernel) if address & WINDOW_ZERO == 0 => {
            let cache = if (address >> 59) & 7 == 2 {
                Cache::NotUsed
            } else {
                Cache::Used
            };
            return Some(Segment::Direct {
                physical: low,
                cache,
            });
        }
        (3, Mode::Kernel) => offset < REGION - REGION_END,
        _ => false,
    };
    if reachable {
        Some(Segment::Mapped)
    } else {
        None
    }
}

/// The five segments of the 32-bit addresses.
const fn compatible(mode: Mode, value: u32, low: u32) -> Option<Segment> {
    let (physical, cache) = match (low >> 29, mode) {
        (0..=3, Mode::Kernel) if value & status::ERL != 0 => (low, Cache::NotUsed),
        (0..=3, _) | (6, Mode::Kernel | Mode::Supervisor) | (7, Mode::Kernel) => {
            return Some(Segment::Mapped);
        }
        (4, Mode::Kernel) => (low - 0x8000_0000, Cache::Configured),
        (5, Mode::Kernel) => (low - 0xa000_0000, Cache::NotUsed),
        _ => return None,
    };
    Some(Segment::Direct { physical, cache })
}
