// SPDX-License-Identifier: MPL-2.0
//! Dongda PEC-586, Subor Karaoke and Hongda / Subor C/E BASIC
//!
//! ## Used in
//!
//! Famicom educational cartridges and a Dendy karaoke board. All use
//! unbanked 8 KiB work RAM at $6000-$7FFF. Sizes in KiB \[1]–\[4].
//!
//! ```text
//! Board                   PRG ROM    CHR        CIRAM A10
//! 257.2 Chinese PEC-586       512      8 RAM    A10/A11
//! 514.0 Subor Karaoke        1024      8 RAM    A11/A10
//! 560.0 Hongda C/E BASIC       64    128 ROM    A10
//! 560.1 Subor C/E BASIC        64    128 ROM    A10
//! ```
//!
//! ## Overview
//!
//! CPU writes select PRG and pattern modes. PPU address transitions
//! select pattern RAM or supply tile extensions. No IRQ, battery or
//! expansion audio. Register evidence is single-source per board.
//!
//! ## Register map
//!
//! ```text
//! CPU address    mask  R/W   D7..D0     Function
//! 257 $5000      F700   W    CMpM pPPP  CHR mode, PRG mode/bank, D3 mirror
//!     $5100      F700   W    .... ..T.  tape out
//!     $5300      F700   R    .... ..T.  tape in
//! 514 $8000      FFFF   W    CmPP PPPP  auto CHR, arrangement, PRG
//! 560 $8000-FFFF 8000   W    .... ....  toggle PRG and CHR mode together
//! PPU address
//! 560 $2400-27FF        W    SSTT TTTT  shadow of second nametable
//!     $2000-23BF        R               latch corresponding shadow byte
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. PEC-586 \[2] starts scattered (policy). Each 1 KiB CPU slot takes
//!    the final KiB of the corresponding 8 KiB page in the upper half.
//!    D4 selects a contiguous 32 KiB bank PPP from the lower half.
//!    With D4 clear, D6 replaces only $8000-$9FFF with upper-half
//!    8 KiB bank D5:D3..0. D3 also selects horizontal mirroring.
//!    With D7 set, substitute PPU A9 and A0 sampled on the last A13
//!    rise for CHR A12 and A3. The disconnected tape input drives D1
//!    low (policy). Submapper 0 infers 2 at 512 KiB, 1 below that.
//!    The Russian variant (1) lacks a register description and is refused.
//! 2. Subor Karaoke \[3] maps a 32 KiB bank. D6 selects the horizontal
//!    arrangement (vertical mirroring). With D7 set, reads of the lower
//!    pattern table use the last CIRAM page, like DANCE2000 \[5]. The
//!    upper table and all writes stay linear. Infer the documented
//!    8 KiB RAM when omitted by the census header \[1]. Timing follows
//!    the console. Both RAM boards retain their zero-initialized latches
//!    across reset (policy).
//! 3. C/E BASIC \[4] resets to the second 32 KiB PRG bank, extended
//!    patterns enabled. Nametable writes with A10 high reach both CIRAM
//!    and 1 KiB of shadow RAM. On a tile read with A10 low, latch the
//!    matching extension. Attribute reads leave the latch alone (policy).
//!    In extended mode A12 is ignored. Hongda concatenates T, tile and
//!    row, using the same byte for both planes. In normal mode move A3
//!    to ROM A16 and shift A12:4 down one per the wiring diagram.
//! 4. Subor in extended mode routes T4:0 to A16:12 and T5 to A3.
//!    S7 enables plane 0 and S6 plane 1. A disabled plane reads zero.
//!    With both bits clear, or in normal mode, use ordinary pattern
//!    offsets in the first 8 KiB \[4]. Interpret plane select as A3
//!    (the bit-plane description conflicts with the A8 labels).
//! 5. All latches use the existing continuation. `select` stores the
//!    last A13 and sampled address bits on 257/514. On 560 `chr[0]`
//!    holds the extension byte, with shadow RAM in cartridge memory.
//!
//! ## Known unknowns
//!
//! U-3912 covers decode, initial levels, tape, RAM and plane selection.
//!
//! ## References
//!
//! \[1] `NewRisingSun`, [NES 2.0 headers](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob 6984216187b7e7aa7d903f9a177645dcbf402b1f, `nes20db.xml:27587-27595`,
//! 27820-27827, 27940-27948 and 29322-29330.
//!
//! [`NESdev` Wiki archive](https://github.com/skt001/muse/tree/4a97e2e302c949ef72ba28867dd069f5955cf0d4/nesdev/nesdev-reference/item)
//!
//! \[2] NES 2.0 Mapper 257, rev 23118, `mapper__nes-2-0-mapper-257.html:24-93`.
//!
//! \[3] NES 2.0 Mapper 514, rev 22322, `mapper__nes-2-0-mapper-514.html:24-40`.
//!
//! \[4] NES 2.0 Mapper 560, rev 23154, `mapper__nes-2-0-mapper-560.html:24-89`.
//!
//! \[5] NES 2.0 Mapper 518, rev 22909, `mapper__nes-2-0-mapper-518.html:24-62`.

