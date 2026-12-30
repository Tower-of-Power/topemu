// SPDX-License-Identifier: MPL-2.0
//! 256-byte 4-segment LRU instruction cache (4 segments × 8 subsegments × 4 words).
//!
//! Each segment caches 64 bytes (32 × 16-bit words = 512 bits = `0x200` bit
//! addresses), partitioned into 8 subsegments of 4 words (`0x40` bit addresses
//! each). Bit-address fields:
//! - Bits `31:9`: 23-bit Segment Start Address (`SSA`, `addr & 0xFFFF_FE00`)
//! - Bits `8:6`: 3-bit subsegment index (`0..8`)
//! - Bits `5:4`: 2-bit word offset within subsegment (`0..4`)
//! - Bits `3:0`: always `0` for word-aligned instruction fetches

use crate::bus::{AccessKind, Tms34010Bus};
use top_state::pod_struct;

/// Number of cache segments.
pub const SEGMENTS: usize = 4;
/// Number of 4-word subsegments per segment.
pub const SUBSEGMENTS: usize = 8;
/// Number of 16-bit words per subsegment.
pub const WORDS_PER_SUBSEG: usize = 4;
/// Total 16-bit words per segment (`8 * 4 = 32` words = 64 bytes).
pub const WORDS_PER_SEG: usize = SUBSEGMENTS * WORDS_PER_SUBSEG;

/// Bit mask selecting the 23-bit Segment Start Address (`SSA`).
pub const SSA_MASK: u32 = 0xFFFF_FE00;
/// Bit mask aligning a fetch address to the base of its 4-word subsegment.
pub const SUBSEG_MASK: u32 = 0xFFFF_FFC0;

/// Serialized state of the 256-byte TMS34010 instruction cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CacheState {
    /// Segment Start Addresses (bits `31:9`, low 9 bits always zero).
    pub ssa: [u32; SEGMENTS],
    /// Per-segment 8-bit present masks (bit `k` = subsegment `k` valid).
    pub present: [u8; SEGMENTS],
    /// 4-way LRU ordering: `lru[0]` is MRU, `lru[3]` is LRU.
    pub lru: [u8; SEGMENTS],
    /// Cached 16-bit instruction words (`4 * 32 = 128` words = 256 bytes).
    pub words: [[u16; WORDS_PER_SEG]; SEGMENTS],
}

pod_struct!(CacheState {
    1 => ssa: [u32; 4],
    2 => present: [u8; 4],
    3 => lru: [u8; 4],
    4 => words: [[u16; 32]; 4],
});

impl CacheState {
    /// Cold-start / flushed cache state.
    #[must_use]
    pub const fn reset() -> Self {
        Self {
            ssa: [0; SEGMENTS],
            present: [0; SEGMENTS],
            lru: [0, 1, 2, 3],
            words: [[0; WORDS_PER_SEG]; SEGMENTS],
        }
    }

    /// Invalidate all subsegment present bits without altering word storage.
    pub fn flush(&mut self) {
        self.present = [0; SEGMENTS];
        self.lru = [0, 1, 2, 3];
    }

    /// Validate structural invariants for savestate restoration.
    #[must_use]
    pub fn valid(&self) -> bool {
        let mut seen = 0u8;
        for &idx in &self.lru {
            if idx >= 4 {
                return false;
            }
            let bit = 1u8 << idx;
            if (seen & bit) != 0 {
                return false;
            }
            seen |= bit;
        }
        if seen != 0x0F {
            return false;
        }
        self.ssa.iter().all(|&a| (a & !SSA_MASK) == 0)
    }

    /// Promote segment `seg` to the MRU position (`lru[0]`).
    fn touch(&mut self, seg: u8) {
        if self.lru[0] == seg {
            return;
        }
        let mut pos = 1;
        while pos < SEGMENTS {
            if self.lru[pos] == seg {
                break;
            }
            pos += 1;
        }
        while pos > 0 {
            self.lru[pos] = self.lru[pos - 1];
            pos -= 1;
        }
        self.lru[0] = seg;
    }

    /// Fetch one 16-bit instruction word at word-aligned bit address `pc`.
    ///
    /// Returns `(word, machine_states, cache_hit)`.
    ///
    /// - When `disabled` (`CONTROL.CD == 1`), bypasses the cache and reads one
    ///   word directly from `bus` (`2 + wait_states` states).
    /// - On cache hit: returns the cached word in `1` machine state with zero
    ///   bus reads.
    /// - On cache miss (subsegment miss or segment miss): fills the 4-word
    ///   subsegment from `bus` (`sum(2 + wait_states)` over the 4 words),
    ///   evicting the LRU segment on segment miss.
    pub fn fetch_word(
        &mut self,
        bus: &mut impl Tms34010Bus,
        pc: u32,
        disabled: bool,
    ) -> (u16, u32, bool) {
        let aligned = pc & !0xF;
        if disabled {
            let w = bus.read_word(aligned, AccessKind::Fetch);
            let cycles = 2u32.saturating_add(bus.wait_states(aligned, AccessKind::Fetch));
            return (w, cycles, false);
        }

        let ssa = aligned & SSA_MASK;
        let subseg = ((aligned >> 6) & 7) as usize;
        let word_off = ((aligned >> 4) & 3) as usize;
        let sub_bit = 1u8 << subseg;

        // Search all 4 segments for matching SSA with at least one valid subsegment
        // (or any matching SSA). An empty segment (present == 0) cannot hit on
        // subsegment, so checking `present != 0 && ssa == target` avoids matching
        // stale power-on SSA = 0 before first fill.
        let mut matched: Option<usize> = None;
        for seg in 0..SEGMENTS {
            if self.present[seg] != 0 && self.ssa[seg] == ssa {
                matched = Some(seg);
                break;
            }
        }

        if let Some(seg) = matched {
            self.touch(seg as u8);
            if (self.present[seg] & sub_bit) != 0 {
                return (
                    self.words[seg][subseg * WORDS_PER_SUBSEG + word_off],
                    1,
                    true,
                );
            }
            // Segment hit, subsegment miss: fill 4-word subsegment.
            let cycles = self.fill_subsegment(bus, seg, aligned & SUBSEG_MASK, subseg);
            self.present[seg] |= sub_bit;
            return (
                self.words[seg][subseg * WORDS_PER_SUBSEG + word_off],
                cycles,
                false,
            );
        }

        // Segment miss: evict LRU segment (`lru[3]`).
        let victim = usize::from(self.lru[SEGMENTS - 1]);
        self.ssa[victim] = ssa;
        self.present[victim] = sub_bit;
        self.touch(victim as u8);
        let cycles = self.fill_subsegment(bus, victim, aligned & SUBSEG_MASK, subseg);
        (
            self.words[victim][subseg * WORDS_PER_SUBSEG + word_off],
            cycles,
            false,
        )
    }

    fn fill_subsegment(
        &mut self,
        bus: &mut impl Tms34010Bus,
        seg: usize,
        base_addr: u32,
        subseg: usize,
    ) -> u32 {
        let base_slot = subseg * WORDS_PER_SUBSEG;
        let mut total_cycles = 0u32;
        for i in 0..WORDS_PER_SUBSEG {
            let addr = base_addr.wrapping_add((i as u32) << 4);
            self.words[seg][base_slot + i] = bus.read_word(addr, AccessKind::Fetch);
            let w = bus.wait_states(addr, AccessKind::Fetch);
            total_cycles = total_cycles.saturating_add(2u32.saturating_add(w));
        }
        total_cycles
    }
}
