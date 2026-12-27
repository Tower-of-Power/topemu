// SPDX-License-Identifier: MPL-2.0
//! Boards that add banking logic to an `MMC3` clone: iNES mappers `121`
//! (Kasheng `A9711` and `A9713`), `195` (Waixing `FS303`) and `199` (Waixing
//! `FS309`).
//!
//! # Overview
//!
//! The `MMC3` part (banks, mirroring and the IRQ counter clocked by PPU `A12`)
//! is the one of the `mmc3` module. None of the boards has bus conflicts.
//!
//! ```text
//! Mapper  PRG-ROM  CHR-ROM  CHR-RAM  PRG-RAM           Addition to the MMC3
//! 121     512 KiB  512 KiB  none     none              PRG overrides, read-back array, outer bank
//! 195     512 KiB  256 KiB  8 KiB    8 KiB             CHR-RAM window chosen by writes to CHR-ROM
//! 199     1 MiB    none     8 KiB    8 KiB or 32 KiB   one more PRG bit, flat CHR-RAM, RAM at $5000
//! ```
//!
//! # Register map
//!
//! ```text
//! 121  $5000-$5FFF W  .... ..II   index of the read-back array
//!      $5000-$5FFF R  83 83 42 00 (hex), the byte at that index
//!      $5180       W  M... ....   mask $F180, 512 KiB PRG boards only:
//!                                 outer 256 KiB bank of PRG-ROM and CHR-ROM
//!      $8001       W  mask $E003: the MMC3 data write, and also the
//!                     protection value V = data bits 0-5 in reverse order
//!      $8003       W  mask $E003: the MMC3 bank select write, and also the
//!                     protection index = data bits 0-5
//!
//! Index (hex)        Effect
//! 26                 V is the 8 KiB bank at $E000, now and on each $8001 write
//! 28                 the same for $C000
//! 2A                 the same for $A000
//! 2C                 V is the bank at $E000, unless V is 0
//! 20 29 2B 3C 3F     V is the bank at $E000
//! 2F                 nothing
//! any other          the MMC3 selects all banks again
//!
//! 195  PPU write to a CHR bank with bit 7 set: bank number 1Z.D L.L.
//!      Z L L (bits 6, 3, 1)   1 KiB CHR banks that are RAM (hex)
//!      0 0 0                  28-2B     (power-on)
//!      0 0 1                  00-03
//!      0 1 0                  4C-4F
//!      0 1 1                  64-67
//!      1 0 0                  46-47
//!      1 0 1                  7C-7D
//!      1 1 0                  0A-0B
//!      1 1 1, or D = 1        none
//!
//! 199  $5000-$7FFF    12 KiB of PRG-RAM
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Protection writes of mapper `121` reach the `MMC3` too
//!    (`single-source` \[1]).** A write to `$8003` also selects an `MMC3` bank
//!    register, and `$8001` always writes the selected one.
//! 2. **Outer bank of mapper `121`.** The register exists on the `A9713`, which
//!    carries 512 KiB of PRG-ROM \[1], so the PRG-ROM size selects it. It holds
//!    for the overridden banks as well (`TopEmu policy`). The write also loads
//!    the array index, because both decodes match (`TopEmu policy`).
//! 3. **512 KiB of CHR-ROM on the `A9711`.** PPU `A12` drives CHR `A18`
//!    directly: the left pattern table uses the first half of the ROM and the
//!    right one the second, whatever the `MMC3` does (`single-source` \[1]).
//! 4. **CHR-RAM of mapper `195` (`single-source` \[2]).** The chip has 32 KiB,
//!    but only 8 KiB are connected, by CHR `A10` to `A12`. The low three bits of
//!    the bank number thus select the page, so banks `$28` and `$00` are the
//!    same page and `$4C` is not.
//! 5. **PRG banks of mapper `199` (`single-source` \[3]).** The clone drives
//!    more PRG lines than an `MMC3`. TopEmu keeps seven bits, enough for the
//!    1 MiB of the largest known cartridge.
//! 6. **CHR-RAM of mapper `199` (`single-source` \[3]).** It is not banked, and
//!    games leave the `MMC3` CHR registers in an order that is not flat.
//! 7. **PRG-RAM.** Mapper `195` follows the `MMC3` RAM register `$A001`. On
//!    mapper `199` TopEmu keeps the RAM readable and writable at all times
//!    (`TopEmu policy`, `U-3479`). `$6000` is the start of the chip and
//!    `$5000` its third 4 KiB page. An 8 KiB chip does not answer at `$5000`.
//! 8. **Power-on and reset (`TopEmu policy`).** The added registers start at 0,
//!    except the `195` latch, whose power-on value is `$80` \[2]. A console
//!    reset does not change them.
//!
//! Register storage. `121`: `prg` holds the overridden banks of `$A000`,
//! `$C000` and `$E000`, `ram_control` one valid bit for each, `select` the array
//! index, `mode` the protection index, `chr[0]` the value `V` and `outer` the
//! outer bank. `195`: `outer` holds the CHR bank number of the last select
//! write. `199`: `outer` holds PRG bit 6 of `MMC3` registers 6 and 7.
//!
//! # Loader rules (`TopEmu policy`)
//!
//! An iNES 1.0 header cannot state the RAM of these boards. Mapper `195` then
//! gets 8 KiB of CHR-RAM and 8 KiB of PRG-RAM, and mapper `199` gets 32 KiB of
//! PRG-RAM. The battery flag decides whether the PRG-RAM is saved.
//!
//! # Known unknowns
//!
//! - `U-3479`: the wiring and the write protection of the PRG-RAM of `199`.
//! - A variant of mapper `195` has 4 KiB more RAM at `$5000–$5FFF` \[2]. An
//!   image that declares it is refused.
//! - Page 1 reports a claim of a second read-back array on mapper `121`,
//!   selected by address bit 8. It is not modelled.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 121, <https://www.nesdev.org/wiki/INES_Mapper_121> (revision `23905`).
//! 2. `NESdev` Wiki, iNES Mapper 195, <https://www.nesdev.org/wiki/INES_Mapper_195> (revision `23952`).
//! 3. `NESdev` Wiki, iNES Mapper 199, <https://www.nesdev.org/wiki/INES_Mapper_199> (revision `23199`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened. Reference 1 links to one for the claim about
//! the second array; the link was not followed.