use super::{KIB, Mirroring, Registers, Tier2Board, hv};

const PEC_A13: u8 = 4;
const PEC_A9: u8 = 2;
const PEC_A0: u8 = 1;

impl Registers {
    pub(super) fn valid_education(mut self, mapper: u16) -> bool {
        let control = self.prg[0];
        let mirror = match mapper {
            257 if self.select <= 7 && self.ram_control & !2 == 0 => {
                self.select = 0;
                self.ram_control = 0;
                hv(control & 8 != 0)
            }
            514 if self.select <= 3 => {
                self.select = 0;
                hv(control & 0x40 == 0)
            }
            560 if control <= 1 => {
                self.chr[0] = 0;
                Mirroring::Vertical
            }
            _ => return false,
        };
        self.prg[0] = 0;
        self == Self::cold(mirror)
    }

    pub(super) fn pec_prg_offset(&self, addr: u16) -> usize {
        let control = self.prg[0];
        let offset = usize::from(addr & 0x7fff);
        if control & 0x10 != 0 {
            return usize::from(control & 7) * 32 * KIB + offset;
        }
        let upper = 256 * KIB;
        if control & 0x40 != 0 && addr < 0xa000 {
            let bank = (control & 15) | ((control & 0x20) >> 1);
            return upper + usize::from(bank) * 8 * KIB + offset;
        }
        let slot = offset / KIB;
        upper + (slot * 8 + 7) * KIB + offset % KIB
    }

    pub(super) fn observe_pec(&mut self, addr: u16) {
        if addr & 0x2000 == 0 {
            self.select &= !PEC_A13;
        } else if self.select & PEC_A13 == 0 {
            let row = if addr & 0x200 != 0 { PEC_A9 } else { 0 };
            self.select = PEC_A13 | row | (addr.to_le_bytes()[0] & PEC_A0);
        }
    }

    pub(super) fn pec_chr_offset(&self, addr: u16) -> usize {
        if self.prg[0] & 0x80 == 0 {
            return usize::from(addr);
        }
        usize::from(addr & 0x0ff7)
            | (usize::from(self.select & PEC_A9) << 11)
            | (usize::from(self.select & PEC_A0) << 3)
    }

    /// The two BASIC variants can change the chip offset within a tile.
    /// A gated-off Subor plane has no physical byte behind it.
    pub(super) fn basic_chr_offset(&self, sub: u8, addr: u16) -> Option<usize> {
        let ext = self.chr[0];
        let ppu = usize::from(addr);
        let row = ppu & 7;
        if sub == 0 {
            if self.prg[0] == 0 {
                return Some(((ppu & 8) << 13) | ((ppu & 0x1ff0) >> 1) | row);
            }
            let tile = (usize::from(ext & 63) << 8) | ((ppu >> 4) & 0xff);
            return Some(tile * 8 + row);
        }
        if self.prg[0] == 0 || ext & 0xc0 == 0 {
            return Some(ppu);
        }
        let plane = if ppu & 8 == 0 { 0x80 } else { 0x40 };
        let page = usize::from(ext & 31) << 12;
        let half = usize::from(ext & 32) >> 2;
        (ext & plane != 0).then_some(page | (ppu & 0xff7) | half)
    }
}

impl Tier2Board {
    pub(super) fn write_education(&mut self, addr: u16, value: u8) {
        let regs = &mut self.state.regs;
        match self.config.mapper {
            257 => match addr & 0xf700 {
                0x5000 => {
                    regs.prg[0] = value;
                    self.set_mirroring(hv(value & 8 != 0));
                }
                0x5100 => regs.ram_control = value & 2,
                _ => {}
            },
            514 if addr == 0x8000 => {
                regs.prg[0] = value;
                self.set_mirroring(hv(value & 0x40 == 0));
            }
            560 if addr >= 0x8000 => regs.prg[0] ^= 1,
            _ => {}
        }
    }

    pub(super) fn latch_basic_tile(&mut self, addr: u16) {
        if addr & 0x2400 == 0x2000
            && addr & 0x03ff < 0x03c0
            && let Some(shadow) = &self.auxiliary
        {
            self.state.regs.chr[0] = shadow.get(usize::from(addr & 0x03ff)).unwrap_or(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn education_continuations_reject_impossible_mirrors_and_latches() {
        for mapper in [257, 514, 560] {
            let mut regs = Registers::cold(hv(mapper == 514));
            assert!(regs.valid_education(mapper));
            regs.mirroring = hv(mapper != 514) as u8;
            assert!(!regs.valid_education(mapper));
            regs.mirroring = hv(mapper == 514) as u8;
            match mapper {
                257 => regs.select = 8,
                514 => regs.select = 4,
                _ => regs.prg[0] = 2,
            }
            assert!(!regs.valid_education(mapper));
        }
    }
}
