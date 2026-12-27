// SPDX-License-Identifier: MPL-2.0
//! Waixing `VRC4e` clone boards with mixed CHR-ROM and 2 KiB CHR-RAM:
//! iNES mappers `253` and `252`.
//!
//! # Used in
//!
//! Unlicensed Chinese RPG/strategy localizations on Waixing `VRC4e` clone PCBs
//! (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM (8K)    CHR-ROM (1K)   CHR-RAM         PRG-RAM  Nametables         Interrupt
//! 253     256 KiB (≤512)  512 KiB        2 KiB (pp 4–5)  8 KiB    register (V/H/1)   VRC4-like (÷114)
//! 252     256 KiB (≤512)  128 KiB (≤512) 2 KiB (pp 6–7)  8 KiB    register (V/H/1)   VRC4 (341/3 or cycle)
//! ```
//!
//! Both boards wire CPU `A2` and `A3` to the clone chip's `A0` and `A1`
//! inputs (the `VRC4e` pinout, mapper `23` submapper `2`), provide 8 KiB
//! battery-backed PRG-RAM at `$6000–$7FFF`, and have no bus conflicts \[1]\[2].
//!
//! # Register map
//!
//! ```text
//! $8000–$8FFF  W  PRG bank 0 at $8000–$9FFF (8 KiB)
//! $9000–$9FFF  W  Nametable mirroring (bits 1..0: 0=V, 1=H, 2=1A, 3=1B)
//! $A000–$AFFF  W  PRG bank 1 at $A000–$BFFF (8 KiB)
//! $B000–$EFFF  W  1 KiB CHR banks 0–7 (mask $F00C; `VRC4e` split low/high nibbles)
//!                   slot = ((((addr & $08) | (addr >> 8)) >> 3) + 2) & 7
//!                   addr & $04 == 0: low nibble (bits 3..0)
//!                   addr & $04 != 0: high nibble (bits 7..4 of low byte, plus bits 11..8 from value >> 4)
//! $F000        W  IRQ latch low nibble  (253 also acknowledges /IRQ)
//! $F004        W  IRQ latch high nibble (253 also acknowledges /IRQ)
//! $F008        W  IRQ control (bit 2: cycle mode on 252; bit 1: enable; bit 0: after-ack on 252)
//! $F00C        W  IRQ acknowledge (252 copies bit 0 to enable; 253 clears /IRQ)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Mixed 2 KiB CHR-RAM (`NESdev` \[1], `nes20db.xml`, `single-source`
//!    \[2]).** Mapper `253` maps 1 KiB CHR pages `4` and `5` to the 2 KiB
//!    CHR-RAM (`page & 1`) unless `force_chr_rom` is set. Mapper `252` maps
//!    1 KiB CHR pages `6` and `7` to the 2 KiB CHR-RAM (`page & 1`) \[1].
//!    (`Mesen2`'s `Waixing252.h` \[3] maps CHR as writable without separate
//!    CHR-RAM; see `U-3497`.)
//! 2. **CHR-ROM override latch on mapper `253` (`single-source (Mesen2)`
//!    \[2]).** When a CHR write updates slot `0` so that its low byte becomes
//!    `$88`, `force_chr_rom` is set (pages `4` and `5` read CHR-ROM); when it
//!    becomes `$C8`, `force_chr_rom` is cleared.
//! 3. **PRG fixed banks (`consensus` \[1]\[2]\[3]).** `$C000–$DFFF` and
//!    `$E000–$FFFF` stay fixed to the second-to-last and last 8 KiB banks.
//! 4. **IRQ counter (`single-source (Mesen2)` \[2]\[3]).**
//!    - Mapper `253` counts up by 1 every 114 `M2` cycles while enabled; on
//!      `$FF -> $00` it reloads from the latch and asserts `/IRQ`. `$F000`,
//!      `$F004`, `$F008`, and `$F00C` acknowledge `/IRQ`.
//!    - Mapper `252` uses the standard `VRC4` prescaler (`341`, decrementing
//!      by `3` per `M2` cycle and adding `341` on `<= 0`) or direct CPU-cycle
//!      mode (`control & 4 != 0`), with `enable_after_ack` (`control & 1`).
//! 5. **Address decode (`single-source` \[1]\[2]\[3]).** Decoding full
//!    `VRC4e` windows (`$8000–$8FFF`, `$9000–$9FFF`, `$A000–$AFFF`,
//!    `$B000–$EFFF` masked `$F00C`, `$F000–$F00C` masked `$F00C`) covers both
//!    the exact addresses in `Mesen2` (`$8010`, `$9400`, `$A010`) and standard
//!    `VRC4e` mirrors (`U-3497`).
//! 6. **Power-on and reset (`TopEmu policy`).** Registers start at `0`
//!    (`Vertical` mirroring, `force_chr_rom = false`). Soft console reset
//!    clears the IRQ counter/prescaler while preserving bank latches,
//!    mirroring, and `force_chr_rom`.
//! 7. **Register storage.** `regs.prg[0..2]` holds the two 8 KiB PRG banks,
//!    `regs.chr[0..8]` holds the low byte of each 1 KiB CHR bank,
//!    `regs.rom_timer` packs the eight 4-bit high CHR nibbles (slot `i` in
//!    bits `4*i..4*i+4`), `regs.mode` bit 0 holds `force_chr_rom` (mapper
//!    `253` only), and `regs.mirroring` holds the `Mirroring` discriminant.
//!
//! # Known unknowns
//!
//! - `U-3497` (`docs/unknowns/U-3497-nes-waixing-vrc4-variants.md`): CHR-RAM
//!   override latch and IRQ/decode differences between mappers `252` and
//!   `253` across references.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 253**,
//!    <https://www.nesdev.org/wiki/INES_Mapper_253>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Waixing/Mapper253.h:1-133`.
//! 3. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Waixing/Waixing252.h:1-72`.

