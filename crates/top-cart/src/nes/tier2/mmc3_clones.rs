// SPDX-License-Identifier: MPL-2.0
//! Unlicensed boards around a clone of the `MMC3` (iNES mappers `45`, `74`,
//! `114`, `115`, `189`, `192`, `215` and `250`, issue `#2131`).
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
//! 45      GA23C multicarts                     four outer bank registers, lock
//! 215     Sugar Softec UNL-8237, UNL-8237A     PRG override, outer banks, scrambling
//! 250     Nitra boards                         registers read the address bus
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
//!
//! Mapper 45, mask $F001. Writes to $6000 go to registers 0, 1, 2, 3, 0, ...
//! $6000 #0  W   cccc cccc  CHR A17-A10, ORed with the masked MMC3 bank
//! $6000 #1  W   PPpp pppp  p: PRG A18-A13, ORed with the masked MMC3 bank
//!                          P: PRG A20-A19
//! $6000 #2  W   HHCC nnnn  n: MMC3 CHR bits in use, $F = 8, $E = 7, ... $7-$0 = 0
//!                          C: CHR A19-A18; H: PRG A22-A21 and CHR A21-A20
//! $6000 #3  W   .Laa aaaa  a: 1 removes that bit of the MMC3 PRG bank; L: lock
//! $6001     W   .... ....  clears the registers, the lock and the sequence
//!
//! Mapper 215, mask $F007
//! $5000  W   MCN. pppp  M, N, p: as $6000 of mapper 115
//!                       C = 1: $5001 gives PRG A17 and CHR A17
//! $5001  W   ..cp CCPP  submapper 0: P = PRG A19-A18, C = CHR A19-A18
//!            ..cp XCYP  submapper 1: PRG A20-A18 = D3, D1, D0
//!                                    CHR A20-A18 = D3, D2, D1
//!                       c = CHR A17 and p = PRG A17, if C = 1
//! $5007  W   .... .mmm  scrambling mode
//!
//! Mapper 250: CPU A10 takes the place of A0, and CPU A7-A0 the place of D7-D0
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
//! # Scrambled registers of mapper 215 \[7]
//!
//! Modes 0, 2, 5, 6 and 7 keep the addresses; modes 0, 5, 6 and 7 keep the index.
//! For mode 4 the page exchanges the targets of `$A001` and `$C001`. The table follows
//! \[4] and two emulators instead (`consensus` \[9]\[10], `U-3492`).
//!
//! ```text
//! CPU address   $8000 $8001 $A000 $A001 $C000 $C001 $E000 $E001
//! Mode 1        $A001 $A000 $8000 $C000 $8001 $C001 $E000 $E001
//! Mode 3        $C001 $8000 $8001 $A000 $A001 $E001 $E000 $C000
//! Mode 4        $A001 $8001 $8000 $C001 $A000 $C000 $E000 $E001
//!
//! Index written 0 1 2 3 4 5 6 7
//! Mode 1        0 2 6 1 7 3 4 5
//! Mode 2        0 5 4 1 7 2 6 3
//! Mode 3        0 6 3 7 5 2 4 1
//! Mode 4        0 2 5 3 6 1 7 4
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
//!    reset does not change them (`TopEmu policy`). Two boards differ:
//!    - **45:** a reset clears the four registers, the lock and the sequence, like
//!      a write to `$6001` \[6]. Register 2 becomes `$0F` and the others 0, as at
//!      power-on (`consensus` \[11]\[12], `U-3491`).
//!    - **215:** `$5001` starts at `$0F`, and a stop of `M2` restores it \[7].
//! 7. **Lock of mapper 45:** `$6000` ignores writes while the lock is set. The
//!    registers do not depend on the RAM protection register \[6].
//! 8. **Shared bits of mapper 215, submapper 1:** `D3` and `D1` of `$5001` drive a
//!    PRG and a CHR line each, as the page draws them \[7].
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
//! 45      0          32-8192 KiB 8-4096 KiB  none     none
//! 215     0, 1       32-2048 KiB 8-2048 KiB  none     none
//! 250     0          32-512 KiB  1-256 KiB   none     none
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
//! holds `$6001`. On 215 the two hold `$5000` and `$5001`, and `Registers::chr[0]`
//! holds `$5007`. On 45 `Registers::chr[0..4]` holds the four registers and
//! `Registers::select` the position of the sequence.
//!
//! # Known unknowns
//!
//! - `U-3488`: whether the Waixing boards also decode the values 2 and 3 of `$A000` as
//!   one-screen modes. Page 1 mentions that one emulator does so. Only the two
//!   `MMC3` values are modelled.
//! - PRG-RAM of 74 and 192 (`U-3489`): neither page describes it. The `MMC3` rule applies.
//! - `U-3490`: the meaning of the solder pads of 115, and PRG-ROM above 256 KiB on 114.
//! - The page of 114 calls its decoding mask probable (`U-3490`).
//! - `U-3491`: the menu read of some GA23C cartridges at `$5000-$5FFF` (DIP switches or
//!   solder pads). It is open bus here. The page counts it to the cartridge, not
//!   to the mapper. GA23C cartridges with CHR-RAM are refused.
//! - Mapper 215 (`U-3492`): whether a reset also changes `$5000` and `$5007`. The index table
//!   of its mode 1 is the inverse of the one of mapper 114, submapper 0, although
//!   the addresses are the same. Each index table is used as its page gives it.
//!
//! - Mapper 250: one cartridge has a multiplexer that puts banks 0 and 1 in
//!   `$C000` and `$E000` \[8]. No header field names it, so it is not modelled.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 074**, <https://www.nesdev.org/wiki/INES_Mapper_074>.
//! 2. **`NESdev` Wiki — iNES Mapper 192**, <https://www.nesdev.org/wiki/INES_Mapper_192>.
//! 3. **`NESdev` Wiki — iNES Mapper 189**, <https://www.nesdev.org/wiki/INES_Mapper_189>.
//! 4. **`NESdev` Wiki — iNES Mapper 114**, <https://www.nesdev.org/wiki/INES_Mapper_114>.
//! 5. **`NESdev` Wiki — iNES Mapper 115**, <https://www.nesdev.org/wiki/INES_Mapper_115>.
//! 6. **`NESdev` Wiki — iNES Mapper 045**, <https://www.nesdev.org/wiki/INES_Mapper_045>.
//! 7. **`NESdev` Wiki — iNES Mapper 215**, <https://www.nesdev.org/wiki/INES_Mapper_215>.
//! 8. **`NESdev` Wiki — iNES Mapper 250** (revision `21044`),
//!    <https://www.nesdev.org/wiki/INES_Mapper_250>.
//! 9. `ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_215.h:20-30`.
//! 10. `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/8237.c:54-64`.
//! 11. `ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Mmc3Variants/MMC3_45.h:40-47`.
//! 12. `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/mmc3.c:566-577`.
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above. The
//! first version used \[1] to \[8] only; \[9] to \[12] gave behaviour, not code.

