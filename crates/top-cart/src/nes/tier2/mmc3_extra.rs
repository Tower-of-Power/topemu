// SPDX-License-Identifier: MPL-2.0
//! Gouder Street Fighter IV (mapper 208.0/1) and Sachen SA-9602B (mapper 513).
//!
//! ## Used in
//!
//! Unlicensed Taiwanese MMC3-derived cartridges. Chip sizes in KiB from \[1]:
//!
//! ```text
//! Mapper  Board                PRG ROM     CHR ROM   CHR NVRAM
//! 208.0   Gouder SF IV         128         256       -
//! 208.1   JJ-01 / NT98701      128         128-256   -
//! 513.0   Sachen SA-9602B      1536        -         32 (battery)
//! ```
//!
//! ## Overview
//!
//! Both families pair a standard Sharp MMC3 core (CHR banking and A12 scanline
//! IRQ) with custom PRG banking: mapper 208.0 replaces MMC3 PRG and mirroring
//! with a 32 KiB latch and four XOR-protected RAM bytes; mapper 208.1 drives a
//! single 32 KiB PRG bank from `R6 >> 2`; mapper 513 repurposes CHR bank bits
//! `7..6` as a 512 KiB outer PRG bank for switchable slots while hard-wiring
//! the fixed PRG slots to outer bank `0` and using 32 KiB battery-backed
//! CHR-RAM \[2]\[3]. Register evidence is single-source (`NESdev`) per board.
//!
//! ## Register map
//!
//! ```text
//! CPU port       R/W  Bits        Function
//! 208.0:
//! $4800-$4FFF,   W    ..MP ...P   32 KiB PRG bank = ((D4 >> 3) & 2) | (D0 & 1)
//! $6800-$6FFF                     Mirroring = D5 (0 = V, 1 = H); power-on $11
//! $5000-$57FF    W    IIII IIII   Protection mask index (0..255)
//! $5800-$5FFF    W    DDDD DDDD   prot[addr & 3] = D ^ mask(index)
//! $5800-$5FFF    R    DDDD DDDD   Read prot[addr & 3]
//! $8000-$FFFF    W                MMC3 CHR registers and A12 IRQ ($A000 ignored)
//!
//! 208.1:
//! $8000-$FFFF    W                MMC3 registers; 32 KiB PRG = R6 >> 2
//!
//! 513.0:
//! $8000-$FFFF    W                MMC3 registers; R0..R5 bits 7:6 = 512 KiB
//!                                 outer PRG bank, bits 4:0 = 1 KiB CHR-RAM
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **Mapper 208.0 protection mask (`single-source` \[2]).** The 256-entry
//!    XOR mask depends only on index bits `7, 6, 4, 3, 1, 0` and drives bits
//!    `6, 4, 3, 0` (`$59` when bit 6 is clear and bit 3 is clear, `$00` when
//!    bit 6 and bit 3 are both set, and bit-permuted XOR/OR on the other two
//!    quadrants), reproducing the published table identically. Power-on
//!    initializes `$4800 = $11` (PRG bank `3`, vertical mirroring) \[2].
//!    MMC3 `$A000` does not override `$4800.5` mirroring.
//! 2. **Mapper 208.1 (`single-source` \[2]).** Drops `$4800-$6FFF` registers;
//!    standard MMC3 handles CHR, H/V mirroring, and IRQ while `R6 >> 2` selects
//!    the 32 KiB PRG bank at `$8000-$FFFF`.
//! 3. **Mapper 513 outer PRG and battery CHR-RAM (`single-source` \[3]).**
//!    Writing MMC3 CHR bank registers `R0..R5` latches `value >> 6` into
//!    `regs.outer` (`0..=3`). Switchable PRG slots (`R6`, `R7`) address
//!    `outer_block * 64 + (reg & $3F)` in 8 KiB units. On the 1536 KiB
//!    three-chip population, outer bank `3` maps to block `2` (per \[3]; real
//!    hardware would enable two ROMs simultaneously, `U-3913`). Both fixed PRG
//!    slots (`$C000`/`$8000` penultimate and `$E000` last) are hard-wired to
//!    outer bank `0` (8 KiB banks `62` and `63`). CHR-RAM is 32 KiB durable
//!    memory (banks `0..31`).
//! 4. **Reset (`policy`, `U-3913`).** Console reset clears MMC3 IRQ state and
//!    retains bank, outer, and protection latches.
//! 5. **State layout (zero schema changes).** Uses `Tier2State::mmc3`; on
//!    208.0 `regs.prg[0]` (0..=3) holds the 32 KiB PRG bank, `regs.select`
//!    holds the protection index, `regs.chr[0..4]` hold the four protection
//!    bytes, and `regs.mirroring` holds H/V; on 513.0 `regs.outer` (0..=3)
//!    holds the 512 KiB outer PRG bank.
//!
//! ## Known unknowns
//!
//! `U-3913` covers 208.0 power-on protection RAM contents, 208.1 power-on `R6`,
//! 513 outer bank `3` contention, and PPU-muxed outer bank changes when
//! `R0..R5` disagree.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:22734-22741`,
//! `22887-22894`.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] iNES Mapper 208, revision `5614`, `mapper__ines-mapper-208.html:24-110`.
//!
//! \[3] NES 2.0 Mapper 513, revision `8077`, `mapper__nes-2-0-mapper-513.html:24-60`.

use super::{Mirroring, Registers, Tier2Board, hv};

