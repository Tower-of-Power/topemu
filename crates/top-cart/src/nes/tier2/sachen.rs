// SPDX-License-Identifier: MPL-2.0
//! Sachen boards with an indexed register chip (iNES mappers `137`, `138`,
//! `139`, `141`, `150` and `243`, issue `#2131`).
//!
//! # Overview
//!
//! Sachen made two chips with the same programming model: a write to an index
//! port selects one of eight 3-bit registers, and a data port writes it. Both
//! chips switch 32 KiB PRG-ROM banks and drive `CIRAM A10`.
//!
//! - **`SA8259A`:** four CHR bank registers. The boards differ in the CHR-ROM
//!   address lines that the registers reach (\[1]\[2]\[3]).
//! - **`74LS374N`:** one 8 KiB CHR bank. The name is a false marking on a custom
//!   part, not the TTL latch (\[4]\[5]).
//!
//! # Boards
//!
//! ```text
//! Mapper  Chip      Board              PRG-ROM  CHR-ROM  CHR window
//! 137     SA8259A   UNL-Sachen-8259D   128 KiB   32 KiB  4 x 1 KiB + 4 KiB fixed to the end
//! 138     SA8259A   UNL-Sachen-8259B   128 KiB  128 KiB  4 x 2 KiB
//! 139     SA8259A   UNL-Sachen-8259C   128 KiB  512 KiB  4 x 2 KiB, each from its own 8 KiB page
//! 141     SA8259A   UNL-Sachen-8259A   128 KiB  256 KiB  4 x 2 KiB, each from its own 4 KiB page
//! 150     74LS374N  SA-015, SA-630     128 KiB   64 KiB  8 KiB
//! 243     74LS374N  SA-020A            128 KiB  128 KiB  8 KiB
//! ```
//!
//! No board has PRG-RAM. A cartridge with 8 KiB of unbanked CHR-RAM and no
//! CHR-ROM is also numbered 141 (`single-source` \[1]).
//!
//! # Ports (mask `$C101`, `single-source` for each chip: \[1]\[2] and \[4])
//!
//! ```text
//! $4100  W   .... .RRR  register index
//! $4101  W   .... .DDD  data for that register
//! $4101  R   .... .DDD  the register, 74LS374N only; D7-D3 are not driven
//! ```
//!
//! The mask leaves `A15 = 0`, `A14 = 1`, `A8 = 1` and `A0`, so the ports repeat up
//! to `$7FFF`.
//!
//! # Registers of the `SA8259A` (`single-source` \[1], and \[2] for mapper 137)
//!
//! ```text
//! 0-3  .... .ccc  low CHR bank bits of the window at $0000, $0800, $1000, $1800
//!                 (mapper 137: $0000, $0400, $0800, $0C00)
//! 4    .... .bbb  high CHR bank bits of all four windows
//!      .... .DCB  mapper 137: CHR A14 of window 1 (B), 2 (C) and 3 (D)
//! 5    .... .ppp  32 KiB PRG-ROM bank
//! 6    .... ...E  mapper 137: CHR A13 of window 3
//! 7    .... .MMS  M = nametables, S = simple mode
//! ```
//!
//! # Registers of the `74LS374N` (`single-source` \[4]\[5])
//!
//! ```text
//!                 Mapper 243    Mapper 150
//! 2    .... ...a  CHR A13       not connected
//! 4    .... ...b  CHR A14       CHR A15
//! 5    .... ..pp  PRG A16-A15   PRG A16-A15
//! 6    .... ..dc  CHR A16-A15   CHR A14-A13
//! 7    .... .MM.  nametables    nametables
//! ```
//!
//! The wiki describes the registers for mapper 243 and says that the mapper 150
//! board connects the same chip to other CHR lines. The table for mapper 150
//! follows from the pin list of that board.
//!
//! # Nametables
//!
//! The four digits are the CIRAM pages at `$2000`, `$2400`, `$2800` and `$2C00`.
//!
//! ```text
//! MM  137   138, 139, 141  150, 243
//! 0   0011  0101           0001
//! 1   0101  0011           0011
//! 2   0111  0111           0101
//! 3   0000  0000           page 1 (1111)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Register width:** all eight registers of the `74LS374N` store and return
//!    three bits, also the ones without an output (`single-source` \[4]).
//! 2. **Direct address lines:** on mappers 141 and 139 the PPU drives `CHR A11`,
//!    and on 139 also `CHR A12`. The bank bits start above them, so the four
//!    windows always read different parts of their pages (`consensus` \[1]\[3]).
//! 3. **Simple mode, 138, 139 and 141:** every window uses register 0 and the
//!    nametables are vertical. The direct lines of quirk 2 still apply
//!    (`single-source` \[1]).
//! 4. **Simple mode, 137:** register 0 gives the three low bank bits of every
//!    window, the two high bits keep their registers, and the nametables are
//!    horizontal. The wiki calls this a deduction (`single-source` \[2]).
//! 5. **No bus conflicts:** the ports are outside ROM space (`single-source`
//!    \[1]\[2]).
//! 6. **Bank wrap:** bank numbers wrap at the populated ROM size (`TopEmu
//!    policy`).
//! 7. **Power-on:** every register starts at 0. A console reset changes nothing
//!    (`TopEmu policy`).
//!
//! # Loader rules (`TopEmu policy`)
//!
//! Submapper 0; PRG-ROM 32–128 KiB in 32 KiB units; CHR-ROM in 8 KiB units up to
//! the size in the board table; CHR-RAM only without CHR-ROM on mapper 141. The
//! chip controls the nametables, so the mirroring bit of the header has no effect.
//! The four-screen bit is refused, except on mapper 137, where it is ignored
//! because files set it wrongly \[2].
//!
//! # Saved state
//!
//! No field is added. `Registers::select` holds the index and `Registers::chr`
//! the eight registers.
//!
//! # Known unknowns
//!
//! - `U-3486`: whether mapper 137 really encodes `MM` 0 and 1 the other way round than the
//!   other `SA8259A` boards. The two wiki pages disagree, and no test is cited.
//! - `U-3487`: the registers at power-on and after a reset, and what `$4100`, and `$4101` of
//!   the `SA8259A`, return on a read. They are open bus here.
//! - The effect of the solder pad on the mapper 150 board that connects `D2` of
//!   the chip to `Vcc` instead of the CPU. The CPU connection is modelled.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — Sachen 8259**, <https://www.nesdev.org/wiki/Sachen_8259> (registers, CHR rewiring, simple mode, CHR-RAM cartridge).
//! 2. **`NESdev` Wiki — iNES Mapper 137**, <https://www.nesdev.org/wiki/INES_Mapper_137> (registers, fixed CHR, wrong header bit).
//! 3. **`NESdev` Wiki — Sachen SA8259A pinout**, <https://www.nesdev.org/wiki/Sachen_SA8259A_pinout> (CHR lines of each board).
//! 4. **`NESdev` Wiki — iNES Mapper 243**, <https://www.nesdev.org/wiki/INES_Mapper_243> (registers, read-back, nametables).
//! 5. **`NESdev` Wiki — Sachen 74LS374N pinout**, <https://www.nesdev.org/wiki/Sachen_74LS374N_pinout> (pins of the `SA-020A` and `SA-015` boards).
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above only.
//! No emulator source was opened for these boards. The wiki page of mapper 150
//! was not read. Pages 1 and 2 name an emulator as a source of their own.