use super::{Tier2Board, Tier2State};
use crate::nes::mmc3::Mmc3Revision;

/// Every 8 KiB bank that the six MMC3 PRG outputs can address.
const MMC3_PRG_BANKS: usize = 64;

/// `$6000` bits: the register replaces the MMC3 PRG bank, and CPU A14 replaces
/// the low bit of its 16 KiB bank.
const PRG_OVERRIDE: u8 = 0x80;
const PRG_32K: u8 = 0x20;

/// Indices written to the bank select register of mapper 114, by submapper.
pub(super) const SCRAMBLED_INDEX: [[u8; 8]; 2] =
    [[0, 3, 1, 5, 6, 7, 2, 4], [0, 2, 5, 3, 6, 1, 7, 4]];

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

/// As `SCRAMBLED_INDEX`, for modes 1 to 4 of mapper 215.
const MODE_INDEX: [[u8; 8]; 4] = [
    [0, 2, 6, 1, 7, 3, 4, 5],
    [0, 5, 4, 1, 7, 2, 6, 3],
    [0, 6, 3, 7, 5, 2, 4, 1],
    [0, 2, 5, 3, 6, 1, 7, 4],
];

/// As `SCRAMBLED_ADDRESS`, for modes 1 to 4 of mapper 215.
const MODE_ADDRESS: [[u16; 8]; 4] = [
    [
        0xa001, 0xa000, 0x8000, 0xc000, 0x8001, 0xc001, 0xe000, 0xe001,
    ],
    [
        0x8000, 0x8001, 0xa000, 0xa001, 0xc000, 0xc001, 0xe000, 0xe001,
    ],
    [
        0xc001, 0x8000, 0x8001, 0xa000, 0xa001, 0xe001, 0xe000, 0xc000,
    ],
    [
        0xa001, 0x8001, 0x8000, 0xc001, 0xa000, 0xc000, 0xe000, 0xe001,
    ],
];

/// Lock bit in the fourth register of mapper 45.
const GA23C_LOCK: u8 = 0x40;

/// `$5000` bit of mapper 215: `$5001` gives PRG A17 and CHR A17.
const OUTER_A17: u8 = 0x40;

/// `$5001` of mapper 215 after power-on and after a console reset.
const OUTER_BANK_COLD: u8 = 0x0f;

/// Registers of mapper 45 after power-on, a console reset and a write to `$6001`:
/// the MMC3 controls every CHR bank bit.
const GA23C_COLD: [u8; 8] = [0, 0, 0x0f, 0, 0, 0, 0, 0];

#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const fn cold_chr(mapper: u16) -> [u8; 8] {
    if mapper == 45 { GA23C_COLD } else { [0; 8] }
}

