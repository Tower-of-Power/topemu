// SPDX-License-Identifier: MPL-2.0
//! Unified cache and aliases (H §8).
//!
//! Each CPU owns its cache; DMA and the peer CPU do not snoop it. Access
//! spaces, CCR bits, LRU update rules and the two-way victim derivation are
//! specified below.
//!
//! #### Unified cache and aliases
//!
//! **Official · \[2] §§8.2–8.5, tables 8.1–8.4, figs. 8.4–8.14.** Each CPU owns 64 sets × four ways × 16 bytes. Cache address bits 28:10 are tag, 9:4 set, 3:0 byte. Access space uses bits 31:29. Cache hits compare valid tags. DMA and the peer CPU do not snoop either cache. A producer can write through while a cached consumer still reads old data.
//!
//! | Space | Access |
//! |---|---|
//! | 000 | With CCR.CE=1 a read hit takes one clock. On allocating miss replace by LRU and transfer four longwords. Starting from requested aligned longword A, offsets within the line are A+4,A+8,A+12,A modulo 16. Requested data becomes available last. Tag/valid can be written before transfer completes. With allocation disabled read only the requested operand. Write-through stores update a hit one clock after compare and never allocate on miss |
//! | 001 | Cache-through alias of external address. Read only demanded operand at CPU interface. Write goes out and compares tag, leaves line data unchanged. See U-0336 for the LRU effect |
//! | 010 | Associative purge by long store. Compare all ways, clear valid on match, two clocks, zero external store beats. Read value and LRU effect unresolved |
//! | 011 | Address array. Longword only. CCR[7:6] chooses way. Read returns tag[28:10], LRU[9:4], valid[2]. On write, **address** supplies tag, set and valid, **data** supplies LRU. Only zero is prescribed for software-written LRU |
//! | 100,101 | Undocumented decode, see U-0035 |
//! | 110 | Direct byte/word/long access in one clock. C0000000 + way×0x400 + set×16 + offset. With CE=0 whole 4 KiB usable as RAM (\[2] §8.4.8). With two-way enabled first 2 KiB usable as RAM |
//! | 111 | On-chip registers, uncached, per-device width rules |
//!
//! CCR byte FFFFFE92 resets 00. Bit 0 CE enables, 1 ID inhibits instruction replacement, 2 OD inhibits operand replacement (hits remain active), 3 TW restricts replacement to ways 2–3, 4 CP is a self-clearing full purge (one additional cycle, all valid and LRU cleared), 5 reserved. Disable cache to change configuration, purge before enabling. In TW all tags can still match, invalidate ways 0/1 before using as RAM. After full purge replacement order is 3,2,1,0. Each access updates only the three pairwise relations touching its way. An access rewrites LRU on a read hit, a write hit and a replacement after a miss (\[2] §8.4.5). A miss with replacement inhibited, a cache-through read and the TAS read do not touch it. A TAS read bypasses the tag check even in 000. With the cache enabled, a TAS write in 000 compares valid tags and updates the matching data array just like an ordinary write (\[2] §§8.4.2, 8.4.4 and figs. 8.5, 8.7, `official`). Combining that write-hit path with \[2] §8.4.5 gives the most-recent-way update (derived from official rules, prior discussion). \[1] §§6.29 and 6.31 describe the two MAC.L and MAC.W operand reads (`official`). \[2] §8 does not specify a MAC-specific cache path, so applying the ordinary read-hit and replacement LRU rules to each operand is a derivation from P and \[2] §§8.4.1, 8.4.5. A cache-through (001) write also compares tags (\[2] §8.4.3). Whether a match there counts as a write hit for LRU is U-0336 (`unknown`). Both models leave LRU unchanged.
//!
//! | Way | LRU after hit or allocation (bits 5..0, x retains old value) | Evict when (x ignored) |
//! |---|---|---|
//! | 0 | 000xxx | 111xxx |
//! | 1 | 1xx00x | 0xx11x |
//! | 2 | x1x1x0 | x0x0x1 |
//! | 3 | xx1x11 | xx0x00 |
//!
//! In two-way mode only ways 2 and 3 are replaced (\[2] §8.5.4). Bit 0 is the way-2 versus way-3 arrow in figure 8.8, so the derived victim is way 2 when that bit is 1 and way 3 when it is 0. That sentence is a derivation, not a quoted rule. Table 8.4 must not be applied unmodified: from the post-purge value 000000, the way-3 update then the way-2 update produce 011110, and table 8.4 selects way 1 for that pattern. Cache-through flags and explicit purge after DMA or peer writes give software coherence. The address-array direct-valid encoding is distinct from the low validity bit of any internal representation.
//!
//! Manual citations: \[1] P (SH-1/SH-2 Programming Manual), \[2] H (SH7604 Hardware
//! Manual), \[3] S (Sega MAR-32-R4); the numbered reference list is in the crate
//! root header (`crates/top-sh7604/src/lib.rs`). Board-specific bus behaviour
//! owned by the 32X system is in `crates/top-core/src/x32/mod.rs` and its
//! sibling module headers.

