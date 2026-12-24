// SPDX-License-Identifier: MPL-2.0
//! Translation look-aside buffer structures (`official` \[1] ch. 5).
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
//! leaves `TS` alone.
//!
//! The `segment` module tells which addresses are mapped.

use top_state::pod_struct;

use crate::{Cp0, Exception};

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

/// The bits of `EntryLo` that an entry stores, without the global bit.
const LO_STORED: u64 = 0x03ff_fffe;
/// The higher bit of each bit pair of a page mask. An entry keeps only these
/// and widens each to its pair (`hardware-verified` \[3], test `PageMask
/// after TLBWI/TLBR`).
const MASK_PAIRS: u32 = 0x0155_4000;
/// Position and value of the cache attribute that means "uncached".
const LO_CACHE_SHIFT: u32 = 3;
const LO_UNCACHED: u64 = 2;

/// Result of a lookup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Translation {
    pub physical: u32,
    pub cached: bool,
}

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
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TlbEntry {
    pub page_mask: u32,
    pub entry_hi: u64,
    pub entry_lo0: u64,
    pub entry_lo1: u64,
    pub global: bool,
}

impl Default for TlbEntry {
    fn default() -> Self {
        Self::blank()
    }
}

impl TlbEntry {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            page_mask: 0,
            entry_hi: 0,
            entry_lo0: 0,
            entry_lo1: 0,
            global: false,
        }
    }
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
    /// `TLBWI` and `TLBWR`: stores the four CP0 registers in an entry. The
    /// page mask is normalised, the page number loses the bits under the
    /// mask, and the global bit is the AND of the two that were written
    /// (`hardware-verified` \[3], test `EntryLo0/1/Hi after TLBWI/TLBR`).
    /// An index above 31 selects no entry; the write is dropped, which is not
    /// asserted as hardware behaviour.
    pub fn write_entry(&mut self, index: u32, cp0: &Cp0) {
        let pairs = cp0.page_mask & MASK_PAIRS;
        let page_mask = pairs | (pairs >> 1);
        if let Some(entry) = self.entries.get_mut(index as usize) {
            *entry = TlbEntry {
                page_mask,
                entry_hi: cp0.entry_hi & !u64::from(page_mask),
                entry_lo0: cp0.entry_lo0 & LO_STORED,
                entry_lo1: cp0.entry_lo1 & LO_STORED,
                global: cp0.entry_lo0 & cp0.entry_lo1 & 1 != 0,
            };
        }
    }

    /// `TLBR`: loads the four CP0 registers from an entry. An index above 31
    /// leaves them unchanged, with the same reservation as
    /// [`Tlb::write_entry`].
    pub fn read_entry(&self, index: u32, cp0: &mut Cp0) {
        if let Some(entry) = self.entries.get(index as usize) {
            let global = u64::from(entry.global);
            cp0.page_mask = entry.page_mask;
            cp0.entry_hi = entry.entry_hi;
            cp0.entry_lo0 = entry.entry_lo0 | global;
            cp0.entry_lo1 = entry.entry_lo1 | global;
        }
    }

    /// `TLBP`: the index of the first entry that matches the page number and
    /// identifier in `entry_hi`.
    #[must_use]
    pub fn find(&self, entry_hi: u64) -> Option<u32> {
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
    pub fn translate(&self, address: u64, asid: u64, store: bool) -> Result<Translation, TlbFault> {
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
        Ok(Translation {
            physical: ((frame & !offset_mask) | (address & offset_mask)) as u32,
            cached: (page >> LO_CACHE_SHIFT) & 7 != LO_UNCACHED,
        })
    }
}

/// The 32-entry buffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Tlb {
    pub entries: [TlbEntry; TLB_ENTRIES],
}

impl Default for Tlb {
    fn default() -> Self {
        Self::blank()
    }
}

impl Tlb {
    /// The value before anything has happened.
    pub(crate) const fn blank() -> Self {
        Self {
            entries: [TlbEntry::blank(); TLB_ENTRIES],
        }
    }
}

pod_struct!(TlbEntry {
    1 => page_mask: u32, 2 => entry_hi: u64, 3 => entry_lo0: u64, 4 => entry_lo1: u64,
    5 => global: bool,
});
pod_struct!(Tlb { 1 => entries: [TlbEntry; TLB_ENTRIES] });
