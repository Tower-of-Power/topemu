// SPDX-License-Identifier: MPL-2.0
//! `8025` enhanced `MMC3`: iNES mapper `176`, submappers 0 to 5.
//!
//! # Overview
//!
//! The chip set is an `MMC3` with outer bank registers at `$5000-$5FFF`. It can
//! also bank like `NROM`, `UNROM` and `CNROM`. The `MMC3` part (banks and the
//! IRQ counter clocked by PPU `A12`) is the one of the `mmc3` module. There are
//! no bus conflicts.
//!
//! ```text
//! Sub  Boards             Extended  PRG bits  Upper PRG bits        Other
//! 0    LP-8002KB SFC-12B  no        6         none                  CHR-ROM and CHR-RAM
//! 1    FK-xxx, BS-xxx     yes       8         none                  CNROM latch
//! 2    FS005, FS006       yes       6         mode and CHR base     $A001 RAM register
//! 3    JX9003B            no        8         $5xx5; CHR in $5xx6
//! 4    not known          no        6         CHR base bit 7
//! 5    HST-162            no        6         $4800
//! ```
//!
//! "PRG bits" is the number of bits that an `MMC3` PRG bank register has.
//!
//! # Register map
//!
//! The outer registers answer at `$5000-$5FFF` when the address bit chosen by a
//! solder pad is 1. TopEmu models pad setting 0, which is address bit 4. The low
//! bits of the address select the register: three on submapper 3, two on the
//! others.
//!
//! ```text
//! $5010 mode    PCTm PMMM
//!   MMM  0 MMC3, whole outer bank          3 NROM-128
//!        1 MMC3, 256 KiB outer bank        4 NROM-256
//!        2 MMC3, 128 KiB outer bank        5 UNROM
//!   m    outer CHR bank: 0 = 256 KiB, 1 = 128 KiB (CNROM: 32 or 16 KiB)
//!   T    submappers 0 and 1: 1 = CHR-RAM, when the board has both types
//!        submapper 1 with C = 1: 1 = no CNROM latch
//!   C    1 = CHR A10-A12 come from the PPU
//!   PP   submapper 2: PRG A22 (bit 7) and A21 (bit 3)
//! $5011 PRG base     .PPP PPPP   PRG A20-A14 (submapper 5: A18-A14)
//! $5012 CHR base     CCCC CCCC   CHR A20-A13
//!                    submapper 2: also PRG A24-A23 (bits 7-6), A25 (bit 5)
//!                    submapper 4: also PRG A21 (bit 7)
//! $5013 extended     .... ..E.   submappers 1 and 2
//! $5015 PRG base     .... PPPP   submapper 3: PRG A24-A21
//! $5016 CHR base     .... CCCC   submapper 3: CHR A24-A21
//! $4800 PRG base     ..PP PPPP   submapper 5, mask $F800: PRG A24-A19
//!
//! $8000-$FFFF        mask $E003: the MMC3 registers
//! $8000 extended     CP.. RRRR   four more registers (hex):
//!        8  8 KiB PRG at $C000      A  1 KiB CHR at $0400
//!        9  8 KiB PRG at $E000      B  1 KiB CHR at $0C00
//!        0 and 1 then select 1 KiB at $0000 and $0800
//! $A000              .... ..MM   vertical, horizontal; submapper 2 with F = 1:
//!                                2 and 3 are one-screen page 0 and 1
//! $A001 submapper 2  RFE. SCWW
//!        F   1 = this layout; 0 = the MMC3 register
//!        R   PRG-RAM enable
//!        E   1 = outer registers at $5000-$5FFF
//!            0 = PRG-RAM there: the second half of 8 KiB bank 2
//!        C   1 = the first 8 KiB of CHR space are CHR-RAM
//!        WW  8 KiB PRG-RAM bank at $6000
//! $8000-$FFFF        any address: the UNROM and CNROM latch
//! ```
//!
//! All facts above are `single-source` \[1].
//!
//! # Behaviour and quirks
//!
//! 1. **`MMC3` address mask.** The chip decodes `A1`, so it ignores a write to
//!    `$9FFF` or `$8002`. The reference reports a hardware test. The `UNROM` and
//!    `CNROM` latch still takes such a write.
//! 2. **Fixed banks.** They are `$FE` and `$FF`. With 6 PRG bits they become
//!    `$3E` and `$3F`. Submappers 1 and 3 thus start at the end of the first
//!    2 MiB, and the others at the end of the first 512 KiB.
//! 3. **Extended mode** ignores the PRG mode and uses the whole outer bank.
//! 4. **Swapped select values.** On submapper 2 a write of `$46` to `$8000`
//!    selects register 7, and `$47` selects register 6. The reference only says
//!    "swapped"; that no other value is affected is `TopEmu policy` (`U-3480`).
//! 5. **Power-on.** Registers 0 to 7 hold `00 02 04 05 06 07 00 01` and registers
//!    8 to B hold `FE FF FF FF` (hex). All others hold 0 \[1].
//!
//! `TopEmu policy`, where the reference is silent:
//!
//! 6. Both latches are one register, which every write to `$8000-$FFFF` loads.
//! 7. PRG modes 6 and 7, "never used", act as mode 0.
//! 8. Extended register numbers `C` to `F` select nothing.
//! 9. `C` of `$A001` applies to the CHR address after the outer bank.
//! 10. `R` of `$A001` also controls the PRG-RAM at `$5000`.
//! 11. A console reset does not change a register.
//!
//! Register storage. `chr[0..3]`: `$5010` to `$5012`. `chr[3]`: `$5013`.
//! `chr[4]`: `$5015` or `$4800`. `chr[5]`: `$5016`. `prg[0]`, `prg[1]`, `chr[6]`
//! and `chr[7]`: extended registers 8, 9, A and B. `prg[2]`: the latch.
//! `outer`: the bits of `MMC3` registers 6, 7, 0 and 1 that an `MMC3` does not
//! have. `select`: bit 3 of the register number. `mode`: `$A000`.
//! `ram_control`: `$A001` of submapper 2.
//!
//! # Loader rules (`TopEmu policy`)
//!
//! An iNES 1.0 image is submapper 0 with 8 KiB of PRG-RAM. Boards without
//! CHR-ROM can have 8, 32, 128 or 256 KiB of CHR-RAM, others 8 KiB or none.
//! Submapper 2 can have 32 KiB of PRG-RAM, the others 8 KiB.
//!
//! # Known unknowns
//!
//! - `U-3480`: which select values submapper 2 swaps.
//! - `U-3481`: the points below.
//! - Pad settings 1 to 7 move the outer registers to address bits 5 to 11. An
//!   image cannot state the setting, and some multicarts show their menu only
//!   with a setting other than 0.
//! - Items 6 to 11 above, and whether the decoder needs the pad address bit to
//!   be 1 (the reference gives only the masks).
//! - Bit 3 of `$A001` on submapper 2 has no known function.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 176, <https://www.nesdev.org/wiki/INES_Mapper_176> (revision `24008`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the reference above only.
//! No emulator source was opened.