use top_bus::Size;
use top_state::{MemBlock, MemClass, MemId, pod_struct};
#[derive(Clone, Copy, Debug)]
pub struct CacheControl {
    pub ccr: u8,
    pub tags: [[u32; 64]; 4],
    pub lru: [u8; 64],
}
pod_struct!(CacheControl {
    1 => ccr: u8,
    2 => tags: [[u32; 64]; 4],
    3 => lru: [u8; 64],
});
impl CacheControl {
    pub const POWER: Self = Self {
        ccr: 0,
        tags: [[0; 64]; 4],
        lru: [0; 64],
    };
    pub fn configure(&mut self, value: u8) {
        if value & 0x10 != 0 {
            for way in &mut self.tags {
                for tag in way {
                    *tag &= !4;
                }
            }
            self.lru.fill(0);
        }
        self.ccr = value & 0xcf;
    }
    #[inline]
    pub(crate) fn set(addr: u32) -> usize {
        (addr as usize >> 4) & 63
    }
    #[inline]
    fn tag(addr: u32) -> u32 {
        addr & 0x1fff_fc00
    }
    #[must_use]
    pub fn lookup(&self, addr: u32) -> Option<usize> {
        self.tags
            .iter()
            .position(|tags| tags[Self::set(addr)] == Self::tag(addr) | 4)
    }
    #[inline]
    pub fn touch(&mut self, addr: u32, way: usize) {
        let lru = &mut self.lru[Self::set(addr)];
        let (clear, set) = [(0x38, 0), (0x06, 0x20), (0x01, 0x14), (0, 0x0b)][way & 3];
        *lru = (*lru & !clear) | set;
    }
    /// Unprescribed software-written LRU can describe a cyclic relation.
    /// SPEC-QUESTION: H table 8.4 has no victim for such a relation.
    pub fn allocate(&mut self, addr: u32) -> Option<usize> {
        let set = Self::set(addr);
        let lru = self.lru[set];
        let way = if self.ccr & 8 != 0 {
            if lru & 1 == 0 { 3 } else { 2 }
        } else {
            [(0x38, 0x38), (0x26, 0x06), (0x15, 0x01), (0x0b, 0)]
                .iter()
                .position(|&(mask, value)| lru & mask == value)?
        };
        self.tags[way][set] = Self::tag(addr) | 4;
        self.touch(addr, way);
        Some(way)
    }
    pub fn purge(&mut self, addr: u32, reset_lru: bool) {
        let set = Self::set(addr);
        for way in &mut self.tags {
            if way[set] == Self::tag(addr) | 4 {
                way[set] &= !4;
                if reset_lru {
                    self.lru[set] = 0;
                }
            }
        }
    }
    #[must_use]
    pub fn address_array(&self, addr: u32) -> u32 {
        let set = Self::set(addr);
        self.tags[usize::from(self.ccr >> 6)][set] | (u32::from(self.lru[set]) << 4)
    }
    pub fn set_address_array(&mut self, addr: u32, data: u32) {
        let set = Self::set(addr);
        self.tags[usize::from(self.ccr >> 6)][set] = Self::tag(addr) | (addr & 4);
        self.lru[set] = ((data >> 4) & 63) as u8;
    }
}
/// Set-major view for instruction fetch. The serialized controller remains
/// way-major. `recent` is valid only while the last touch still owns the LRU.
#[derive(Clone, Copy)]
pub(crate) struct FetchSet {
    tags: [u32; 4],
    recent: u32,
}
impl FetchSet {
    pub const EMPTY: Self = Self {
        tags: [0; 4],
        recent: 0,
    };
    pub fn sync(&mut self, ctrl: &CacheControl, set: usize) {
        self.tags = core::array::from_fn(|way| ctrl.tags[way][set]);
        self.forget_touch();
    }
    pub fn forget_touch(&mut self) {
        self.recent = 0;
    }
    #[inline]
    pub fn recent_way(&self, addr: u32) -> Option<usize> {
        (self.recent & !3 == CacheControl::tag(addr) | 4).then_some((self.recent & 3) as usize)
    }
    pub fn touch(&mut self, ctrl: &mut CacheControl, addr: u32) -> Option<usize> {
        let tag = CacheControl::tag(addr) | 4;
        let way = self.tags.iter().position(|&entry| entry == tag)?;
        ctrl.touch(addr, way);
        self.recent = tag | u32::from(way.to_le_bytes()[0]);
        Some(way)
    }
}
#[must_use]
pub const fn fill_address(addr: u32, beat: u8) -> u32 {
    (addr & !15) | ((addr.wrapping_add(4 * (beat as u32 + 1))) & 0x0c)
}
pub(crate) const RAM_LEN: usize = 64 * 4 * 16;
pub(crate) const RAM_MASK: usize = RAM_LEN - 1;
const _: () = assert!(RAM_LEN.is_power_of_two());

