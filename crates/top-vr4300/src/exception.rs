// SPDX-License-Identifier: MPL-2.0
//! Exception causes and vector selection (`official` \[1] tables 6-2, 6-3
//! and 6-4).

/// Exception cause. The discriminant is the `Cause.ExcCode` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Exception {
    Interrupt = 0,
    TlbModification = 1,
    /// Translation miss or invalid entry on a load or an instruction fetch.
    TlbLoad = 2,
    /// Translation miss or invalid entry on a store.
    TlbStore = 3,
    /// Address error on a load or an instruction fetch.
    AddressLoad = 4,
    AddressStore = 5,
    BusInstruction = 6,
    BusData = 7,
    Syscall = 8,
    Breakpoint = 9,
    ReservedInstruction = 10,
    CoprocessorUnusable = 11,
    Overflow = 12,
    Trap = 13,
    FloatingPoint = 15,
    Watch = 23,
}

impl Exception {
    /// The `Cause.ExcCode` value.
    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }
}

/// Which vector an exception uses. A translation **miss** uses a refill
/// vector; an **invalid** entry and every other cause use the general one.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Vector {
    /// Translation miss while addressing is 32-bit.
    Refill32,
    /// Translation miss while addressing is 64-bit.
    Refill64,
    #[default]
    General,
}

impl Vector {
    /// Offset from the vector base.
    #[must_use]
    pub const fn offset(self) -> u64 {
        match self {
            Self::Refill32 => 0x000,
            Self::Refill64 => 0x080,
            Self::General => 0x180,
        }
    }
}
