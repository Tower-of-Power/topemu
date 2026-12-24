// SPDX-License-Identifier: MPL-2.0
//! Address translation structures of the `PowerPC` 603 (\[2] ch. 7, \[1]
//! ch. 5).
//!
//! Translation order for an access with translation enabled:
//!
//! 1. The four block address translation (BAT) pairs of the access kind.
//!    A matching valid block wins over the segment path.
//! 2. The segment register chosen by the top four address bits gives a
//!    24-bit virtual segment ID and the protection keys.
//! 3. The instruction or data TLB (32 sets of two ways, indexed by address
//!    bits 15-19) gives the page table entry. On a miss the 603 raises an
//!    exception and software searches the hashed page table (crate header,
//!    note 1).
//!
//! ```text
//! BAT upper   BEPI bits 0-14 | BL bits 19-29 | Vs bit 30 | Vp bit 31
//! BAT lower   BRPN bits 0-14 | WIMG bits 25-28 | PP bits 30-31
//! segment     T bit 0 | Ks bit 1 | Kp bit 2 | N bit 3 | VSID bits 8-31
//! PTE word 0  V bit 0 | VSID bits 1-24 | H bit 25 | API bits 26-31
//! PTE word 1  RPN bits 0-19 | R bit 23 | C bit 24 | WIMG bits 25-28 | PP bits 30-31
//! SDR1        HTABORG bits 0-15 | HTABMASK bits 23-31
//! ```
//!
//! The `WIMG` bits matter to this core in two places: an instruction fetch
//! from guarded memory raises ISI \[1] p. 5-15, and `dcbz` to write-through
//! or uncached memory raises an alignment exception \[1] p. 5-16. Data
//! accesses to a segment with `T` set use another bus protocol, which the
//! 603 has and this core does not \[3] p. C-16 to C-19.

use top_state::Pod;

/// Segment register: direct-store segment.
pub const SR_T: u32 = 0x8000_0000;
/// Segment register: supervisor protection key.
pub const SR_KS: u32 = 0x4000_0000;
/// Segment register: user protection key.
pub const SR_KP: u32 = 0x2000_0000;
/// Segment register: no-execute.
pub const SR_N: u32 = 0x1000_0000;
/// Segment register: virtual segment ID.
pub const SR_VSID: u32 = 0x00FF_FFFF;

/// Page table entry word 1: physical page number.
pub const PTE_RPN: u32 = 0xFFFF_F000;
/// Page table entry word 1: referenced.
pub const PTE_R: u32 = 0x0000_0100;
/// Page table entry word 1: changed.
pub const PTE_C: u32 = 0x0000_0080;
/// Page table entry word 1 and BAT lower: write-through.
pub const PTE_W: u32 = 0x0000_0040;
/// Page table entry word 1 and BAT lower: caching inhibited.
pub const PTE_I: u32 = 0x0000_0020;
/// Page table entry word 1 and BAT lower: guarded.
pub const PTE_G: u32 = 0x0000_0008;
/// The four storage attributes.
pub const PTE_WIMG: u32 = 0x0000_0078;
/// Page table entry word 1: page protection.
pub const PTE_PP: u32 = 0x0000_0003;
/// Page table entry word 0: valid.
pub const PTE_V: u32 = 0x8000_0000;

/// BAT upper: valid in supervisor state.
pub const BAT_VS: u32 = 0x0000_0002;
/// BAT upper: valid in user state.
pub const BAT_VP: u32 = 0x0000_0001;

/// Number of sets in each TLB.
pub const TLB_SETS: usize = 32;

/// What a translation allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    None,
    ReadOnly,
    ReadWrite,
}

impl Permission {
    /// True when the access is allowed.
    #[must_use]
    pub const fn allows(self, write: bool) -> bool {
        match self {
            Self::None => false,
            Self::ReadOnly => !write,
            Self::ReadWrite => true,
        }
    }
}

/// A block translation hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BatHit {
    pub physical: u32,
    pub permission: Permission,
    /// `WIMG`, at the places of `PTE_W` to `PTE_G`.
    pub attributes: u32,
}

/// Search four BAT pairs (`[upper, lower]`) for `ea` \[2] ch. 7.
#[must_use]
pub fn bat_lookup(bats: &[[u32; 2]; 4], ea: u32, supervisor: bool) -> Option<BatHit> {
    let valid = if supervisor { BAT_VS } else { BAT_VP };
    for &[upper, lower] in bats {
        if upper & valid == 0 {
            continue;
        }
        // BL is an 11-bit mask of the address bits 4-14 that belong to the
        // offset inside the block.
        let length = (upper & 0x0000_1FFC) << 15;
        let compare = 0xFFFE_0000 & !length;
        if (ea ^ upper) & compare != 0 {
            continue;
        }
        let offset = ea & (length | 0x0001_FFFF);
        let physical = (lower & compare) | offset;
        let permission = match lower & 3 {
            0 => Permission::None,
            2 => Permission::ReadWrite,
            _ => Permission::ReadOnly,
        };
        return Some(BatHit {
            physical,
            permission,
            attributes: lower & PTE_WIMG,
        });
    }
    None
}

