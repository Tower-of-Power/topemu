// SPDX-License-Identifier: MPL-2.0
//! `MMC3`-based multicart ASIC boards: iNES/NES 2.0 mappers `126`
//! (`TEC9719`), `422` (`ING003C`), and `534` (`ING-022`).
//!
//! # Used in
//!
//! Unlicensed Chinese multicart PCBs and retro compilation boards using the
//! `TEC9719` (`126`), `ING003C` (`422`), and `ING-022` (`534`) `MMC3`-derived
//! ASICs (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  ASIC     Submappers  PRG-ROM     CHR                    PRG-RAM  IRQ
//! 126     TEC9719  0           up to 4 MiB up to 4 MiB ROM        0–8 KiB  MMC3 A12
//! 422     ING003C  0, 1        up to 4 MiB ROM or 8–256 KiB RAM   0–8 KiB  MMC3 A12
//! 534     ING-022  0, 1        up to 4 MiB ROM or 8–32 KiB RAM    0–8 KiB  MMC3 A12 ($C000 ^ $FF)
//! ```
//!
//! Four outer-bank registers sit at `$6000–$6003` (mask `$E003`) overlaying
//! optional 8 KiB WRAM. They accept writes only while the `MMC3` WRAM-enable
//! bit (`$A001.7`) is set; clearing `$A001.7` does not disable WRAM reads or
//! writes \[1].
//!
//! # Register map
//!
//! ```text
//! $6000  W  Outer bank / masks   XYbB CPPp
//!             Y  bit 6: PRG A17 source (0 = MMC3, 1 = p)
//!             X  bit 7: CHR A17 source (0 = MMC3, 1 = C)
//!             bB bits 5..4: outer PRG A20 / CHR A18–A19 (A18/A19 swapped: 126 vs 422/534)
//!             C  bit 3: CHR A17 when X = 1
//!             PP bits 2..1: PRG A19..A18
//!             p  bit 0: PRG A17 when Y = 1
//! $6001  W  Misc register        .... .PEM   (stored; SL0/1-screen modes see U-3902)
//! $6002  W  8 KiB CHR bank       LGFE DCBA   (bits 3..0 select 8 KiB CHR in $6003.4 mode)
//! $6003  W  Mode / lock          L.M8 DCBA
//!             L  bit 7: lock writes to $6000 and $6003
//!             8  bit 4: 1 = 8 KiB CHR banking via $6002, 0 = MMC3 CHR banking
//!             BA bits 1..0: 0 = MMC3, 1/2 = NROM-128, 3 = NROM-256
//! $8000–$FFFF  W  Standard MMC3 registers (mask $E001); on mapper 534,
//!                 $C000 writes store value ^ $FF.
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Inverted `$C000` latch on mapper `534` (`single-source (NESdev)`
//!    \[1]).** The `ING-022` ASIC inverts the byte written to `$C000`
//!    (`value ^ $FF`) before loading the `MMC3` IRQ latch.
//! 2. **CHR `A18`/`A19` line order (`consensus` \[1]\[2]).** Mapper `126`
//!    maps `$6000` bit `5` to `CHR A18` and bit `4` to `CHR A19`, whereas
//!    mappers `422` and `534` swap them (bit `5` to `A19`, bit `4` to `A18`).
//! 3. **Register lockout (`consensus` \[1]\[2]).** Setting bit `7` of `$6003`
//!    locks further writes to `$6000` and `$6003`; `$6001` and `$6002` remain
//!    writable.
//! 4. **Reset (`single-source (NESdev)` \[1]).** Console reset clears
//!    `$6000–$6003` to `$00` and clears the `MMC3` IRQ state.
//! 5. **Deferred variants (`U-3902`).** `422` submappers `2..=4`, `$6000`
//!    bit-5 (`b`) inversion for 4 MiB PRG halves, `$6001` `SL0`/single-screen
//!    control, and `$6003` `UNROM`/`ANROM` modes `8..=F` are recorded in
//!    `U-3902`.
//! 6. **Register storage.** `self.state.mmc3` holds the `MMC3` state;
//!    `regs.prg[0..3]` hold `$6000..=$6002`, and `regs.outer` holds `$6003`.
//!
//! # Known unknowns
//!
//! - `U-3902` (`docs/unknowns/U-3902-nes-ing022-outer-modes.md`): `$6000` `b`
//!   inversion, `$6001` `SL0`/single-screen bits, `$6003` modes `8..=F`, and
//!   `422` submappers `2..=4`.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — NES 2.0 Mapper 534 / 422 / 126**,
//!    <https://www.nesdev.org/wiki/NES_2.0_Mapper_534>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Mmc3Variants/MMC3_126.h:1-88`.

use super::super::mmc3::Mmc3Revision;
use super::{Mirroring, Registers, Tier2Board};

const LOCK_OUTER: u8 = 0x80;
const CHR_8K_MODE: u8 = 0x10;
const PRG_MODE_MASK: u8 = 0x03;

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.chr == [0; 8]
        && regs.select == 0
        && regs.mode == 0
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.rom_timer == 0
}