pub(crate) fn ram(path: [u8; 4]) -> MemBlock {
    MemBlock::new(MemId { path, key: 1 }, MemClass::Volatile, RAM_LEN)
}
#[inline]
pub(crate) fn index(way: usize, addr: u32) -> usize {
    ((way & 3) << 10) | (addr as usize & 1023)
}
#[inline]
pub(crate) fn get(data: &MemBlock, index: usize, size: Size) -> u32 {
    let bytes = data.bytes();
    let index = index & RAM_MASK;
    // An aligned access never wraps: read it as one big-endian value.
    if let Some(&[a, b, c, d]) = bytes.get(index..index + 4) {
        return match size {
            Size::Byte => u32::from(a),
            Size::Word => u32::from(u16::from_be_bytes([a, b])),
            Size::Long => u32::from_be_bytes([a, b, c, d]),
        };
    }
    let mut v = 0;
    for offset in 0..size as usize {
        v = (v << 8) | u32::from(bytes[(index + offset) & RAM_MASK]);
    }
    v
}
pub(crate) fn fetch_pair(data: &MemBlock, index: usize) -> u32 {
    u32::from_be_bytes(
        data.bytes()[index..][..4]
            .try_into()
            .expect("cache longword"),
    )
}
/// What each line of the array was last decoded as: derived, never saved.
///
/// The decoded copy of a line follows its bytes alone, unless a mask covers
/// the fetch path. The decoded words then also follow the address the line is
/// fetched at, and one line of bytes can serve two addresses in turn. Each
/// entry names the address bits its line was decoded for, so the comparison
/// before a reuse covers every way a tag can change.
pub(crate) struct CodeLines {
    lines: [u32; 256],
    /// The address bits that take part: none without a mask.
    bits: u32,
}
impl CodeLines {
    /// No line address has these bits, and neither has an unmasked entry.
    const STALE: u32 = u32::MAX;
    /// An array of zeros, decoded as zeros.
    pub const ZEROED: Self = Self {
        lines: [0; 256],
        bits: 0,
    };
    /// Forget every line. From here on they depend on the address if `masked`.
    pub fn connect(&mut self, masked: bool) {
        self.bits = if masked { !15 } else { 0 };
        self.forget_all();
    }
    pub fn forget_all(&mut self) {
        self.lines.fill(Self::STALE);
    }
    /// Record that the line at `index` is decoded for `addr`. Returns whether
    /// the caller has to decode it for that to be true.
    #[inline]
    pub fn claim(&mut self, index: usize, addr: u32) -> bool {
        let wanted = addr & self.bits;
        let line = &mut self.lines[(index & RAM_MASK) / 16];
        let stale = *line != wanted;
        if stale {
            *line = wanted;
        }
        stale
    }
}
pub(crate) fn put(code: &mut CodeLines, data: &mut MemBlock, index: usize, size: Size, value: u32) {
    let bytes = value.to_be_bytes();
    // Every caller passes a masked index of an aligned access: it is in range.
    let _ = data.write(index, &bytes[4 - size as usize..]);
    code.lines[(index & RAM_MASK) / 16] = CodeLines::STALE;
}