use super::{KIB, Mirroring, Tier2Board, hv, one_screen};

/// Mappers with the `74LS374N`. The others here have the `SA8259A`.
const fn is_74ls374n(mapper: u16) -> bool {
    matches!(mapper, 150 | 243)
}

impl super::Registers {
    pub(super) fn valid_sachen(self) -> bool {
        self.select <= 7
            && self.chr.iter().all(|&value| value <= 7)
            && self
                == Self {
                    chr: self.chr,
                    select: self.select,
                    mirroring: self.mirroring,
                    ..Self::cold(Mirroring::Horizontal)
                }
    }
}

impl Tier2Board {
    pub(super) const fn write_sachen(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xc101 {
            0x4100 => regs.select = value & 7,
            0x4101 => regs.chr[(regs.select & 7) as usize] = value & 7,
            _ => {}
        }
    }

    /// Value of the register that a CPU read of `addr` returns on `D2-D0`.
    pub(super) fn sachen_read(&self, addr: u16) -> Option<u8> {
        let regs = &self.state.regs;
        (is_74ls374n(self.config.mapper) && addr & 0xc101 == 0x4101)
            .then(|| regs.chr[usize::from(regs.select & 7)])
    }

    /// 1 KiB CHR bank at pattern-table slot 0-7.
    pub(super) fn sachen_chr_bank(&self, slot: usize) -> usize {
        if self.chr.is_empty() {
            return slot;
        }
        let regs = self.state.regs.chr.map(usize::from);
        // Address lines above CHR A10 that the PPU drives directly.
        let direct = match self.config.mapper {
            137 => return self.sachen_8259d_chr_bank(slot),
            150 => return ((regs[6] & 3) | ((regs[4] & 1) << 2)) * 8 + slot,
            243 => {
                let bank = (regs[2] & 1) | ((regs[4] & 1) << 1) | ((regs[6] & 3) << 2);
                return bank * 8 + slot;
            }
            141 => 1,
            139 => 2,
            _ => 0,
        };
        let window = if regs[7] & 1 != 0 { 0 } else { slot / 2 };
        let pages = 2_usize << direct;
        ((regs[4] << 3) | regs[window]) * pages + slot % pages
    }