use super::{KIB, Tier2Board, Tier2State};

/// Contents of the read-back array of mapper `121`.
const READ_BACK: [u8; 4] = [0x83, 0x83, 0x42, 0x00];
/// Significant bits of the CHR bank number latched on FS303 and FS306.
const SELECT_MASK: u8 = 0xda;
const ROM_ONLY: u8 = 0x10;
pub(super) const fn valid_ram_selector(value: u8) -> bool {
    value & !SELECT_MASK == 0 && value & 0x80 != 0
}

/// Power-on latch of mappers 195 and 544.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const WAIXING_POWER_ON: u8 = 0x80;

const fn reverse6(value: u8) -> u8 {
    value.reverse_bits() >> 2
}

impl Tier2State {
    pub(super) fn valid_mmc3_board(&self) -> bool {
        let mut rest = self.regs;
        rest.outer = 0;
        let own = match self.mapper {
            121 => {
                let regs = &self.regs;
                rest.prg = [0; 3];
                rest.chr[0] = 0;
                rest.select = 0;
                rest.mode = 0;
                rest.ram_control = 0;
                let banks = regs.prg.iter().enumerate().all(|(index, &bank)| {
                    bank <= 63 && (bank == 0 || regs.ram_control & (1 << index) != 0)
                });
                banks
                    && regs.chr[0] <= 63
                    && regs.select <= 3
                    && regs.mode <= 63
                    && regs.ram_control <= 7
                    && regs.outer <= 1
            }
            195 => valid_ram_selector(self.regs.outer),
            _ => self.regs.outer <= 3,
        };
        own && self.mmc3.valid_tier2() && rest == Self::cold().regs
    }
}

impl Tier2Board {
    pub(super) fn write_mmc3_board(&mut self, addr: u16, value: u8) {
        match self.config.mapper {
            121 => self.write_kasheng(addr, value),
            198 | 199 if addr >= 0x8000 => {
                if addr & 0xe001 == 0x8001 && self.state.mmc3.select & 6 == 6 {
                    let index = self.state.mmc3.select & 1;
                    let regs = &mut self.state.regs;
                    regs.outer = (regs.outer & !(1 << index)) | (((value >> 6) & 1) << index);
                }
                self.state.mmc3.write_tier2(false, addr, value);
            }
            _ if addr >= 0x8000 => self.state.mmc3.write_tier2(false, addr, value),
            _ => {}
        }
    }

    fn write_kasheng(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        if (0x5000..0x6000).contains(&addr) {
            regs.select = value & 3;
            if addr & 0xf180 == 0x5180 && self.prg.len() > 256 * KIB {
                regs.outer = value >> 7;
            }
            return;
        }
        if addr < 0x8000 {
            return;
        }
        match addr & 0xe003 {
            0x8001 => {
                regs.chr[0] = reverse6(value);
                if matches!(regs.mode, 0x26 | 0x28 | 0x2a) {
                    self.apply_protection();
                }
                self.state.mmc3.write_tier2(false, 0x8001, value);
            }
            0x8003 => {
                regs.mode = value & 0x3f;
                self.apply_protection();
                self.state.mmc3.write_tier2(false, 0x8000, value);
            }
            _ => self.state.mmc3.write_tier2(false, addr, value),
        }
    }

