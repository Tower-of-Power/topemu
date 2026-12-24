// SPDX-License-Identifier: MPL-2.0
//! iNES mapper `112`, a relative of the Namco 108 boards with other register
//! addresses and indices (issue `#2131`).
//!
//! # Registers (mask `$E001`, write only, `single-source` \[1], `$C000`: `consensus` \[2]\[3])
//!
//! ```text
//! $8000  .... .rrr  register index
//! $A000  dddd dddd  data for that register
//! $C000  dcba ....  bit 8 of the CHR banks 4 (a), 5 (b), 6 (c) and 7 (d)
//! $E000  .... ...n  nametables: 0 = CIRAM A10 is PPU A10, 1 = PPU A11
//!
//! Index  Window
//! 0, 1   8 KiB PRG-ROM at $8000, $A000
//! 2, 3   2 KiB CHR-ROM at $0000, $0800
//! 4-7    1 KiB CHR-ROM at $1000, $1400, $1800, $1C00
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Fixed PRG-ROM:** `$C000-$FFFF` holds the last 16 KiB, as on mapper 206.
//!    The page calls the two boards similar, but does not state this window
//!    (`consensus` \[2]\[3]).
//! 2. **2 KiB windows:** the low bit of the data has no effect, as on mapper 206
//!    (`TopEmu policy`).
//! 3. **No other hardware:** the page names no IRQ, PRG-RAM or bus conflict, and
//!    none is modelled. A write to an odd address does nothing.
//! 4. **Power-on:** all registers start at 0, and a console reset changes nothing
//!    (`TopEmu policy`).
//!
//! # Loader rules (`TopEmu policy`)
//!
//! Submapper 0; PRG-ROM 32–512 KiB; CHR-ROM 1–512 KiB; no RAM. The header does not
//! choose the nametables.
//!
//! # Saved state
//!
//! No field is added: `Registers::select`, `prg[0..2]`, `chr[0..6]`, `outer`
//! (bits 7-4 of `$C000`) and `mirroring`.
//!
//! # Known unknowns
//!
//! - `U-3493`: the width of the bank registers and the ROM sizes. The page gives neither.
//! - `U-3493`: the page does not list `$C000`. Two emulators that can share an origin
//!   agree on it.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — iNES Mapper 112**, <https://www.nesdev.org/wiki/INES_Mapper_112> (revision `23867`).
//! 2. `ref: mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2:Core/NES/Mappers/Ntdec/Mapper112.h:14-59`.
//! 3. `ref: libretro-fceumm@fb919fb6fa881aaa6279b765d480220579e5c606:src/boards/112.c:39-68`.
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131`. The first version used the page
//! only. `$C000` follows the behaviour of the two emulators, in our own words.

use super::{Registers, Tier2Board, hv, paired_chr_bank};

impl Registers {
    pub(super) fn valid_mapper112(self) -> bool {
        self.select <= 7
            && self.prg[2] == 0
            && self.chr[..2].iter().all(|bank| bank & 1 == 0)
            && self.chr[6..] == [0; 2]
            && self.outer.trailing_zeros() >= 4
            && self.mode == 0
            && self.ram_control == 0
    }
}

impl Tier2Board {
    pub(super) fn write_mapper112(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match addr & 0xe001 {
            0x8000 => regs.select = value & 7,
            0xa000 => match regs.select {
                index @ 0..=1 => regs.prg[usize::from(index)] = value,
                index @ 2..=3 => regs.chr[usize::from(index - 2)] = value & 0xfe,
                index => regs.chr[usize::from(index - 2) & 7] = value,
            },
            0xc000 => regs.outer = value & 0xf0,
            0xe000 => self.set_mirroring(hv(value & 1 != 0)),
            _ => {}
        }
    }

    /// 1 KiB CHR bank at pattern-table slot 0-7.
    pub(super) fn mapper112_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        // Bits 4 to 7 of `outer` belong to slots 4 to 7.
        let high = usize::from(slot >= 4 && (regs.outer >> slot) & 1 != 0);
        paired_chr_bank(regs.chr, slot) | (high << 8)
    }
}
