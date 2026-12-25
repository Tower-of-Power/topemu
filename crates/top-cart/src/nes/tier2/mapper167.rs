// SPDX-License-Identifier: MPL-2.0
//! Subor educational computer cartridge board: iNES mapper `167`.
//!
//! # Used in
//!
//! Unlicensed Chinese and Russian Subor educational computer cartridges
//! (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM (16K)    CHR        PRG-RAM  Nametables         Interrupt
//! 167     128–1024 KiB     8 KiB RAM  8 KiB    register (H / V)   none
//! ```
//!
//! The board exposes two 16 KiB PRG-ROM windows (`$8000–$BFFF` and
//! `$C000–$FFFF`), 8 KiB unbanked PRG-RAM at `$6000–$7FFF`, 8 KiB unbanked
//! CHR-RAM, and no bus conflicts or IRQs \[1]\[2].
//!
//! # Register map (all write-only)
//!
//! ```text
//! $8000–$9FFF  ...F ...N   F = PRG A19 (XOR'd with f)
//!                          N = mirroring (0 = Horizontal, 1 = Vertical)
//! $A000–$BFFF  ...f MM..   f = PRG A19 XOR bit
//!                          MM = banking mode (0, 1, 2/3)
//! $C000–$DFFF  ...E DCBA   PRG A18..A14 (XOR'd with edcba)
//! $E000–$FFFF  ...e dcba   PRG A18..A14 XOR bits
//! ```
//!
//! Let `bank = (((F ^ f) << 5) | (EDCBA ^ edcba))`:
//! - **Mode 0 (`MM = 00`):** `$8000 = bank`, `$C000 = $20`.
//! - **Mode 1 (`MM = 01`):** `$8000 = $1F`, `$C000 = bank`.
//! - **Mode 2/3 (`MM = 1x`):** `$8000 = (bank & $FE) | 1`, `$C000 = bank & $FE`
//!   (32 KiB `NROM-256` with the two 16 KiB halves swapped).
//!
//! # Behaviour and quirks
//!
//! 1. **Swapped `NROM-256` mode (`consensus` \[1]\[2]).** In modes `2` and `3`,
//!    `$8000–$BFFF` maps the odd 16 KiB bank and `$C000–$FFFF` maps the even
//!    16 KiB bank (the inverse of mapper `166`).
//! 2. **Nametable mirroring bit (`single-source (NESdev)` \[1], `U-3900`).**
//!    The `NESdev` wiki specifies bit `0` of `$8000–$9FFF` as controlling
//!    Horizontal (`0`) vs Vertical (`1`) mirroring \[1]. `Mesen2` masks that
//!    register with `$10` and ignores bit `0` \[2]. TopEmu follows `NESdev`.
//! 3. **Power-on and reset (`TopEmu policy`, `U-3900`).** All four registers
//!    start at `0` (mode 0, bank 0 at `$8000`, bank `$20` at `$C000`,
//!    Horizontal mirroring). Soft console reset retains register state.
//! 4. **Register storage.** `regs.prg[0]` holds `$8000` (`& $10`),
//!    `regs.prg[1]` holds `$A000` (`& $1C`), `regs.prg[2]` holds `$C000`
//!    (`& $1F`), `regs.outer` holds `$E000` (`& $1F`), and `regs.mirroring`
//!    tracks bit `0` of `$8000`.
//!
//! # Known unknowns
//!
//! - `U-3900` (`docs/unknowns/U-3900-nes-mapper-167-mirroring-and-reset.md`):
//!   mirroring bit `0` (`NESdev` vs `Mesen2`) and soft-reset behaviour.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 167**,
//!    <https://www.nesdev.org/wiki/INES_Mapper_167>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Unlicensed/Subor166.h:1-54`.

use super::{Mirroring, Registers, Tier2Board, hv};

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg[0] & !0x10 == 0
        && regs.prg[1] & !0x1c == 0
        && regs.prg[2] & !0x1f == 0
        && regs.outer & !0x1f == 0
        && regs.chr == [0; 8]
        && regs.select == 0
        && regs.mode == 0
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.rom_timer == 0
        && (regs.mirroring == Mirroring::Horizontal as u8
            || regs.mirroring == Mirroring::Vertical as u8)
}

pub(super) const fn prg_fixed(regs: &Registers) -> [bool; 4] {
    if regs.prg[1] & 0x08 != 0 {
        [false, false, false, false]
    } else if regs.prg[1] & 0x04 != 0 {
        [true, true, false, false]
    } else {
        [false, false, true, true]
    }
}

impl Tier2Board {
    pub(super) fn write_mapper167(&mut self, addr: u16, value: u8) {
        match addr & 0xe000 {
            0x8000 => {
                self.state.regs.prg[0] = value & 0x10;
                self.set_mirroring(hv(value & 1 == 0));
            }
            0xa000 => self.state.regs.prg[1] = value & 0x1c,
            0xc000 => self.state.regs.prg[2] = value & 0x1f,
            0xe000 => self.state.regs.outer = value & 0x1f,
            _ => {}
        }
    }

    pub(super) const fn mapper167_prg_bank(&self, upper: bool) -> usize {
        let regs = &self.state.regs;
        let outer = ((regs.prg[0] ^ regs.prg[1]) & 0x10) << 1;
        let inner = (regs.prg[2] ^ regs.outer) & 0x1f;
        let combined = outer | inner;
        let bank = if regs.prg[1] & 0x08 != 0 {
            if upper {
                combined & 0xfe
            } else {
                (combined & 0xfe) | 1
            }
        } else if regs.prg[1] & 0x04 != 0 {
            if upper { combined } else { 0x1f }
        } else if upper {
            0x20
        } else {
            combined
        };
        bank as usize
    }
}