impl Tier2Board {
    pub(super) fn write_ing022(&mut self, addr: u16, value: u8) {
        if (0x6000..0x8000).contains(&addr) {
            if self.state.mmc3.ram_protect & 0x80 == 0 {
                return;
            }
            let reg = addr & 0x03;
            let locked = self.state.regs.outer & LOCK_OUTER != 0;
            if locked && matches!(reg, 0 | 3) {
                return;
            }
            match reg {
                0 => self.state.regs.prg[0] = value,
                1 => self.state.regs.prg[1] = value,
                2 => self.state.regs.prg[2] = value,
                _ => self.state.regs.outer = value,
            }
        } else if addr >= 0x8000 {
            let latch_value = if self.config.mapper == 534 && (addr & 0xe001) == 0xc000 {
                value ^ 0xff
            } else {
                value
            };
            self.state.mmc3.write_tier2(
                self.config.mirroring == Mirroring::FourScreen,
                addr,
                latch_value,
            );
        }
    }

    pub(super) fn observe_ing022(&mut self, addr14: u16) {
        self.state.mmc3.observe_a12(Mmc3Revision::Standard, addr14);
    }

    pub(super) fn ing022_prg_bank(&self, slot: usize, count: usize) -> usize {
        let ex0 = self.state.regs.prg[0];
        let ex3 = self.state.regs.outer;
        let inner_mask = ((!usize::from(ex0) >> 2) & 0x10) | 0x0f;
        let outer = ((usize::from(ex0) & (0x06 | usize::from((ex0 & 0x40) >> 6))) << 4)
            | ((usize::from(ex0) & 0x10) << 3);
        let bank = match ex3 & PRG_MODE_MASK {
            0 => outer | (self.state.mmc3.prg_bank(slot, count) & inner_mask),
            1 | 2 => {
                let base_slot = if self.state.mmc3.select & 0x40 != 0 {
                    2
                } else {
                    0
                };
                let base = outer | (self.state.mmc3.prg_bank(base_slot, count) & inner_mask);
                base + (slot & 1)
            }
            _ => {
                let base_slot = if self.state.mmc3.select & 0x40 != 0 {
                    2
                } else {
                    0
                };
                let base = outer | (self.state.mmc3.prg_bank(base_slot, count) & inner_mask);
                base + slot
            }
        };
        bank % count
    }

    pub(super) fn ing022_chr_bank(&self, slot: usize) -> usize {
        let ex0 = self.state.regs.prg[0];
        let ex2 = self.state.regs.prg[2];
        let ex3 = self.state.regs.outer;
        let a17 = ((!usize::from(ex0)) & 0x0080 & usize::from(ex2))
            | ((usize::from(ex0) << 4) & 0x0080 & usize::from(ex0));
        let high = if self.config.mapper == 126 {
            ((usize::from(ex0) << 3) & 0x0100) | ((usize::from(ex0) << 5) & 0x0200)
        } else {
            (usize::from(ex0) << 4) & 0x0300
        };
        let outer = a17 | high;
        if ex3 & CHR_8K_MODE != 0 {
            outer | ((usize::from(ex2) & 0x0f) << 3) | slot
        } else {
            let chr_mask = if ex0 & 0x80 != 0 { 0x7f } else { 0xff };
            outer | (usize::from(self.state.mmc3.chr_bank(slot)) & chr_mask)
        }
    }

    pub(super) const fn reset_ing022(&mut self) {
        self.state.regs.prg = [0; 3];
        self.state.regs.outer = 0;
    }
}
