// SPDX-License-Identifier: MPL-2.0
//! `UNL-EH8813A` address-and-data latch multicart board: NES 2.0 mapper `519`.
//!
//! # Used in
//!
//! Unlicensed Chinese multicart releases on the `UNL-EH8813A` PCB
//! (`tier2::Tier2Board`, `NESC` version 13 without layout changes).
//!
//! # Overview
//!
//! ```text
//! Mapper  PRG-ROM (16K/32K)  CHR-ROM (8K)    PRG-RAM  Nametables         Interrupt
//! 519     64–1024 KiB        32–1024 KiB     none     register (V / H)   none
//! ```
//!
//! Writes to `$8000–$FFFF` latch both address and data lines with no bus
//! conflicts and no IRQs \[1]\[2].
//!
//! # Register map (write-only, `$8000–$FFFF`)
//!
//! ```text
//! A~[1... ...L pDPP PPPP]  D~[MCCC CCCC]
//! L       addr bit 8:  1 = lock p, D, P, M, and outer CHR bits (6..2)
//! p       addr bit 7:  0 = NROM-256 (32 KiB, P bit 0 ignored),
//!                      1 = NROM-128 (16 KiB mirrored at $8000 and $C000)
//! D       addr bit 6:  1 = replace A3..A0 with DIP switch setting on reads
//! PPPPPP  addr bits 5..0: 16 KiB PRG-ROM bank
//! M       data bit 7:  nametable mirroring (0 = Vertical, 1 = Horizontal)
//! CCCCC   data bits 6..2: outer 32 KiB CHR-ROM bank (locked when L = 1)
//! CC      data bits 1..0: inner 8 KiB CHR-ROM bank (never locked)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Partial lock (`single-source (NESdev)` \[1], `U-3901`).** The
//!    `NESdev` wiki locks `p`, `D`, `P`, `M`, and CHR bits `6..2` when
//!    `addr & $0100 != 0` while leaving inner CHR bits `1..0` writable.
//!    `Mesen2` skips the entire write when `addr & $0100 != 0` \[2]. TopEmu
//!    follows `NESdev`.
//! 2. **Bank widths and mirroring (`single-source (NESdev)` \[1], `U-3901`).**
//!    `nes20db.xml` contains 256 KiB PRG-ROM dumps (`16` × 16 KiB banks) and
//!    both `H` and `V` mirroring flags. `Mesen2` masks PRG to 3 bits (`128`
//!    KiB), CHR to 4 bits (`128` KiB), and ignores mirroring bit `7` \[2].
//!    TopEmu follows `NESdev` (6-bit PRG, 7-bit CHR, bit-7 mirroring).
//! 3. **DIP switch mode (`consensus` \[1]\[2], `U-3901`).** When `D = 1`,
//!    CPU reads from `$8000–$FFFF` mask `A3..A0` and substitute the 4-bit
//!    DIP switch value (`0` in TopEmu, matching power-on default).
//! 4. **Power-on and reset (`consensus` \[1]\[2]).** Power-on and soft
//!    console reset clear all latch fields (`NROM-256`, bank `0`, DIP mode
//!    off, `Vertical` mirroring).
//! 5. **Register storage.** `regs.prg[0]` holds `PPPPPP` (`0..=63`),
//!    `regs.chr[0]` holds `CCCCCCC` (`0..=127`), `regs.mode` holds `p`
//!    (bit 0) and `D` (bit 1), and `regs.mirroring` tracks `M`.
//!
//! # Known unknowns
//!
//! - `U-3901` (`docs/unknowns/U-3901-nes-mapper-519-dip-and-lock.md`): DIP
//!   switch default and `NESdev` vs `Mesen2` differences on lock and bank
//!   widths.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — NES 2.0 Mapper 519**,
//!    <https://www.nesdev.org/wiki/NES_2.0_Mapper_519>.
//! 2. **`Mesen2`** (commit `b9fa69ddc6d0a331fb103fdb5eef6904305703c2`):
//!    `Core/NES/Mappers/Unlicensed/Eh8813A.h:1-56`.

use super::{Mirroring, Registers, Tier2Board, hv};

const LOCK_BIT: u16 = 0x0100;
const MODE_NROM128: u8 = 1;
const MODE_DIP_READ: u8 = 2;

pub(super) fn registers_valid(regs: &Registers) -> bool {
    regs.prg[0] <= 63
        && regs.prg[1..] == [0; 2]
        && regs.chr[0] <= 127
        && regs.chr[1..] == [0; 7]
        && regs.select == 0
        && regs.outer == 0
        && regs.mode <= (MODE_NROM128 | MODE_DIP_READ)
        && regs.ram_control == 0
        && regs.nametables == [0; 2]
        && regs.rom_timer == 0
        && (regs.mirroring == Mirroring::Vertical as u8
            || regs.mirroring == Mirroring::Horizontal as u8)
}

impl Tier2Board {
    pub(super) fn write_mapper519(&mut self, addr: u16, value: u8) {
        if addr < 0x8000 {
            return;
        }
        if addr & LOCK_BIT == 0 {
            self.state.regs.prg[0] = (addr & 0x3f) as u8;
            let nrom128 = if addr & 0x80 != 0 { MODE_NROM128 } else { 0 };
            let dip = if addr & 0x40 != 0 { MODE_DIP_READ } else { 0 };
            self.state.regs.mode = nrom128 | dip;
            self.state.regs.chr[0] = value & 0x7f;
            self.set_mirroring(hv(value & 0x80 != 0));
        } else {
            self.state.regs.chr[0] = (self.state.regs.chr[0] & 0x7c) | (value & 0x03);
        }
    }

    pub(super) const fn mapper519_prg_bank(&self, upper: bool) -> usize {
        let bank = self.state.regs.prg[0];
        if self.state.regs.mode & MODE_NROM128 != 0 {
            bank as usize
        } else {
            ((bank & 0xfe) | if upper { 1 } else { 0 }) as usize
        }
    }

    pub(super) const fn mapper519_read_addr(&self, addr: u16) -> u16 {
        if self.config.mapper == 519 && addr >= 0x8000 && self.state.regs.mode & MODE_DIP_READ != 0
        {
            addr & 0xfff0
        } else {
            addr
        }
    }

    pub(super) fn reset_mapper519(&mut self) {
        self.state.regs.prg[0] = 0;
        self.state.regs.chr[0] = 0;
        self.state.regs.mode = 0;
        self.set_mirroring(Mirroring::Vertical);
    }
}