/// Page protection from the segment key and the PP bits \[2] ch. 7.
#[must_use]
pub const fn page_permission(key: bool, pp: u32) -> Permission {
    match (key, pp & 3) {
        (false, 0..=2) | (true, 2) => Permission::ReadWrite,
        (true, 0) => Permission::None,
        _ => Permission::ReadOnly,
    }
}

/// The 19-bit primary hash of a virtual page \[2] ch. 7.
#[must_use]
pub const fn primary_hash(vsid: u32, ea: u32) -> u32 {
    (vsid & 0x0007_FFFF) ^ ((ea >> 12) & 0xFFFF)
}

/// Physical address of the page table entry group for a 19-bit hash, as
/// the processor writes it to `HASH1` or `HASH2` \[2] ch. 7.
#[must_use]
pub const fn pteg_address(sdr1: u32, hash: u32) -> u32 {
    let origin = sdr1 & 0xFFFF_0000;
    let mask = sdr1 & 0x0000_01FF;
    origin | (((hash >> 10) & mask) << 16) | ((hash & 0x3FF) << 6)
}

/// First word of the page table entry that would translate the page, as
/// the processor writes it to `DCMP` or `ICMP` (valid, primary hash).
#[must_use]
pub const fn compare_word(vsid: u32, ea: u32) -> u32 {
    PTE_V | ((vsid & SR_VSID) << 7) | ((ea >> 22) & 0x3F)
}

/// One TLB entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub struct TlbEntry {
    #[id(1)]
    pub valid: bool,
    /// Virtual segment ID of the page.
    #[id(2)]
    pub vsid: u32,
    /// Effective page address (bits 4-19 of the address, in place).
    #[id(3)]
    pub page: u32,
    /// Second word of the page table entry (`RPA` at load time).
    #[id(4)]
    pub pte_low: u32,
}

/// One of the two TLBs: 32 sets of two ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Tlb {
    #[id(1)]
    pub entry: [[TlbEntry; 2]; TLB_SETS],
    /// Per set, the way the next miss replaces: the least recently used
    /// one \[1] p. 5-28. A load of an entry counts as a use (U-5003).
    #[id(2)]
    pub victim: [bool; TLB_SETS],
}

impl Tlb {
    /// An empty TLB.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entry: [[TlbEntry {
                valid: false,
                vsid: 0,
                page: 0,
                pte_low: 0,
            }; 2]; TLB_SETS],
            victim: [false; TLB_SETS],
        }
    }

    const fn set_of(ea: u32) -> usize {
        ((ea >> 12) as usize) & (TLB_SETS - 1)
    }

    const fn page_of(ea: u32) -> u32 {
        ea & 0x0FFF_F000
    }

    /// Find the entry for a virtual page and mark its way as used.
    pub fn lookup(&mut self, vsid: u32, ea: u32) -> Option<TlbEntry> {
        let set = Self::set_of(ea);
        let page = Self::page_of(ea);
        for (way, entry) in self.entry[set].into_iter().enumerate() {
            if entry.valid && entry.vsid == (vsid & SR_VSID) && entry.page == page {
                self.victim[set] = way == 0;
                return Some(entry);
            }
        }
        None
    }

    /// The way a miss on `ea` reports in `SRR1[WAY]`.
    #[must_use]
    pub const fn victim_way(&self, ea: u32) -> bool {
        self.victim[Self::set_of(ea)]
    }

    /// `tlbld` / `tlbli`: load the entry for `ea` into `way` from the
    /// compare register and `RPA` (crate header, note 3).
    pub fn load(&mut self, ea: u32, way: bool, compare: u32, rpa: u32) {
        let set = Self::set_of(ea);
        self.entry[set][usize::from(way)] = TlbEntry {
            valid: compare & PTE_V != 0,
            vsid: (compare >> 7) & SR_VSID,
            page: Self::page_of(ea),
            pte_low: rpa,
        };
        self.victim[set] = !way;
    }

    /// `tlbie`: invalidate both ways of the set that `ea` selects.
    pub fn invalidate(&mut self, ea: u32) {
        let set = Self::set_of(ea);
        self.entry[set][0].valid = false;
        self.entry[set][1].valid = false;
    }

    /// Invalidate everything (hard reset).
    pub fn clear(&mut self) {
        *self = Self::new();
    }
}

impl Default for Tlb {
    fn default() -> Self {
        Self::new()
    }
}
