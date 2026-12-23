// SPDX-License-Identifier: MPL-2.0
//! Unlicensed boards around a clone of the `MMC3` (iNES mappers `74`, `114`,
//! `115`, `189` and `192`, issue `#2131`).
//!
//! # Overview
//!
//! ```text
//! Mapper  Board                                Addition to the MMC3
//! 74      Waixing 43-393, 43-406, 860908C      CHR banks 8-9 are 2 KiB CHR-RAM
//! 192     Waixing FS308                        CHR banks 8-11 are 4 KiB CHR-RAM
//! 189     TXC 01-22017-000, 01-22018-400       32 KiB PRG bank register
//! 115     Kasheng SFC-02B, SFC-03, SFC-004     PRG override, outer CHR bank
//! 114     SuperGame and Hosenkan boards        as 115, and scrambled MMC3 registers
//! ```
//!
//! The `MMC3` part (banks, mirroring, RAM protection and the IRQ counter clocked by
//! PPU `A12`) is the one of the `mmc3` module.
//!
//! # Registers
//!
//! Every fact here is `single-source`: the wiki page of the mapper.
//!
//! ```text
//! Mapper 115, mask $E003 (mapper 114: mask $E001)
//! $6000  W   MPN. pppp  M = 0: the MMC3 selects PRG-ROM
//!                       M = 1: pppp is a 16 KiB bank at $8000 and $C000;
//!                              with N = 1, CPU A14 replaces its bit 0
//!                       P = PRG A18 in both modes (mapper 115 only)
//! $6001  W   .... ...c  CHR A18
//! $6002  R   .... .VVV  solder pads (mapper 115 only)
//!
//! Mapper 189
//! $4020-$7FFF  W   hhhh llll  32 KiB PRG bank = hhhh OR llll
//! ```
//!
//! # Scrambled registers of mapper 114 \[4]
//!
//! ```text
//! CPU address   $8000 $8001 $A000 $A001 $C000 $C001 $E000 $E001
//! Submapper 0   $A001 $A000 $8000 $C000 $8001 $C001 $E000 $E001
//! Submapper 1   $A001 $8001 $8000 $C001 $A000 $C000 $E000 $E001
//!
//! Index written 0 1 2 3 4 5 6 7
//! Submapper 0   0 3 1 5 6 7 2 4
//! Submapper 1   0 2 5 3 6 1 7 4
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Mapper 189, one rule for all boards:** the original board decodes
//!    `addr & $E100 = $4100` and data bits 5-4, a larger one adds bit 6, and two
//!    pirate boards decode `$6000-$7FFF`. The page recommends the combined rule
//!    of the table for all of them \[3].
//! 2. **CHR-RAM order:** the low bits of the bank number select the 1 KiB RAM
//!    page (`TopEmu policy`; the pages give only the bank range \[1]\[2]).
//! 3. **IRQ with latch 0:** on 114 the counter behaves like the `MMC3A` and stops
//!    asking for interrupts \[4]. On 115 it asks on every scanline \[5].
//! 4. **`$6000` and `$6001`:** the registers of 114 and 115 do not depend on the
//!    RAM protection register \[4]\[5].
//! 5. **Solder pads:** they read as 0 (`TopEmu policy`). `D7-D3` are not driven.
//! 6. **Power-on and reset:** the added registers start at 0 \[5], and a console
//!    reset does not change them (`TopEmu policy`).
//!
//! # Loader rules (`TopEmu policy`)
//!
//! ```text
//! Mapper  Submapper  PRG-ROM     CHR-ROM     CHR-RAM  PRG-RAM
//! 74      0          32-512 KiB  1-256 KiB   2 KiB    0-8 KiB
//! 192     0          32-512 KiB  1-256 KiB   4 KiB    0-8 KiB
//! 189     0          32-256 KiB  8-256 KiB   none     none
//! 115     0          32-512 KiB  8-512 KiB   none     none
//! 114     0, 1       32-256 KiB  8-512 KiB   none     none
//! ```
//!
//! The PRG-ROM limits follow from the register widths. An iNES 1.0 header cannot
//! state the CHR-RAM of 74 and 192, so the loader adds it. It also gives them
//! 8 KiB PRG-RAM, saved if the battery flag is set.
//!
//! # Saved state
//!
//! No field is added. The clone uses the `MMC3` part of the state,
//! `Registers::outer` holds `$6000` or the bank of 189, and `Registers::mode`
//! holds `$6001`.
//!
//! # Known unknowns
//!
//! - Whether the Waixing boards also decode the values 2 and 3 of `$A000` as
//!   one-screen modes. Page 1 mentions that one emulator does so. Only the two
//!   `MMC3` values are modelled.
//! - PRG-RAM of 74 and 192: neither page describes it. The `MMC3` rule applies.
//! - The meaning of the solder pads of 115, and PRG-ROM above 256 KiB on 114.
//! - The page of 114 calls its decoding mask probable.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 074**, <https://www.nesdev.org/wiki/INES_Mapper_074>.
//! 2. **`NESdev` Wiki — iNES Mapper 192**, <https://www.nesdev.org/wiki/INES_Mapper_192>.
//! 3. **`NESdev` Wiki — iNES Mapper 189**, <https://www.nesdev.org/wiki/INES_Mapper_189>.
//! 4. **`NESdev` Wiki — iNES Mapper 114**, <https://www.nesdev.org/wiki/INES_Mapper_114>.
//! 5. **`NESdev` Wiki — iNES Mapper 115**, <https://www.nesdev.org/wiki/INES_Mapper_115>.
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above only.
//! No emulator source was opened for these boards.

