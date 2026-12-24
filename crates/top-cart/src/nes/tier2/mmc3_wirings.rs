// SPDX-License-Identifier: MPL-2.0
//! `MMC3` clones with one latch or one changed wire: iNES mappers `12`
//! submapper 0 (Gouder `SL-5020B`), `187` (Kasheng `A98402`), `191` (Xianfeng
//! Cartoon), `194` and `245` (Waixing `F003`).
//!
//! # Overview
//!
//! The `MMC3` part (banks, mirroring and the IRQ counter clocked by PPU `A12`)
//! is the one of the `mmc3` module. None of the boards has bus conflicts.
//!
//! ```text
//! Mapper  PRG-ROM  CHR-ROM  CHR-RAM  Addition to the MMC3
//! 12.0    512 KiB  512 KiB  none     one CHR A18 bit for each pattern table
//! 187     256 KiB  512 KiB  none     NROM override, CHR A18 = PPU A12
//! 191     256 KiB  256 KiB  2 KiB    CHR-RAM behind CHR A17, 4-in-1 latch
//! 194     512 KiB  256 KiB  2 KiB    CHR banks 0 and 1 are CHR-RAM
//! 245     1 MiB    none     8 KiB    CHR A11 output is PRG A19, flat CHR-RAM
//! ```
//!
//! # Register map
//!
//! ```text
//! 12   $4132  mask $E100  W  ...B ...A  CHR A18 where PPU A12 is 0 (A) or 1 (B)
//!                         R  .... ...L  language bit, fixed in the logic chip
//! 187  $5000  mask $F001  W  M.NB BBB.  M  1 = ignore the MMC3 PRG bank
//!                                       B  16 KiB PRG bank
//!                                       N  1 = lowest B bit is CPU A14
//!      $5000-$5FFF        R  1... ....
//! 191  $90AA  mask $F0FF  W  .... ..GG  submapper 1 only
//!      GG is PRG A15-A14 where CPU A14 is 1. CHR A17 is 1 for GG 0 to 2.
//!      For GG 3 it is 0, and MMC3 CHR banks $80-$FF are CHR-RAM.
//! 245  $8001                 .... ..B.  a CHR bank register: PRG A19
//! ```
//!
//! All facts above are `single-source` (\[1] to \[5], in the order of the
//! mapper numbers).
//!
//! # Behaviour and quirks
//!
//! 1. **IRQ of mapper `12` (`single-source` \[1]).** The game needs the `MMC3A`
//!    counter, which is the `Alternate` revision of the `mmc3` module.
//! 2. **`$4132` of mapper `12`** sits outside the `MMC3`. The inversion bit of
//!    `$8000` does not move it, and it takes effect at once \[1].
//! 3. **Fixed banks of mapper `191`.** The latch replaces two PRG address bits
//!    at `$C000-$FFFF`. TopEmu does this also when the `MMC3` has its switchable
//!    bank there (`TopEmu policy`). On submapper 0 the latch does not exist: the
//!    PRG banks are those of the `MMC3`, and CHR works as with `GG` 3 \[3].
//! 4. **`$90AA` is also an `MMC3` address.** The write reaches both chips
//!    (`TopEmu policy`).
//! 5. **PRG bank of mapper `245` (`single-source` \[5]).** The board grounds the
//!    `A12` input of the `MMC3`. CHR registers 0 and 1, or 2 to 5 with the
//!    inversion bit set, thus drive PRG `A19`, also for the fixed banks. A game
//!    must keep the bit equal in the active registers. TopEmu uses the register
//!    for `$0000` and does not switch the bank during rendering.
//! 6. **No interrupt on mapper `245`.** With `A12` grounded, the counter gets no
//!    clock.
//! 7. **PRG-RAM.** Mappers `191`, `194` and `245` can have 8 KiB that follow
//!    `$A001`. References 3 and 4 do not mention it (`TopEmu policy`).
//! 8. **Power-on and reset (`TopEmu policy`, `191` documented).** The added latch
//!    starts at 0. A console reset does not change it.
//!
//! Register storage: `outer` holds the latch of `12`, `187` and `191`.
//!
//! # Loader rules (`TopEmu policy`)
//!
//! An iNES 1.0 image of `191`, `194` or `245` gets 8 KiB of PRG-RAM and the
//! CHR-RAM of the table. An iNES 1.0 image of `191` with 256 KiB of CHR-ROM is
//! submapper 1, as \[3] recommends.
//!
//! # Known unknowns (`U-3485`)
//!
//! - `12`: the value of the language bit. TopEmu returns 0. Submapper 1 is a
//!   copier and stays refused.
//! - `187`: the bits below D7 of the protection read. TopEmu leaves them open.
//! - `245`: \[5] lists the board among those with scanline interrupts, which
//!   does not agree with its own pin table.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 012, <https://www.nesdev.org/wiki/INES_Mapper_012> (revision `18954`).
//! 2. `NESdev` Wiki, iNES Mapper 187, <https://www.nesdev.org/wiki/INES_Mapper_187> (revision `23904`).
//! 3. `NESdev` Wiki, iNES Mapper 191, <https://www.nesdev.org/wiki/INES_Mapper_191> (revision `23949`).
//! 4. `NESdev` Wiki, iNES Mapper 194, <https://www.nesdev.org/wiki/INES_Mapper_194> (revision `23951`).
//! 5. `NESdev` Wiki, iNES Mapper 245, <https://www.nesdev.org/wiki/INES_Mapper_245> (revision `5871`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened.

