// SPDX-License-Identifier: MPL-2.0
//! Translation look-aside buffer structures (`official-recalled` \[1] ch. 5).
//!
//! Each entry maps a pair of pages (even and odd) of one size. Lookup,
//! address-space checks and the miss, invalid and modification exceptions are
//! ticket CPU-13 and CPU-14.

use top_state::pod_struct;

/// Number of entries.
pub const TLB_ENTRIES: usize = 32;

/// One entry, holding the values the four CP0 registers had when it was
/// written. The global bit is the AND of the two `G` bits that were written.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TlbEntry {
    pub page_mask: u32,
    pub entry_hi: u64,
    pub entry_lo0: u64,
    pub entry_lo1: u64,
    pub global: bool,
}

impl TlbEntry {
    /// Size in bytes of each page of the pair: 4 KiB shifted by the mask.
    /// A mask that is not one of the seven legal values gives a result the
    /// manual calls undefined; this returns the plain arithmetic value.
    #[must_use]
    pub fn page_bytes(self) -> u64 {
        ((u64::from(self.page_mask) >> 13) + 1) << 12
    }
}

/// The 32-entry buffer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Tlb {
    pub entries: [TlbEntry; TLB_ENTRIES],
}

pod_struct!(TlbEntry {
    1 => page_mask: u32, 2 => entry_hi: u64, 3 => entry_lo0: u64, 4 => entry_lo1: u64,
    5 => global: bool,
});
pod_struct!(Tlb { 1 => entries: [TlbEntry; TLB_ENTRIES] });