use super::{KIB, Mirroring, Tier2Board, Tier2State, one_screen};

/// Power-on values of `MMC3` registers 0 to 7.
pub(super) const COLD_BANKS: [u8; 8] = [0, 2, 4, 5, 6, 7, 0, 1];
const EXTENDED: u8 = 2;
/// `$A001` of submapper 2: the RAM layout is active.
const RAM_LAYOUT: u8 = 0x20;
const OUTER_ENABLE: u8 = 0x40;

impl Tier2State {
    /// Jncota wires the FS005 controller to a different CHR pinout.
    const fn variant_8025(&self) -> u8 {
        if self.mapper == 523 {
            2
        } else {
            self.submapper
        }
    }

    /// Power-on values of the registers that an `MMC3` does not have.
    pub(super) const fn cold_8025(&mut self) {
        self.mmc3.banks = COLD_BANKS;
        self.regs.prg = [0xfe, 0xff, 0];
        self.regs.chr = [0, 0, 0, 0, 0, 0, 0xff, 0xff];
    }

    pub(super) fn valid_8025(&self) -> bool {
        let regs = &self.regs;
        let variant = self.variant_8025();
        let extended = matches!(variant, 1 | 2);
        let (high_prg, high_chr) = match variant {
            3 => (15, 15),
            5 => (63, 0),
            _ => (0, 0),
        };
        let mut cold = Self::cold();
        cold.cold_8025();
        let mut rest = *regs;
        rest.chr[..6].fill(0);
        rest.prg[2] = 0;
        rest.outer = 0;
        rest.select = 0;
        rest.mode = 0;
        rest.ram_control = 0;
        if extended {
            rest.prg = cold.regs.prg;
            rest.chr = cold.regs.chr;
        }
        if self.mapper == 523 {
            if regs.mode != 0
                || regs.mirroring != self.mmc3.mirroring
                || self.mmc3.mirroring == Mirroring::FourScreen as u8
                || regs.ram_control & 0xc0 != self.mmc3.ram_protect
            {
                return false;
            }
            cold.regs.mirroring = regs.mirroring;
        }
        rest == cold.regs
            && regs.chr[1] <= 0x7f
            && (regs.chr[3] == 0 || (extended && regs.chr[3] == EXTENDED))
            && regs.chr[4] <= high_prg
            && regs.chr[5] <= high_chr
            && regs.outer <= 0x3f
            && regs.select & !8 == 0
            && regs.mode <= 3
            && (regs.ram_control == 0 || variant == 2)
            && self.mmc3.valid_tier2()
    }
}

