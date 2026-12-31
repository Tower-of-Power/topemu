// SPDX-License-Identifier: MPL-2.0
//! Waixing MMC3 with T9552 address-scrambling chip (mapper 4 submapper 5, and
//! mapper 249).
//!
//! ## Used in
//!
//! Early Waixing MMC3 cartridges (nine standard-console entries in \[1]):
//! 128 or 256 KiB PRG-ROM, 256 KiB CHR-ROM, optional 8 KiB battery-backed
//! PRG-RAM, Dendy timing, no expansion audio or bus conflicts. Older images of
//! the same cartridges use mapper 249: 256 KiB PRG-ROM and 256 KiB CHR-ROM.
//!
//! ## Overview
//!
//! A T9552 scrambling ASIC sits between an MMC3 controller's PRG/CHR bank
//! address lines and the ROM chips \[2]. Writing `$5000-$5FFF` chooses one
//! of four PRG bit permutations and one of eight CHR bit permutations.
//! NES 2.0 mapper 4.5 stores ROM banks in the `$5000 = $02` (unscrambled)
//! order. The deprecated mapper 249 is the same hardware with the banks stored
//! in the `$5000 = $00` order \[2]\[3].
//! Register evidence is single-source (`NESdev`) \[2]\[3].
//!
//! ## Register map
//!
//! ```text
//! CPU write     Mask   Bits        Function
//! $5000-$5FFF   F000   .... .pPP   PP = PRG scrambling pattern (0..3)
//!                                  pPP = CHR scrambling pattern (0..7)
//! $8000-$FFFF   E001               Standard Sharp MMC3 registers (banks,
//!                                  H/V mirroring, $A001 RAM control, A12 IRQ)
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **PRG scrambling (`single-source` \[2]).** The T9552 permutes `PRG A14`
//!    through `PRG A17` (8 KiB bank bits `1..=4`) while leaving `A13` (bit 0)
//!    and `A18+` unchanged. Relative to the `$5000 = $02` ROM bank order:
//!
//!    ```text
//!    Pattern ($5000 & 3)   ROM A14   ROM A15   ROM A16   ROM A17
//!    0                     MMC3 A16  MMC3 A17  MMC3 A15  MMC3 A14
//!    1                     MMC3 A17  MMC3 A16  MMC3 A14  MMC3 A15
//!    2 (ROM order)         MMC3 A14  MMC3 A15  MMC3 A16  MMC3 A17
//!    3                     MMC3 A15  MMC3 A14  MMC3 A17  MMC3 A16
//!    ```
//!
//!    MMC3 fixed banks drive `PRG A18..A13 = 111110` (`$3E`) and `111111`
//!    (`$3F`) on silicon, so permuting `A17..A14` before folding to ROM size
//!    keeps both fixed banks at the end of ROM even on 128 KiB chips in
//!    power-on pattern `0`.
//! 2. **CHR scrambling (`single-source` \[2]).** The T9552 permutes `CHR A12`
//!    through `CHR A17` (1 KiB bank bits `2..=7`) while leaving `A10` and
//!    `A11` (bits `0..=1`) unchanged. Relative to the `$5000 = $02` ROM order:
//!
//!    ```text
//!    Pattern ($5000 & 7)   A12  A13  A14  A15  A16  A17  (MMC3 source bit)
//!    0                     A15  A12  A16  A17  A14  A13
//!    1                     A14  A15  A13  A12  A17  A16
//!    2 (ROM order)         A12  A13  A14  A15  A16  A17
//!    3                     A16  A14  A12  A13  A17  A15
//!    4                     A15  A13  A17  A16  A12  A14
//!    5                     A14  A12  A15  A16  A17  A13
//!    6                     A13  A16  A14  A15  A12  A17
//!    7                     A12  A15  A16  A17  A13  A14
//!    ```
//! 3. **File order of mapper 249 (`single-source` \[2]).** The chip drives the
//!    same ROM pins, but the file is sorted by the pattern `0` column. The
//!    source line of a row then reaches the file address bit that pattern `0`
//!    has in this row. With `$5000 = $02`, MMC3 `A14` becomes file `A16`, so
//!    bank `$02` is file bank `$08`. With `$5000 = $00` the order is direct.
//!    An image smaller than 256 KiB does not say which line is missing, so only
//!    PRG-ROM of 256 or 512 KiB and CHR-ROM of 256 KiB mount (`TopEmu policy`).
//! 4. **Power-on and reset (`single-source` \[2], policy).** `$5000` powers on
//!    at `$00` \[2]. Console reset clears MMC3 IRQ state and retains the bank
//!    and T9552 latches (`U-3913`).
//! 5. **State layout (zero schema changes).** Mounted in `Tier2Board` using
//!    `Tier2State::mmc3` for standard Sharp MMC3 state and `regs.mode` (0..=7)
//!    for the `$5000` T9552 register. Tier-1 `Mmc3State` is untouched.
//!
//! ## Known unknowns
//!
//! `U-3913` covers T9552 reset behaviour, `$5000` write conflicts with PRG-RAM
//! aliases, and non-zero CHR-RAM boards.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:24679-24696`,
//! `25218-25226`, `25273-25280`, `25398-25405`, `25460-25467`, `25584-25592`,
//! `25611-25619`, `26145-26153`.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] T9552, revision `20254`, `misc__t9552.html:24-110`.
//!
//! \[3] NES 2.0 submappers (`004: 5`), `mapper__nes-2-0-submappers.html:120-135`;
//! MMC3, revision `24445`, `mapper__mmc3.html:148-233,282-351`.

use super::{Mirroring, Registers, Tier2Board};