use super::{KIB, Mirroring, Registers, Tier2Board};

const FORCE_CHR_ROM: u8 = 1;

pub(super) fn registers_valid(regs: &Registers, mapper: u16) -> bool {
    regs.prg[2] == 0
        && regs.select == 0
        && regs.outer == 0
        && regs.nametables == [0; 2]
        && regs.ram_control == 0
        && regs.mode <= u8::from(mapper == 253)
        && regs.mirroring != Mirroring::FourScreen as u8
        && regs.mirroring <= Mirroring::OneScreenHigh as u8
}

impl Tier2Board {
    pub(super) fn write_waixing_vrc4(&mut self, addr: u16, value: u8) {
        match addr & 0xf000 {
            0x8000 => self.state.regs.prg[0] = value,
            0x9000 => {
                let mirroring = match value & 3 {
                    0 => Mirroring::Vertical,
                    1 => Mirroring::Horizontal,
                    2 => Mirroring::OneScreenLow,
                    _ => Mirroring::OneScreenHigh,
                };
                self.set_mirroring(mirroring);
            }
            0xa000 => self.state.regs.prg[1] = value,
            0xb000..=0xe000 => {
                let slot = usize::from((((addr & 0x08) | (addr >> 8)) >> 3).wrapping_add(2) & 7);
                let high = addr & 0x04 != 0;
                let shift = if high { 4 } else { 0 };
                let low = (self.state.regs.chr[slot] & (0xf0 >> shift)) | ((value & 0x0f) << shift);
                self.state.regs.chr[slot] = low;
                if self.config.mapper == 253 && slot == 0 {
                    if low == 0xc8 {
                        self.state.regs.mode &= !FORCE_CHR_ROM;
                    } else if low == 0x88 {
                        self.state.regs.mode |= FORCE_CHR_ROM;
                    }
                }
                if high {
                    let nib_shift = slot * 4;
                    let mask = 0x0fu32 << nib_shift;
                    self.state.regs.rom_timer =
                        (self.state.regs.rom_timer & !mask) | (u32::from(value >> 4) << nib_shift);
                }
            }
            0xf000 => {
                let is_252 = self.config.mapper == 252;
                match addr & 0x0c {
                    0x00 => self.state.irq.vrc4_latch_nibble(value, false, !is_252),
                    0x04 => self.state.irq.vrc4_latch_nibble(value, true, !is_252),
                    0x08 => self.state.irq.vrc4_control(value, self.config.mapper),
                    _ => self.state.irq.vrc4_ack(is_252),
                }
            }
            _ => {}
        }
    }

    pub(super) fn waixing_vrc4_chr_location(&self, slot: usize) -> Option<(bool, usize)> {
        let low = self.state.regs.chr[slot];
        let high = (self.state.regs.rom_timer >> (slot * 4)) & 0x0f;
        let page = usize::from(low) | (usize::try_from(high).ok()? << 8);
        let is_ram = match self.config.mapper {
            253 => (low == 4 || low == 5) && (self.state.regs.mode & FORCE_CHR_ROM == 0),
            _ => low == 6 || low == 7,
        };
        if is_ram {
            let len = self.config.chr_ram;
            return (len != 0).then(|| (true, ((page & 1) * KIB) % len));
        }
        let len = self.chr.len();
        (len != 0).then(|| (false, (page * KIB) % len))
    }
}