/// The line of `addr` in `way`, filled from memory.
pub(crate) fn put_line(
    code: &mut CodeLines,
    data: &mut MemBlock,
    way: usize,
    addr: u32,
    line: &[u8; 16],
) {
    let base = index(way, addr & !15);
    let _ = data.write(base, line);
    code.lines[base / 16] = CodeLines::STALE;
}

// Play follows the pinned interpreter's address-array representation. Keep
// the shared physical tags in Tower's format (valid at bit 2).
impl CacheControl {
    pub(crate) fn play_configure(&mut self, value: u8) {
        self.ccr = value & 0xcf;
        let ways = if value & 16 != 0 {
            4
        } else if value & 8 != 0 {
            2
        } else {
            return;
        };
        for way in &mut self.tags[..ways] {
            for tag in way {
                *tag &= !4;
            }
        }
        self.lru.fill(0);
    }

    #[inline]
    pub(crate) fn play_hit(&mut self, addr: u32) -> Option<usize> {
        let set = Self::set(addr);
        let tag = Self::tag(addr) | 4;
        let way = self.tags.iter().rposition(|tags| tags[set] == tag)?;
        self.touch(addr, way);
        Some(way)
    }

    pub(crate) fn play_victim(&self, addr: u32) -> usize {
        let lru = self.lru[Self::set(addr)];
        let way = [(0x38, 0x38), (0x26, 0x06), (0x15, 0x01)]
            .iter()
            .position(|&(mask, value)| lru & mask == value)
            .unwrap_or(3);
        if self.ccr & 8 != 0 { way | 2 } else { way }
    }

    /// The way that a missing read replaces, unless CCR inhibits it.
    /// `pc` tells an instruction fetch from an operand.
    #[inline]
    pub(crate) fn play_replaces(&self, addr: u32, pc: u32) -> Option<usize> {
        let inhibit = if addr == pc { 2 } else { 4 };
        (self.ccr & inhibit == 0).then(|| self.play_victim(addr))
    }

    pub(crate) fn play_fill(&mut self, addr: u32, way: usize) {
        self.tags[way][Self::set(addr)] = Self::tag(addr) | 4;
        self.touch(addr, way);
    }

    pub(crate) fn play_array(&mut self, addr: u32, write: Option<u32>) -> u32 {
        let set = Self::set(addr);
        let tag = &mut self.tags[usize::from(self.ccr >> 6)][set];
        if let Some(value) = write {
            *tag = Self::tag(addr) | (addr & 4);
            self.lru[set] = ((value >> 6) & 63).to_le_bytes()[0];
        }
        let status = if *tag & 4 == 0 { 1 << 19 } else { 2 };
        Self::tag(*tag >> 10) | (u32::from(self.lru[set]) << 4) | status
    }
}
