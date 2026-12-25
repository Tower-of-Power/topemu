// SPDX-License-Identifier: MPL-2.0
//! Waixing `MMC3` + `MMC2`-style CHR-latch board: iNES mapper `165`.
//!
//! # Used in
//!
//! Unlicensed Chinese RPG/strategy localizations on Waixing mapper `165` PCBs
//! (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM (8K)    CHR-ROM (4K)    CHR-RAM  PRG-RAM  Nametables   Interrupt
//! 165     256–512 KiB     128–256 KiB     4 KiB    8 KiB    register     MMC3 A12
//! ```
//!
//! PRG banking, WRAM protection, nametable mirroring, and the `A12` scanline
//! IRQ counter follow standard `MMC3` (`mmc3.rs`). Pattern tables use two
//! 4 KiB banks selected by an `MMC2`-style PPU address latch using `MMC3`
//! registers `R0`/`R1` (left table, `$0000–$0FFF`) and `R2`/`R4` (right table,
//! `$1000–$1FFF`). Bank value `0` maps the 4 KiB CHR-RAM; non-zero values map
//! 4 KiB CHR-ROM bank `page >> 2` \[1]\[2].
//!
//! # Register map
//!
//! ```text
//! $8000–$FFFF  W  Standard MMC3 register map (mask $E001)
//!                   R0 / R1: 4 KiB CHR bank for $0000–$0FFF ($FD / $FE latch)
//!                   R2 / R4: 4 KiB CHR bank for $1000–$1FFF ($FD / $FE latch)
//!                   R6 / R7: 8 KiB PRG banks (standard MMC3 swap bit $8000.6)
//! PPU addr     A  (addr & $2FF8) == $0FD0: latch[(addr >> 12) & 1] = 0 ($FD)
//!                 (addr & $2FF8) == $0FE8: latch[(addr >> 12) & 1] = 1 ($FE)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Deferred latch swap (`single-source (Mesen2)` \[2], `U-3499`).** A
//!    PPU address match on `$xFD0–$xFD7` or `$xFE8–$xFEF` sets a pending flag
//!    and updates the corresponding latch bit; the new 4 KiB bank takes effect
//!    on the **following** PPU address change. A CPU write to `$8000`/`$8001`
//!    refreshes both active 4 KiB banks immediately using the current latches.
//! 2. **Bank `0` maps 4 KiB CHR-RAM (`consensus` \[1]\[2]).** When the active
//!    `MMC3` register holds `0`, that 4 KiB half reads and writes the onboard
//!    4 KiB CHR-RAM. Any non-zero value selects 4 KiB CHR-ROM bank
//!    `value >> 2` (wrapped to populated ROM).
//! 3. **`MMC3` CHR A12 inversion ignored (`consensus` \[1]\[2]).** Registers
//!    `R0`/`R1` always drive `$0000–$0FFF` and `R2`/`R4` always drive
//!    `$1000–$1FFF`.
//! 4. **Power-on and reset (`TopEmu policy`).** Both latches, pending flag,
//!    and `MMC3` registers start at `0`. Soft console reset clears the `MMC3`
//!    IRQ state while preserving banks and latches.
//! 5. **Register storage.** `self.state.mmc3` holds the `MMC3` state;
//!    `regs.chr[0..2]` cache the active 4 KiB bank values for `$0000` and
//!    `$1000`; `regs.mode` holds `latch0` (bit 0), `latch1` (bit 1), and
//!    `pending` (bit 2).
//!
//! # Known unknowns
//!
//! - `U-3499` (`docs/unknowns/U-3499-nes-mapper-165-chr-latch-and-ram.md`):
//!   exact latch trigger window/timing, interaction with `MMC3` `A12`
//!   inversion, and power-on latch values.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 165**,
//!    <https://www.nesdev.org/wiki/INES_Mapper_165>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Mmc3Variants/MMC3_165.h:1-55`.

use super::super::mmc3::Mmc3Revision;
use super::{KIB, Registers, Tier2Board};

const LATCH_0: u8 = 1;
const LATCH_1: u8 = 2;
const LATCH_PENDING: u8 = 4;

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg == [0; 3]
        && regs.chr[2..] == [0; 6]
        && regs.select == 0
        && regs.outer == 0
        && regs.mode <= (LATCH_0 | LATCH_1 | LATCH_PENDING)
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.rom_timer == 0
}

impl Tier2Board {
    pub(super) fn write_mapper165(&mut self, addr: u16, value: u8) {
        self.state.mmc3.write_tier2(
            self.config.mirroring == super::Mirroring::FourScreen,
            addr,
            value,
        );
        if addr < 0xa000 {
            self.refresh_mapper165_chr();
        }
    }

    pub(super) fn observe_mapper165(&mut self, addr14: u16) {
        self.state.mmc3.observe_a12(Mmc3Revision::Standard, addr14);
        if self.state.regs.mode & LATCH_PENDING != 0 {
            self.state.regs.mode &= !LATCH_PENDING;
            self.refresh_mapper165_chr();
        }
        match addr14 & 0x2ff8 {
            0x0fd0 | 0x0fe8 => {
                let bit = if addr14 & 0x1000 != 0 {
                    LATCH_1
                } else {
                    LATCH_0
                };
                if addr14 & 0x08 != 0 {
                    self.state.regs.mode |= bit | LATCH_PENDING;
                } else {
                    self.state.regs.mode = (self.state.regs.mode & !bit) | LATCH_PENDING;
                }
            }
            _ => {}
        }
    }

    fn refresh_mapper165_chr(&mut self) {
        let mode = self.state.regs.mode;
        let banks = self.state.mmc3.banks;
        self.state.regs.chr[0] = if mode & LATCH_0 != 0 {
            banks[1]
        } else {
            banks[0]
        };
        self.state.regs.chr[1] = if mode & LATCH_1 != 0 {
            banks[4]
        } else {
            banks[2]
        };
    }

    pub(super) fn mapper165_chr_location(&self, slot: usize) -> Option<(bool, usize)> {
        let page = self.state.regs.chr[slot / 4];
        let inner = (slot & 3) * KIB;
        if page == 0 {
            let len = self.config.chr_ram;
            return (len != 0).then(|| (true, inner % len));
        }
        let len = self.chr.len();
        (len != 0).then(|| (false, (usize::from(page >> 2) * 4 * KIB + inner) % len))
    }
}