/// Source 8 KiB bank bit for output bits `[1, 2, 3, 4]` (`PRG A14..A17`).
const PRG_SOURCE_BITS: [[u8; 4]; 4] = [
    [3, 4, 2, 1], // pattern 0 / 4
    [4, 3, 1, 2], // pattern 1 / 5
    [1, 2, 3, 4], // pattern 2 / 6 (unscrambled ROM order)
    [2, 1, 4, 3], // pattern 3 / 7
];

/// Source 1 KiB bank bit for output bits `[2, 3, 4, 5, 6, 7]` (`CHR A12..A17`).
const CHR_SOURCE_BITS: [[u8; 6]; 8] = [
    [5, 2, 6, 7, 4, 3], // pattern 0
    [4, 5, 3, 2, 7, 6], // pattern 1
    [2, 3, 4, 5, 6, 7], // pattern 2 (unscrambled ROM order)
    [6, 4, 2, 3, 7, 5], // pattern 3
    [5, 3, 7, 6, 2, 4], // pattern 4
    [4, 2, 5, 6, 7, 3], // pattern 5
    [3, 6, 4, 5, 2, 7], // pattern 6
    [2, 5, 6, 7, 3, 4], // pattern 7
];

/// Pattern whose column gives the bank order of the ROM file.
const fn file_order(mapper: u16) -> u8 {
    if mapper == 249 { 0 } else { 2 }
}

fn scramble_prg(bank: usize, pattern: u8, order: u8) -> usize {
    let sources = PRG_SOURCE_BITS[usize::from(pattern & 3)];
    let outputs = PRG_SOURCE_BITS[usize::from(order)];
    let mut out = bank & !0x1e;
    for (source, output) in sources.into_iter().zip(outputs) {
        out |= ((bank >> source) & 1) << output;
    }
    out
}

fn scramble_chr(bank: usize, pattern: u8, order: u8) -> usize {
    let sources = CHR_SOURCE_BITS[usize::from(pattern & 7)];
    let outputs = CHR_SOURCE_BITS[usize::from(order)];
    let mut out = bank & !0xfc;
    for (source, output) in sources.into_iter().zip(outputs) {
        out |= ((bank >> source) & 1) << output;
    }
    out
}

impl Registers {
    pub(super) fn valid_t9552(mut self) -> bool {
        if self.mode > 7 {
            return false;
        }
        self.mode = 0;
        self == Self::cold(Mirroring::Horizontal)
    }
}

impl Tier2Board {
    pub(super) fn write_t9552(&mut self, addr: u16, value: u8) {
        if addr & 0xf000 == 0x5000 {
            self.state.regs.mode = value & 7;
        } else if addr >= 0x8000 {
            self.state.mmc3.write_tier2(false, addr, value);
        }
    }

    pub(super) fn t9552_prg_bank(&self, slot: usize) -> usize {
        // Use the full 6-bit MMC3 output before scrambling so fixed banks $3E/$3F
        // keep A17..A14 = 1111 across all patterns on 128 KiB ROMs.
        let raw = self.state.mmc3.prg_bank(slot, 64);
        scramble_prg(raw, self.state.regs.mode, file_order(self.config.mapper))
    }

    pub(super) fn t9552_chr_bank(&self, slot: usize) -> usize {
        let raw = usize::from(self.state.mmc3.chr_bank(slot));
        scramble_chr(raw, self.state.regs.mode, file_order(self.config.mapper))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t9552_permutations_are_bijections_and_the_file_order_is_identity() {
        for (mapper, order) in [(4, 2), (249, 0)] {
            assert_eq!(file_order(mapper), order);
            for bank in 0..64 {
                assert_eq!(scramble_prg(bank, order, order), bank);
                assert_eq!(scramble_prg(bank, order + 4, order), bank);
            }
            for bank in 0..256 {
                assert_eq!(scramble_chr(bank, order, order), bank);
            }
            for pattern in 0..8 {
                // Fixed banks 0x3E and 0x3F stay invariant across every PRG pattern.
                assert_eq!(scramble_prg(0x3e, pattern, order), 0x3e);
                assert_eq!(scramble_prg(0x3f, pattern, order), 0x3f);
                let mut prg_seen = [false; 32];
                for bank in 0..32 {
                    let mapped = scramble_prg(bank, pattern, order);
                    assert!(!prg_seen[mapped]);
                    prg_seen[mapped] = true;
                }
                let mut chr_seen = [false; 256];
                for bank in 0..256 {
                    let mapped = scramble_chr(bank, pattern, order);
                    assert!(!chr_seen[mapped]);
                    chr_seen[mapped] = true;
                }
            }
        }
        // Pattern 0 maps MMC3 A16 (bank 0x08) to ROM A14 (bank 0x02).
        assert_eq!(scramble_prg(0x08, 0, 2), 0x02);
        // Published example of mapper 249: pattern 2 moves A14 to file A16.
        assert_eq!(scramble_prg(0x02, 2, 0), 0x08);
    }

    #[test]
    fn both_file_orders_read_the_same_chip() {
        // A 249 file holds at bank `b` what the 4.5 file holds at `f(b)`.
        for pattern in 0..8 {
            for bank in 0..32 {
                let file = scramble_prg(bank, pattern, 0);
                assert_eq!(scramble_prg(file, 0, 2), scramble_prg(bank, pattern, 2));
            }
            for bank in 0..256 {
                let file = scramble_chr(bank, pattern, 0);
                assert_eq!(scramble_chr(file, 0, 2), scramble_chr(bank, pattern, 2));
            }
        }
    }
}