impl Tier2Board {
    /// `$A001` of submapper 2 while its RAM layout is active.
    const fn ram_layout_8025(&self) -> Option<u8> {
        let control = self.state.regs.ram_control;
        if control & RAM_LAYOUT != 0 {
            Some(control)
        } else {
            None
        }
    }

    const fn extended_8025(&self) -> bool {
        self.state.regs.chr[3] != 0
    }

    pub(super) fn write_8025(&mut self, addr: u16, value: u8) {
        let submapper = self.state.variant_8025();
        if addr >= 0x8000 {
            self.state.regs.prg[2] = value;
            if addr & 2 == 0 {
                self.write_8025_mmc3(addr & 0xe001, value);
            }
            return;
        }
        if submapper == 5 && addr & 0xf800 == 0x4800 {
            self.state.regs.chr[4] = value & 0x3f;
        }
        if addr & 0xf010 != 0x5010
            || self
                .ram_layout_8025()
                .is_some_and(|control| control & OUTER_ENABLE == 0)
        {
            return;
        }
        let regs = &mut self.state.regs;
        match (submapper, addr & if submapper == 3 { 7 } else { 3 }) {
            (_, 0) => regs.chr[0] = value,
            (_, 1) => regs.chr[1] = value & 0x7f,
            (_, 2) => regs.chr[2] = value,
            (1 | 2, 3) => regs.chr[3] = value & EXTENDED,
            (3, 5) => regs.chr[4] = value & 15,
            (3, 6) => regs.chr[5] = value & 15,
            _ => {}
        }
    }