    /// Use the protection value as the protection index says.
    fn apply_protection(&mut self) {
        let regs = &mut self.state.regs;
        let bank = regs.chr[0];
        let window = match regs.mode {
            0x2a => 0,
            0x28 => 1,
            0x26 | 0x20 | 0x29 | 0x2b | 0x3c | 0x3f => 2,
            0x2c if bank != 0 => 2,
            0x2c | 0x2f => return,
            _ => {
                regs.prg = [0; 3];
                regs.ram_control = 0;
                return;
            }
        };
        regs.prg[window] = bank;
        regs.ram_control |= 1 << window;
    }

    /// Read-back array of mapper `121`.
    pub(super) fn kasheng_read_back(&self, addr: u16) -> Option<u8> {
        (self.config.mapper == 121 && (0x5000..0x6000).contains(&addr))
            .then(|| READ_BACK[usize::from(self.state.regs.select & 3)])
    }

    /// 8 KiB PRG bank at `$8000 + slot * $2000`.
    pub(super) fn mmc3_board_prg_bank(&self, slot: usize, count: usize) -> usize {
        let regs = &self.state.regs;
        let mmc3 = &self.state.mmc3;
        match self.config.mapper {
            121 => {
                let bank = if slot != 0 && regs.ram_control & (1 << (slot - 1)) != 0 {
                    usize::from(regs.prg[slot - 1])
                } else {
                    mmc3.prg_bank(slot, 32)
                };
                (bank & 31) | (usize::from(regs.outer) << 5)
            }
            198 | 199 => {
                let swap = mmc3.select & 0x40 != 0;
                match (slot, swap) {
                    (0, false) | (2, true) => {
                        usize::from(mmc3.banks[6]) | (usize::from(regs.outer & 1) << 6)
                    }
                    (1, _) => usize::from(mmc3.banks[7]) | (usize::from(regs.outer & 2) << 5),
                    (3, _) => count - 1,
                    _ => count - 2,
                }
            }
            _ => mmc3.prg_bank(slot, count),
        }
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn mmc3_board_prg_fixed(&self) -> [bool; 4] {
        // Only mapper 121 sets these bits.
        let taken = self.state.regs.ram_control;
        let swap = self.state.mmc3.select & 0x40 != 0;
        [swap, false, !swap && taken & 2 == 0, taken & 4 == 0]
    }

    /// 1 KiB CHR bank at pattern-table slot 0-7.
    pub(super) fn mmc3_board_chr_bank(&self, slot: usize) -> usize {
        let bank = usize::from(self.state.mmc3.chr_bank(slot));
        match self.config.mapper {
            199 => slot,
            121 if self.prg.len() > 256 * KIB => bank | (usize::from(self.state.regs.outer) << 8),
            121 => bank | ((slot & 4) << 6),
            _ => bank,
        }
    }

    /// FS303 and FS306 share a selector, with different $C8 decoding.
    pub(super) fn waixing_pattern_ram(&self, bank: usize) -> bool {
        let latch = self.state.regs.outer;
        if !matches!(self.config.mapper, 195 | 544) || latch & ROM_ONLY != 0 {
            return false;
        }
        let bank = bank & 0xff;
        match latch & 0x4a {
            0x00 => (0x28..0x2c).contains(&bank),
            0x02 => (0x00..0x04).contains(&bank),
            0x08 => (0x4c..0x50).contains(&bank),
            0x0a => (0x64..0x68).contains(&bank),
            0x40 => (0x46..0x48).contains(&bank),
            0x42 => (0x7c..0x7e).contains(&bank),
            0x48 if self.config.mapper == 544 => (4..6).contains(&bank),
            0x48 => (0x0a..0x0c).contains(&bank),
            _ => false,
        }
    }

    /// A pattern write clocks the GAL from the ROM address, ignoring data.
    pub(super) fn observe_waixing_write(&mut self, addr14: u16) {
        if addr14 >= 0x2000 {
            return;
        }
        let slot = usize::from(addr14 >> 10);
        let bank = match self.config.mapper {
            195 => self.state.mmc3.chr_bank(slot),
            544 => self.state.regs.chr[slot],
            _ => return,
        };
        if bank & 0x80 != 0 {
            self.state.regs.outer = bank & SELECT_MASK;
        }
    }

    /// PRG-RAM offset of mapper `199`, which also decodes `$5000-$5FFF`.
    pub(super) fn fs309_ram_offset(&self, addr: u16) -> Option<usize> {
        let offset = match addr {
            0x6000..=0x7fff => usize::from(addr - 0x6000),
            0x5000..=0x5fff => usize::from(addr - 0x5000) + 8 * KIB,
            _ => return None,
        };
        (offset < self.config.prg_ram).then_some(offset)
    }
}