use super::{Tier2Board, Tier2State};
use crate::nes::mmc3::Mmc3Revision;

/// Every 8 KiB bank that the six MMC3 PRG outputs can address.
const MMC3_PRG_BANKS: usize = 64;

/// `$6000` bits: the register replaces the MMC3 PRG bank, and CPU A14 replaces
/// the low bit of its 16 KiB bank.
const PRG_OVERRIDE: u8 = 0x80;
const PRG_32K: u8 = 0x20;

/// Indices written to the bank select register of mapper 114, by submapper.
const SCRAMBLED_INDEX: [[u8; 8]; 2] = [[0, 3, 1, 5, 6, 7, 2, 4], [0, 2, 5, 3, 6, 1, 7, 4]];

/// MMC3 register behind each CPU register of mapper 114, by submapper. The
/// position is CPU `A14`, `A13` and `A0`.
const SCRAMBLED_ADDRESS: [[u16; 8]; 2] = [
    [
        0xa001, 0xa000, 0x8000, 0xc000, 0x8001, 0xc001, 0xe000, 0xe001,
    ],
    [
        0xa001, 0x8001, 0x8000, 0xc001, 0xa000, 0xc000, 0xe000, 0xe001,
    ],
];

pub(super) const fn revision(mapper: u16) -> Mmc3Revision {
    if mapper == 114 {
        Mmc3Revision::Alternate
    } else {
        Mmc3Revision::Standard
    }
}

impl Tier2State {
    pub(super) fn valid_mmc3_clone(&self) -> bool {
        let (outer, mode) = match self.mapper {
            189 => (0x0f, 0),
            114 => (0xaf, 1),
            115 => (0xef, 1),
            _ => (0, 0),
        };
        let mut regs = self.regs;
        regs.outer = 0;
        regs.mode = 0;
        self.regs.outer & !outer == 0
            && self.regs.mode & !mode == 0
            && self.mmc3.valid_tier2()
            && regs == Self::cold().regs
    }
}

impl Tier2Board {
    pub(super) fn write_mmc3_clone(&mut self, addr: u16, value: u8) {
        if addr >= 0x8000 {
            let (addr, value) = self.unscrambled(addr, value);
            self.state.mmc3.write_tier2(false, addr, value);
            return;
        }
        let regs = &mut self.state.regs;
        match (self.config.mapper, addr & 0xe003) {
            (189, _) if addr >= 0x4020 => regs.outer = (value >> 4) | (value & 15),
            (115, 0x6000) => regs.outer = value & 0xef,
            (114, 0x6000 | 0x6002) => regs.outer = value & 0xaf,
            (115, 0x6001) | (114, 0x6001 | 0x6003) => regs.mode = value & 1,
            _ => {}
        }
    }

    fn unscrambled(&self, addr: u16, value: u8) -> (u16, u8) {
        if self.config.mapper != 114 {
            return (addr, value);
        }
        let submapper = usize::from(self.config.submapper & 1);
        let position = usize::from(((addr >> 12) & 6) | (addr & 1));
        let addr = SCRAMBLED_ADDRESS[submapper][position];
        let value = if addr == 0x8000 {
            (value & 0xf8) | SCRAMBLED_INDEX[submapper][usize::from(value & 7)]
        } else {
            value
        };
        (addr, value)
    }

    /// Whether a CPU read of `addr` returns the solder pads of mapper 115.
    pub(super) const fn reads_solder_pads(&self, addr: u16) -> bool {
        self.config.mapper == 115 && addr & 0xe003 == 0x6002
    }

    /// 8 KiB PRG bank at `$8000 + slot * $2000`.
    pub(super) fn mmc3_clone_prg_bank(&self, slot: usize, count: usize) -> usize {
        let outer = self.state.regs.outer;
        match self.config.mapper {
            189 => usize::from(outer) * 4 + slot,
            114 | 115 => {
                let low = if outer & PRG_OVERRIDE == 0 {
                    self.state.mmc3.prg_bank(slot, MMC3_PRG_BANKS) & 31
                } else if outer & PRG_32K == 0 {
                    usize::from(outer & 15) * 2 + slot % 2
                } else {
                    usize::from(outer & 14) * 2 + slot
                };
                low | (usize::from(outer & 0x40) >> 1)
            }
            _ => self.state.mmc3.prg_bank(slot, count),
        }
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn mmc3_clone_prg_fixed(&self) -> [bool; 4] {
        if self.config.mapper == 189 || self.state.regs.outer & PRG_OVERRIDE != 0 {
            return [false; 4];
        }
        let swap = self.state.mmc3.select & 0x40 != 0;
        [swap, false, !swap, true]
    }

    /// 1 KiB CHR bank at pattern-table slot 0-7.
    pub(super) fn mmc3_clone_chr_bank(&self, slot: usize) -> usize {
        usize::from(self.state.mmc3.chr_bank(slot)) | (usize::from(self.state.regs.mode) << 8)
    }

    /// Whether the board decodes a CHR bank number to CHR-RAM.
    pub(super) fn mixed_chr_ram(&self, bank: usize) -> bool {
        match self.config.mapper {
            74 => (8..10).contains(&bank),
            192 => (8..12).contains(&bank),
            _ => false,
        }
    }
}