    fn sachen_8259d_chr_bank(&self, slot: usize) -> usize {
        if slot >= 4 {
            return self.chr.len() / KIB - 8 + slot;
        }
        let regs = self.state.regs.chr.map(usize::from);
        let low = regs[if regs[7] & 1 != 0 { 0 } else { slot }];
        let high = match slot {
            0 => 0,
            3 => (((regs[4] >> 2) & 1) << 4) | ((regs[6] & 1) << 3),
            _ => ((regs[4] >> (slot - 1)) & 1) << 4,
        };
        high | low
    }

    /// CIRAM page of a nametable address.
    pub(super) fn sachen_ciram_page(&self, addr: u16) -> u8 {
        const HORIZONTAL: [u8; 4] = [0, 0, 1, 1];
        const VERTICAL: [u8; 4] = [0, 1, 0, 1];
        let mode = self.state.regs.chr[7];
        let simple = mode & 1 != 0;
        let select = mode >> 1;
        let pages = match (self.config.mapper, select) {
            (150 | 243, 0) => [0, 0, 0, 1],
            (150 | 243, 1) => HORIZONTAL,
            (150 | 243, 2) => VERTICAL,
            (150 | 243, _) => [1; 4],
            (137, _) if simple => HORIZONTAL,
            (_, _) if simple => VERTICAL,
            (137, 0) => HORIZONTAL,
            (137, 1) => VERTICAL,
            (_, 0) => VERTICAL,
            (_, 1) => HORIZONTAL,
            (_, 2) => [0, 1, 1, 1],
            (_, _) => [0; 4],
        };
        pages[usize::from((addr >> 10) & 3)]
    }

    /// Arrangement for debugger views. A layout with one page of its own
    /// reports the closest standard one.
    pub(super) fn sachen_mirroring(&self) -> Mirroring {
        let [a, b, c, d] =
            [0x2000, 0x2400, 0x2800, 0x2c00].map(|addr| self.sachen_ciram_page(addr));
        if a == b && c == d && a == c {
            one_screen(a != 0)
        } else {
            hv(a == b)
        }
    }
}