use super::super::mmc3::Mmc3Revision;
use super::{CpuReadResult, KIB, Tier2Board, Tier2State};

/// Latch bits of each board.
const fn latch_mask(mapper: u16, submapper: u8) -> u8 {
    match (mapper, submapper) {
        (12, _) => 0x11,
        (187, _) => 0xbe,
        (191, 1) => 3,
        _ => 0,
    }
}

pub(super) const fn revision(mapper: u16) -> Mmc3Revision {
    if mapper == 12 {
        Mmc3Revision::Alternate
    } else {
        Mmc3Revision::Standard
    }
}

impl Tier2State {
    pub(super) fn valid_mmc3_wiring(&self) -> bool {
        let mut rest = self.regs;
        rest.outer = 0;
        self.regs.outer & !latch_mask(self.mapper, self.submapper) == 0
            && self.mmc3.valid_tier2()
            && rest == Self::cold().regs
    }
}

impl Tier2Board {
    pub(super) fn write_mmc3_wiring(&mut self, addr: u16, value: u8) {
        let mapper = self.config.mapper;
        let hit = match mapper {
            12 => addr & 0xe100 == 0x4100,
            187 => addr & 0xf001 == 0x5000,
            191 => addr & 0xf0ff == 0x90aa,
            _ => false,
        };
        if hit {
            self.state.regs.outer = value & latch_mask(mapper, self.config.submapper);
        }
        if addr >= 0x8000 {
            self.state.mmc3.write_tier2(false, addr, value);
        }
    }

    pub(super) fn mmc3_wiring_read(&self, addr: u16) -> Option<CpuReadResult> {
        match self.config.mapper {
            12 if addr & 0xe100 == 0x4100 => Some(CpuReadResult::Partial { value: 0, mask: 1 }),
            187 if addr & 0xf000 == 0x5000 => Some(CpuReadResult::Partial {
                value: 0x80,
                mask: 0x80,
            }),
            _ => None,
        }
    }

    /// 8 KiB PRG bank at `$8000 + slot * $2000`.
    pub(super) fn mmc3_wiring_prg_bank(&self, slot: usize, count: usize) -> usize {
        let latch = usize::from(self.state.regs.outer);
        let bank = self.state.mmc3.prg_bank(slot, count.min(64));
        match (self.config.mapper, self.config.submapper) {
            (187, _) if latch & 0x80 != 0 => {
                let bank = (latch >> 1) & 15;
                let bank = if latch & 0x20 != 0 {
                    (bank & !1) | (slot >> 1)
                } else {
                    bank
                };
                bank * 2 + (slot & 1)
            }
            (191, 1) if slot >= 2 => (bank & !6) | (latch << 1),
            (245, _) if count > 64 => {
                bank | (usize::from((self.state.mmc3.chr_bank(0) >> 1) & 1) << 6)
            }
            _ => bank,
        }
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn mmc3_wiring_prg_fixed(&self) -> [bool; 4] {
        if self.config.mapper == 187 && self.state.regs.outer & 0x80 != 0 {
            return [false; 4];
        }
        let swap = self.state.mmc3.select & 0x40 != 0;
        [swap, false, !swap, true]
    }

    /// CHR chip (`true` for RAM) and offset behind a 1 KiB pattern-table slot.
    pub(super) fn mmc3_wiring_chr(&self, slot: usize) -> Option<(bool, usize)> {
        let latch = self.state.regs.outer;
        let upper = slot >= 4;
        let bank = usize::from(self.state.mmc3.chr_bank(slot));
        let (ram, bank) = match (self.config.mapper, self.config.submapper) {
            (12, _) => {
                let a18 = (latch >> if upper { 4 } else { 0 }) & 1;
                (false, bank | (usize::from(a18) << 8))
            }
            (187, _) => (false, bank | (usize::from(upper) << 8)),
            (191, 1) if latch != 3 => (false, (bank & 0x7f) | 0x80),
            (191, _) => (bank & 0x80 != 0, bank & 0x7f),
            (194, _) => (bank < 2, bank),
            _ => (true, slot),
        };
        let len = if ram {
            self.config.chr_ram
        } else {
            self.chr.len()
        };
        (len != 0).then(|| (ram, (bank * KIB) % len))
    }
}
