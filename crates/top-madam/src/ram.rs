// SPDX-License-Identifier: MPL-2.0
//! Live retail RAM address decode and fence geometry (MADAM spec note 1, U-1001).

use crate::Madam;

const MIB: u32 = 1 << 20;
pub(crate) const RAM_CEILING: u32 = 16 * MIB;

/// Offset in one of the board's fitted RAM blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RamAddress {
    /// Offset in the two physical DRAM banks.
    Dram(usize),
    /// Offset in the physical VRAM bank.
    Vram(usize),
}

/// Logical RAM windows selected by the current `MSYSBits`.
#[derive(Clone, Copy)]
pub struct RamLayout {
    set0_end: u32,
    dram_end: u32,
    vram_declared: u32,
}

impl Madam {
    /// Decodes the RAM windows from the currently committed sizing register.
    #[must_use]
    pub fn ram_layout(&self) -> RamLayout {
        const SET_SIZES: [u32; 4] = [0, MIB, 4 * MIB, 16 * MIB];
        let bits = self.state.msysbits;
        let set0 = SET_SIZES[((bits >> 5) & 3) as usize];
        let set1 = SET_SIZES[((bits >> 3) & 3) as usize];
        let vram_declared = (bits & 7) * MIB;
        let dram_cap = RAM_CEILING - vram_declared;
        RamLayout {
            set0_end: set0.min(dram_cap),
            dram_end: (set0 + set1).min(dram_cap),
            vram_declared,
        }
    }
}

impl RamLayout {
    /// Logical address of the start of VRAM.
    #[must_use]
    pub const fn vram_base(self) -> u32 {
        self.dram_end
    }

    /// Decodes an address on the RAM port, including oversized DRAM mirrors.
    #[must_use]
    pub fn decode(self, addr: u32) -> Option<RamAddress> {
        let in_bank = addr & (MIB - 1);
        if addr < self.set0_end {
            Some(RamAddress::Dram(in_bank as usize))
        } else if addr < self.dram_end {
            Some(RamAddress::Dram((MIB | in_bank) as usize))
        } else {
            self.vram_offset(addr).map(RamAddress::Vram)
        }
    }

    /// Selects the fitted VRAM window for the VDL's VRAM-only port.
    #[must_use]
    pub fn vram_offset(self, addr: u32) -> Option<usize> {
        let offset = addr.checked_sub(self.dram_end)?;
        (offset < self.vram_declared.min(MIB)).then_some(offset as usize)
    }

    pub(crate) fn fence_bit(self, addr: u32, fencop: bool) -> Option<u32> {
        match self.decode(addr)? {
            RamAddress::Vram(_) => Some(64 + (addr - self.dram_end) / (self.vram_declared / 64)),
            RamAddress::Dram(_) => {
                let bit = match self.dram_end / MIB {
                    1 | 2 | 4 | 8 => addr / (self.dram_end / 64),
                    5 if fencop => addr.checked_sub(MIB)? >> 16,
                    5 => addr >> 17,
                    14..=16 => addr >> 18,
                    // Unsupported transient fence layouts are tracked in U-1025.
                    _ => return None,
                };
                Some(bit)
            }
        }
    }
}
