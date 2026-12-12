// SPDX-License-Identifier: MPL-2.0
//! The unified cache as plain arrays, from S-SH2 § "Unified cache and
//! aliases" (H §§8.2–8.5, tables 8.1–8.4, figs. 8.4–8.14).
//!
//! 64 sets × four ways × 16 bytes; tag is address bits 28:10, set is 9:4.
//! Six LRU bits per set, updated and decoded with the table in the spec.

/// CCR bit 0: cache enable.
pub const CCR_CE: u8 = 1 << 0;
/// CCR bit 1: instruction replacement disable.
pub const CCR_ID: u8 = 1 << 1;
/// CCR bit 2: data (operand) replacement disable.
pub const CCR_OD: u8 = 1 << 2;
/// CCR bit 3: two-way mode.
pub const CCR_TW: u8 = 1 << 3;
/// CCR bit 4: self-clearing full purge.
pub const CCR_CP: u8 = 1 << 4;

/// The whole cache image.
#[derive(Clone, PartialEq, Eq)]
pub struct Cache {
    /// Tag per way: address bits 28:10, right-aligned (19 bits).
    pub tag: [[u32; 4]; 64],
    /// Valid bit per way.
    pub valid: [[bool; 4]; 64],
    /// Six LRU bits per set, bit 5 down to bit 0 as in the spec's table.
    pub lru: [u8; 64],
    /// Line data, big-endian byte order.
    pub data: [[[u8; 16]; 4]; 64],
    /// CCR, with CP always reading back zero.
    pub ccr: u8,
}

impl core::fmt::Debug for Cache {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Cache")
            .field("ccr", &self.ccr)
            .finish_non_exhaustive()
    }
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            tag: [[0; 4]; 64],
            valid: [[false; 4]; 64],
            lru: [0; 64],
            data: [[[0; 16]; 4]; 64],
            ccr: 0,
        }
    }
}

/// Set index of an address (bits 9:4).
#[must_use]
pub fn set_of(addr: u32) -> usize {
    ((addr >> 4) & 0x3F) as usize
}

/// Tag of an address (bits 28:10).
#[must_use]
pub fn tag_of(addr: u32) -> u32 {
    (addr >> 10) & 0x7FFFF
}

impl Cache {
    /// The way holding `addr`, if any valid tag matches. "Cache hits compare
    /// valid tags"; in two-way mode all four tags still match (§8.5.4).
    #[must_use]
    pub fn lookup(&self, addr: u32) -> Option<usize> {
        let s = set_of(addr);
        let t = tag_of(addr);
        (0..4).find(|&w| self.valid[s][w] && self.tag[s][w] == t)
    }

    /// LRU update after a hit or allocation of `way` (spec table, x keeps
    /// the old value; "each access updates only the three pairwise
    /// relations touching its way").
    pub fn touch(&mut self, set: usize, way: usize) {
        let l = &mut self.lru[set];
        match way {
            0 => *l &= !0b11_1000,
            1 => *l = (*l | 0b10_0000) & !0b00_0110,
            2 => *l = (*l | 0b01_0100) & !0b00_0001,
            _ => *l |= 0b00_1011,
        }
    }

    /// Replacement victim for `set`, or `None` when the LRU pattern
    /// matches no row (only reachable after software writes a non-zero
    /// LRU through the address array, which H forbids; the spec does not
    /// say what the hardware does then).
    #[must_use]
    pub fn victim(&self, set: usize) -> Option<usize> {
        let l = self.lru[set];
        let bit = |b: u8| (l >> b) & 1;
        if self.ccr & CCR_TW != 0 {
            // Derivation stated in the spec: bit 0 is the way-2 vs way-3
            // arrow; way 2 when it is 1.
            return Some(if bit(0) == 1 { 2 } else { 3 });
        }
        if bit(5) == 1 && bit(4) == 1 && bit(3) == 1 {
            Some(0)
        } else if bit(5) == 0 && bit(2) == 1 && bit(1) == 1 {
            Some(1)
        } else if bit(4) == 0 && bit(2) == 0 && bit(0) == 1 {
            Some(2)
        } else if bit(3) == 0 && bit(1) == 0 && bit(0) == 0 {
            Some(3)
        } else {
            None
        }
    }

    /// CCR.CP: every valid bit and every LRU bit cleared.
    pub fn purge_all(&mut self) {
        self.valid = [[false; 4]; 64];
        self.lru = [0; 64];
    }

    /// Read `size` bytes big-endian out of a line.
    #[must_use]
    pub fn read_line(&self, set: usize, way: usize, off: usize, size: usize) -> u32 {
        let line = &self.data[set][way];
        (0..size).fold(0u32, |acc, i| (acc << 8) | u32::from(line[off + i]))
    }

    /// Write `size` bytes big-endian into a line.
    pub fn write_line(&mut self, set: usize, way: usize, off: usize, size: usize, v: u32) {
        let line = &mut self.data[set][way];
        for i in 0..size {
            let shift = 8 * (size - 1 - i);
            line[off + i] = (v >> shift) as u8;
        }
    }

    /// The address-array read image (H fig. 8.9 via the spec): tag in
    /// bits 28:10, LRU in 9:4, valid in bit 2.
    #[must_use]
    pub fn address_array_read(&self, set: usize, way: usize) -> u32 {
        (self.tag[set][way] << 10)
            | (u32::from(self.lru[set]) << 4)
            | (u32::from(self.valid[set][way]) << 2)
    }

    /// Address-array write: the address supplies tag, set and valid; the
    /// data supplies the LRU bits.
    pub fn address_array_write(&mut self, addr: u32, data: u32) {
        let way = usize::from(self.ccr >> 6) & 3;
        let set = set_of(addr);
        self.tag[set][way] = tag_of(addr);
        self.valid[set][way] = addr & 4 != 0;
        self.lru[set] = ((data >> 4) & 0x3F) as u8;
    }
}