/// Registers outside the MMC3 at power-on.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const fn cold_mode(mapper: u16) -> u8 {
    if mapper == 215 { OUTER_BANK_COLD } else { 0 }
}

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
            215 => (0xef, 0x3f),
            _ => (0, 0),
        };
        let mut regs = self.regs;
        match self.mapper {
            45 if regs.select <= 3 => {
                regs.select = 0;
                regs.chr[..4].fill(0);
            }
            215 if regs.chr[0] <= 7 => regs.chr[0] = 0,
            _ => {}
        }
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
        match (self.config.mapper, addr & 0xf007) {
            (45, 0x6000 | 0x6002 | 0x6004 | 0x6006) if regs.chr[3] & GA23C_LOCK == 0 => {
                regs.chr[usize::from(regs.select & 3)] = value;
                regs.select = (regs.select + 1) & 3;
            }
            (45, 0x6001 | 0x6003 | 0x6005 | 0x6007) => self.reset_mmc3_clone(),
            (215, 0x5000) => regs.outer = value & 0xef,
            (215, 0x5001) => regs.mode = value & 0x3f,
            (215, 0x5007) => regs.chr[0] = value & 7,
            (114 | 115 | 189, _) => self.write_prg_override(addr, value),
            _ => {}
        }
    }

    fn write_prg_override(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match (self.config.mapper, addr & 0xe003) {
            (189, _) if addr >= 0x4020 => regs.outer = (value >> 4) | (value & 15),
            (115, 0x6000) => regs.outer = value & 0xef,
            (114, 0x6000 | 0x6002) => regs.outer = value & 0xaf,
            (115, 0x6001) | (114, 0x6001 | 0x6003) => regs.mode = value & 1,
            _ => {}
        }
    }

    /// Effect of a console reset on the registers outside the MMC3.
    pub(super) fn reset_mmc3_clone(&mut self) {
        let regs = &mut self.state.regs;
        match self.config.mapper {
            45 => {
                regs.select = 0;
                regs.chr = GA23C_COLD;
            }
            215 => regs.mode = OUTER_BANK_COLD,
            _ => {}
        }
    }

    fn unscrambled(&self, addr: u16, value: u8) -> (u16, u8) {
        if self.config.mapper == 250 {
            return ((addr & 0xe000) | ((addr >> 10) & 1), addr.to_le_bytes()[0]);
        }
        let submapper = usize::from(self.config.submapper & 1);
        let mode = usize::from(self.state.regs.chr[0]);
        let (addresses, indices) = match (self.config.mapper, mode) {
            (114, _) => (&SCRAMBLED_ADDRESS[submapper], &SCRAMBLED_INDEX[submapper]),
            (215, 1..=4) => (&MODE_ADDRESS[mode - 1], &MODE_INDEX[mode - 1]),
            _ => return (addr, value),
        };
        let addr = addresses[usize::from(((addr >> 12) & 6) | (addr & 1))];
        let value = if addr == 0x8000 {
            (value & 0xf8) | indices[usize::from(value & 7)]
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
        let regs = &self.state.regs;
        let outer = regs.outer;
        match self.config.mapper {
            45 => {
                let inner = self.state.mmc3.prg_bank(slot, MMC3_PRG_BANKS);
                (inner & !usize::from(regs.chr[3] & 0x3f))
                    | usize::from(regs.chr[1])
                    | (usize::from(regs.chr[2] >> 6) << 8)
            }
            215 => {
                let mut low = self.overridden_prg_bank(slot);
                if outer & OUTER_A17 != 0 {
                    low = (low & 15) | usize::from(regs.mode & 0x10);
                }
                let high = if self.config.submapper == 1 {
                    (regs.mode & 3) | ((regs.mode & 8) >> 1)
                } else {
                    regs.mode & 3
                };
                low | (usize::from(high) << 5)
            }
            189 => usize::from(outer) * 4 + slot,
            114 | 115 => self.overridden_prg_bank(slot) | (usize::from(outer & 0x40) >> 1),
            _ => self.state.mmc3.prg_bank(slot, count),
        }
    }

    /// 8 KiB bank inside 256 KiB: from the MMC3, or from the override register.
    fn overridden_prg_bank(&self, slot: usize) -> usize {
        let outer = self.state.regs.outer;
        if outer & PRG_OVERRIDE == 0 {
            self.state.mmc3.prg_bank(slot, MMC3_PRG_BANKS) & 31
        } else if outer & PRG_32K == 0 {
            usize::from(outer & 15) * 2 + slot % 2
        } else {
            usize::from(outer & 0x0e) * 2 + slot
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
        let regs = &self.state.regs;
        let inner = usize::from(self.state.mmc3.chr_bank(slot));
        match self.config.mapper {
            45 => {
                let bits = (regs.chr[2] & 15).saturating_sub(7);
                (inner & ((1_usize << bits) - 1))
                    | usize::from(regs.chr[0])
                    | (usize::from(regs.chr[2] >> 4) << 8)
            }
            215 => {
                let low = if regs.outer & OUTER_A17 != 0 {
                    (inner & 0x7f) | (usize::from(regs.mode & 0x20) << 2)
                } else {
                    inner
                };
                let high = if self.config.submapper == 1 {
                    (regs.mode >> 1) & 7
                } else {
                    (regs.mode >> 2) & 3
                };
                low | (usize::from(high) << 8)
            }
            _ => inner | (usize::from(regs.mode) << 8),
        }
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
