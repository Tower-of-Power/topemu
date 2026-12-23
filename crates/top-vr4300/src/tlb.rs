// SPDX-License-Identifier: MPL-2.0
//! Translation look-aside buffer structures (`official-recalled` \[1] ch. 5).
//!
//! Each entry maps a pair of pages (even and odd) of one size. An entry
//! matches an address when the region bits and the virtual page number agree
//! outside the bits its page mask covers, and the entry is global or its
//! address-space identifier is the current one. The page of the pair is
//! chosen by the address bit just above the page offset.
//!
//! A lookup fails in three ways: no entry matches (a miss, which uses the
//! refill vector), the chosen page is not valid, or a store reaches a page
//! whose dirty bit is clear (modification). When more than one entry
//! matches, the hardware sets `Status.TS`; this lookup takes the first and
//! leaves that case to ticket CPU-14.
//!
//! Which segments are mapped at all, and the address-space checks of the
//! three operating modes, are ticket CPU-13.

use top_state::pod_struct;

use crate::Exception;

/// Bits of `EntryHi` compared in a lookup before the page mask is applied:
/// the region and the virtual page number of the pair.
const VPN2_MASK: u64 = 0xc000_00ff_ffff_e000;
/// The address-space identifier in `EntryHi`.
const ASID_MASK: u64 = 0xff;
/// The valid bit of `EntryLo`.
const LO_VALID: u64 = 1 << 1;
/// The dirty bit of `EntryLo`: clear means the page is write-protected.
const LO_DIRTY: u64 = 1 << 2;
/// Position of the page frame number in `EntryLo`, in units of 4 KiB.
const LO_FRAME_SHIFT: u32 = 6;

/// Why a lookup failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TlbFault {
    pub exception: Exception,
    /// No entry matched: the exception uses the refill vector unless it is
    /// taken at exception level.
    pub miss: bool,
}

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

    /// Whether the entry matches `address` under address-space identifier
    /// `asid` (only its low eight bits are read).
    #[must_use]
    pub fn matches(self, address: u64, asid: u64) -> bool {
        let compared = VPN2_MASK & !u64::from(self.page_mask);
        (self.entry_hi ^ address) & compared == 0
            && (self.global || (self.entry_hi ^ asid) & ASID_MASK == 0)
    }

    /// The `EntryLo` value of the page of the pair that holds `address`.
    #[must_use]
    pub fn page(self, address: u64) -> u64 {
        if address & self.page_bytes() == 0 {
            self.entry_lo0
        } else {
            self.entry_lo1
        }
    }
}

impl Tlb {
    /// `TLBP`: the index of the first entry that matches the page number and
    /// identifier in `entry_hi`.
    #[must_use]
    pub fn probe(&self, entry_hi: u64) -> Option<u32> {
        self.entries
            .iter()
            .position(|entry| entry.matches(entry_hi, entry_hi))
            .map(|index| index as u32)
    }

    /// Translates a mapped virtual address to a physical address.
    ///
    /// # Errors
    ///
    /// `TlbLoad` or `TlbStore` on a miss or an invalid page, and
    /// `TlbModification` on a store to a page whose dirty bit is clear.
    pub fn translate(&self, address: u64, asid: u64, store: bool) -> Result<u32, TlbFault> {
        let refill = if store {
            Exception::TlbStore
        } else {
            Exception::TlbLoad
        };
        let Some(entry) = self
            .entries
            .iter()
            .find(|entry| entry.matches(address, asid))
        else {
            return Err(TlbFault {
                exception: refill,
                miss: true,
            });
        };
        let page = entry.page(address);
        if page & LO_VALID == 0 {
            return Err(TlbFault {
                exception: refill,
                miss: false,
            });
        }
        if store && page & LO_DIRTY == 0 {
            return Err(TlbFault {
                exception: Exception::TlbModification,
                miss: false,
            });
        }
        let offset_mask = entry.page_bytes() - 1;
        let frame = (page >> LO_FRAME_SHIFT) << 12;
        Ok(((frame & !offset_mask) | (address & offset_mask)) as u32)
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