/// Mapper 208.0 256-entry protection XOR mask derived from \[2].
const fn protection_mask(index: u8) -> u8 {
    let b6 = index & 0x40 != 0;
    let b3 = index & 0x08 != 0;
    let mut bits = 0u8;
    if index & 0x01 != 0 {
        bits |= 0x10;
    }
    if index & 0x02 != 0 {
        bits |= 0x40;
    }
    if index & 0x10 != 0 {
        bits |= 0x08;
    }
    if index & 0x80 != 0 {
        bits |= 0x01;
    }
    if !b6 {
        if b3 { 0x59 ^ bits } else { 0x59 }
    } else if b3 {
        0x00
    } else {
        bits
    }
}

impl Registers {
    pub(super) fn power_208(&mut self) {
        // Initial $4800 value is $11: 32 KiB PRG bank 3, vertical mirroring.
        self.prg[0] = 3;
        self.mirroring = Mirroring::Vertical as u8;
    }

    pub(super) fn valid_mmc3_extra(mut self, mapper: u16, submapper: u8) -> bool {
        if mapper == 513 {
            if self.outer > 3 {
                return false;
            }
            self.outer = 0;
            return self == Self::cold(Mirroring::Horizontal);
        }
        // Mapper 208
        if submapper == 1 {
            return self == Self::cold(Mirroring::Horizontal);
        }
        if self.prg[0] > 3
            || (self.mirroring != Mirroring::Horizontal as u8
                && self.mirroring != Mirroring::Vertical as u8)
        {
            return false;
        }
        self.prg[0] = 0;
        self.select = 0;
        self.chr[..4].fill(0);
        self == Self::cold(Mirroring::Horizontal) || self == Self::cold(Mirroring::Vertical)
    }
}

impl Tier2Board {
    pub(super) fn write_mmc3_extra(&mut self, addr: u16, value: u8) {
        if self.config.mapper == 513 {
            if addr >= 0x8000 {
                if addr & 0xe001 == 0x8001 && self.state.mmc3.select & 7 < 6 {
                    self.state.regs.outer = value >> 6;
                }
                self.state.mmc3.write_tier2(false, addr, value);
            }
            return;
        }
        // Mapper 208
        if self.config.submapper == 1 {
            if addr >= 0x8000 {
                self.state.mmc3.write_tier2(false, addr, value);
            }
            return;
        }
        match addr {
            0x4800..=0x4fff | 0x6800..=0x6fff => {
                self.state.regs.prg[0] = ((value >> 3) & 2) | (value & 1);
                self.set_mirroring(hv(value & 0x20 != 0));
            }
            0x5000..=0x57ff => self.state.regs.select = value,
            0x5800..=0x5fff => {
                let slot = usize::from(addr & 3);
                self.state.regs.chr[slot] = value ^ protection_mask(self.state.regs.select);
            }
            0x8000..=0xffff => self.state.mmc3.write_tier2(true, addr, value),
            _ => {}
        }
    }

    pub(super) fn read_208_protection(&self, addr: u16) -> Option<u8> {
        (self.config.mapper == 208
            && self.config.submapper == 0
            && (0x5800..0x6000).contains(&addr))
        .then(|| self.state.regs.chr[usize::from(addr & 3)])
    }

    pub(super) fn prg_bank_208(&self) -> usize {
        if self.config.submapper == 1 {
            usize::from(self.state.mmc3.banks[6] >> 2)
        } else {
            usize::from(self.state.regs.prg[0])
        }
    }

    pub(super) fn prg_bank_513(&self, slot: usize) -> usize {
        let swap = self.state.mmc3.select & 0x40 != 0;
        let fixed_penultimate = if swap { 0 } else { 2 };
        if slot == 3 {
            return 63;
        }
        if slot == fixed_penultimate {
            return 62;
        }
        let blocks = (self.prg.len() / (512 * super::KIB)).max(1);
        let raw_outer = usize::from(self.state.regs.outer);
        let outer = if blocks == 3 && raw_outer == 3 {
            2
        } else {
            raw_outer % blocks
        };
        let reg = if slot == 1 { 7 } else { 6 };
        outer * 64 + usize::from(self.state.mmc3.banks[reg] & 0x3f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapper_208_protection_mask_matches_published_quadrants() {
        assert_eq!(protection_mask(0x00), 0x59);
        assert_eq!(protection_mask(0x08), 0x59);
        assert_eq!(protection_mask(0x09), 0x49);
        assert_eq!(protection_mask(0x0a), 0x19);
        assert_eq!(protection_mask(0x0b), 0x09);
        assert_eq!(protection_mask(0x18), 0x51);
        assert_eq!(protection_mask(0x1b), 0x01);
        assert_eq!(protection_mask(0x40), 0x00);
        assert_eq!(protection_mask(0x41), 0x10);
        assert_eq!(protection_mask(0x42), 0x40);
        assert_eq!(protection_mask(0x43), 0x50);
        assert_eq!(protection_mask(0x48), 0x00);
        assert_eq!(protection_mask(0x53), 0x58);
        assert_eq!(protection_mask(0x88), 0x58);
        assert_eq!(protection_mask(0x9b), 0x00);
        assert_eq!(protection_mask(0xc0), 0x01);
        assert_eq!(protection_mask(0xd3), 0x59);
        assert_eq!(protection_mask(0xd8), 0x00);
        assert_eq!(protection_mask(0xff), 0x00);
    }
}