    fn write_8025_mmc3(&mut self, addr: u16, value: u8) {
        if addr == 0xa000 && self.config.mapper == 523 {
            return;
        }
        let extended = self.extended_8025();
        let variant = self.state.variant_8025();
        let regs = &mut self.state.regs;
        match addr {
            0x8000 => {
                let value = match (variant, value) {
                    (2, 0x46) => 0x47,
                    (2, 0x47) => 0x46,
                    _ => value,
                };
                regs.select = value & 8;
                self.state.mmc3.write_tier2(false, addr, value);
            }
            0x8001 => {
                let index = self.state.mmc3.select & 7;
                if extended && regs.select != 0 {
                    match index {
                        0 | 1 => regs.prg[usize::from(index)] = value,
                        2 | 3 => regs.chr[usize::from(index) + 4] = value,
                        _ => {}
                    }
                    return;
                }
                let (shift, mask, bits) = match index {
                    6 => (0, 3, value >> 6),
                    7 => (2, 3, value >> 6),
                    0 => (4, 1, value & 1),
                    1 => (5, 1, value & 1),
                    _ => (0, 0, 0),
                };
                regs.outer = (regs.outer & !(mask << shift)) | (bits << shift);
                self.state.mmc3.write_tier2(false, addr, value);
            }
            _ => {
                if addr == 0xa000 {
                    regs.mode = value & 3;
                }
                if addr == 0xa001 && variant == 2 {
                    regs.ram_control = value;
                }
                self.state.mmc3.write_tier2(false, addr, value);
            }
        }
    }

    pub(super) fn mirroring_8025(&self) -> Mirroring {
        let mode = self.state.regs.mode;
        if mode & 2 != 0 && self.ram_layout_8025().is_some() {
            one_screen(mode & 1 != 0)
        } else if mode & 1 != 0 {
            Mirroring::Horizontal
        } else {
            Mirroring::Vertical
        }
    }

    pub(super) fn ram_offset_8025(&self, addr: u16, write: bool) -> Option<usize> {
        let offset = if let Some(control) = self.ram_layout_8025() {
            let enabled = control & 0x80 != 0;
            match addr {
                0x6000..=0x7fff if enabled => {
                    usize::from(control & 3) * 8 * KIB + usize::from(addr - 0x6000)
                }
                0x5000..=0x5fff if enabled && control & OUTER_ENABLE == 0 => {
                    20 * KIB + usize::from(addr - 0x5000)
                }
                _ => return None,
            }
        } else if (0x6000..0x8000).contains(&addr) && self.state.mmc3.tier2_ram_enabled(write) {
            usize::from(addr - 0x6000)
        } else {
            return None;
        };
        (self.config.prg_ram != 0).then(|| offset % self.config.prg_ram)
    }

    /// PRG address lines above the seven bits of the base register, as part of
    /// an 8 KiB bank number.
    fn upper_prg_8025(&self) -> usize {
        let chr = self.state.regs.chr.map(usize::from);
        match self.state.variant_8025() {
            2 => {
                (((chr[0] >> 3) & 1) << 8)
                    | ((chr[0] >> 7) << 9)
                    | ((chr[2] >> 6) << 10)
                    | (((chr[2] >> 5) & 1) << 12)
            }
            3 => chr[4] << 8,
            4 => (chr[2] >> 7) << 8,
            5 => chr[4] << 6,
            _ => 0,
        }
    }

    /// Bank number of an `MMC3` PRG window, before the outer bank applies.
    fn inner_prg_8025(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        let banks = &self.state.mmc3.banks;
        let swap = self.state.mmc3.select & 0x40 != 0 && slot & 1 == 0;
        let bank = match slot ^ if swap { 2 } else { 0 } {
            0 => banks[6] | ((regs.outer & 3) << 6),
            1 => banks[7] | ((regs.outer & 0x0c) << 4),
            2 if self.extended_8025() => regs.prg[0],
            2 => 0xfe,
            _ if self.extended_8025() => regs.prg[1],
            _ => 0xff,
        };
        usize::from(bank)
    }

    const fn prg_mode_8025(&self) -> u8 {
        let mode = self.state.regs.chr[0] & 7;
        if self.extended_8025() || mode > 5 {
            0
        } else {
            mode
        }
    }

    pub(super) fn prg_offset_8025(&self, addr: u16) -> usize {
        let regs = &self.state.regs;
        let submapper = self.state.variant_8025();
        let slot = usize::from((addr >> 13) & 3);
        let base = usize::from(regs.chr[1] & if submapper == 5 { 0x1f } else { 0x7f });
        let mmc3 = |mask: usize| ((base * 2) & !mask) | (self.inner_prg_8025(slot) & mask);
        let bank = match self.prg_mode_8025() {
            1 => mmc3(0x1f),
            2 => mmc3(0x0f),
            3 => base * 2 + (slot & 1),
            4 => (base & !1) * 2 + slot,
            5 => {
                let inner = if slot < 2 {
                    usize::from(regs.prg[2] & 7)
                } else {
                    7
                };
                ((base & !7) | inner) * 2 + (slot & 1)
            }
            _ if matches!(submapper, 1 | 3) => mmc3(0xff),
            _ => mmc3(0x3f),
        };
        let bank = bank | self.upper_prg_8025();
        (bank * 8 * KIB + usize::from(addr & 0x1fff)) % self.prg.len()
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn prg_fixed_8025(&self) -> [bool; 4] {
        let swap = self.state.mmc3.select & 0x40 != 0;
        match self.prg_mode_8025() {
            _ if self.extended_8025() => [false; 4],
            3 | 4 => [false; 4],
            5 => [false, false, true, true],
            _ => [swap, false, !swap, true],
        }
    }

    /// CHR chip (`true` for RAM) and offset behind a 1 KiB pattern-table slot.
    pub(super) fn chr_location_8025(&self, slot: usize) -> Option<(bool, usize)> {
        let regs = &self.state.regs;
        let submapper = self.state.variant_8025();
        let mode = regs.chr[0];
        let base = usize::from(regs.chr[2]);
        // Jncota grounds the chip's A10 input. The ROM sees PPU A10
        // directly, with all eight chip outputs shifted up one pin.
        let chip_slot = if self.config.mapper == 523 {
            slot & !1
        } else {
            slot
        };
        let small = mode & 0x10 != 0;
        let bank = if mode & 0x40 == 0 {
            let inner = usize::from(self.inner_chr_8025(chip_slot));
            let mask = if small { 0x7f } else { 0xff };
            ((base * 8) & !mask) | (inner & mask)
        } else {
            let mask = match (submapper == 1 && mode & 0x20 == 0, small) {
                (false, _) => 0,
                (true, false) => 3,
                (true, true) => 1,
            };
            ((base & !mask) | (usize::from(regs.prg[2]) & mask)) * 8 + chip_slot
        };
        if self.config.mapper == 523 {
            let page = ((bank & 0xff) << 1) | (slot & 1);
            return Some((false, page * KIB));
        }
        let bank = bank | (usize::from(regs.chr[5]) << 11);
        let ram = self.chr.is_empty()
            || (self.config.chr_ram != 0
                && match submapper {
                    0 | 1 => mode & 0x20 != 0,
                    2 => {
                        bank < 8
                            && self
                                .ram_layout_8025()
                                .is_some_and(|control| control & 4 != 0)
                    }
                    _ => false,
                });
        let len = if ram {
            self.config.chr_ram
        } else {
            self.chr.len()
        };
        (len != 0).then(|| (ram, (bank * KIB) % len))
    }

    fn inner_chr_8025(&self, slot: usize) -> u8 {
        let regs = &self.state.regs;
        let mmc3 = &self.state.mmc3;
        if !self.extended_8025() {
            return mmc3.chr_bank(slot);
        }
        match slot ^ usize::from((mmc3.select & 0x80) >> 5) {
            0 => mmc3.banks[0] | ((regs.outer >> 4) & 1),
            1 => regs.chr[6],
            2 => mmc3.banks[1] | ((regs.outer >> 5) & 1),
            3 => regs.chr[7],
            slot => mmc3.banks[slot - 2],
        }
    }
}
