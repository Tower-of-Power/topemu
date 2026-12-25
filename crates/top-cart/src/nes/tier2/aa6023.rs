// SPDX-License-Identifier: MPL-2.0
//! Boards of the `AA6023` ASIC, also sold as `SMD132` and `SMD133` (`NES 2.0`
//! mapper `268`, iNES mapper `224`, issue `#2131`).
//!
//! # Overview
//!
//! The chip is an `MMC3` clone with six outer bank registers. It addresses up to
//! 32 MiB PRG-ROM, 256 KiB CHR-RAM and 8 KiB PRG-RAM. A pad selects the address
//! of the outer registers. The `MMC3` part is the one of the `mmc3` module.
//!
//! ```text
//! Mapper  Submapper  Chip     Outer registers  UNIF board
//! 268     0          AA6023A  $6000-$6FFF      COOLBOY
//! 268     1          AA6023A  $5000-$5FFF      MINDKIDS
//! 268     2          AA6023B  $7000-$7FFF
//! 268     3          AA6023B  $5000-$5FFF
//! 224     0          AA6023A  $5000-$5FFF
//! ```
//!
//! # Registers
//!
//! Mask `$F007`. All are write-only. `single-source` where only the wiki page
//! \[1] states a fact; the layouts also agree with the data sheets \[2]\[3].
//!
//! ```text
//! +0  ABCC DEEE   EEE = PRG A19-A17, CC = PRG A24-A23 and CHR-ROM A19-A18
//!                 D = CHR A17 when A = 1, else the MMC3 gives CHR A17
//!                 B = 1: PRG A17 from EEE, else from the MMC3
//! +1  GHIJ KKL.   AA6023A: J = PRG A20, KK = PRG A22, A21
//!                          L = 1: 32 KiB bank in NROM mode
//!     GHIL JKK.   AA6023B: J = PRG A20, KK = PRG A21, A22
//!                          L = 0: 32 KiB bank in NROM mode
//!                 G = 1: PRG A18 from EEE, else from the MMC3
//!                 H = 1: PRG A19 from the MMC3, else from EEE
//!                 I = 1: PRG A20 from the MMC3, else from J
//! +2  STTT MMMM   MMMM = CHR A16-A13 in NROM mode
//!                 TTT = 1 forces CHR A16-A14 low, S = 1 locks S and TTT
//! +3  NP.Z QQR.   Z = 1: NROM mode, with QQ = PRG A16-A15 and R = PRG A14
//!                 P = 1: "weird" mode, N = 1: lockout
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **NROM mode:** PRG A16-A13 and CHR A16-A10 no longer come from the `MMC3`.
//!    The upper lines still follow the bits A, B, G, H and I \[1]. The chip
//!    holds its IRQ output inactive in this mode \[2]\[3].
//! 2. **Lockout:** writes to `+0`, `+1` and `+3` have no effect while N is set
//!    and NROM mode is off. `+2` stays writable \[1].
//! 3. **Polarity of TTT:** the wiki page says that the three bits go through an AND with
//!    the CHR bank \[1]. Both data sheets name them active-low enables \[2]\[3],
//!    which also gives the power-on value a use. The data sheets win here
//!    (`conflicting-sources`, `U-3494`).
//! 4. **"Weird" mode:** with bit 6 of `$8000` clear, `$C000` and `$E000` show
//!    8 KiB bank 0. The second half of each 2 KiB CHR bank shows 1 KiB bank 0,
//!    and bit 0 of its bank number works \[1].
//! 5. **Bank width:** `R6` and `R7` have eight bits, for 2 MiB PRG-ROM \[1].
//! 6. **PRG-RAM:** `$A001` bit 7 enables it, and bit 6 is ignored. A register
//!    write also reaches enabled PRG-RAM at the same address \[1].
//! 7. **IRQ:** a latch value of 0 stops the interrupts, as on the `MMC3A` \[1].
//! 8. **Power-on and reset:** both clear the outer registers \[1]\[2].
//!
//! # Loader rules (`TopEmu policy`)
//!
//! PRG-ROM is 32 KiB to 32 MiB. CHR is 8 to 256 KiB RAM, or on mapper 268 up to
//! 1 MiB ROM. PRG-RAM is 0 to 8 KiB. An iNES 1.0 or UNIF file cannot state the
//! sizes, so it gets 256 KiB CHR-RAM and 8 KiB PRG-RAM. Refused: submappers 4 to
//! 11 (other wirings), 64 MiB PRG-ROM, and CHR-ROM together with CHR-RAM.
//!
//! # Saved state
//!
//! No field is added. `Registers::chr` holds the registers `+0` to `+3` and then
//! bit 0 of `R0` and `R1`. `Registers::prg` holds bits 7-6 of `R6` and `R7`.
//!
//! # Known unknowns
//!
//! - Register `+4` switches between CHR-ROM and CHR-RAM. It has no effect here,
//!   because no accepted board has both chips.
//! - `U-3495`: register `+5` can route CHR lines to PRG A19-A18. The sources disagree about
//!   the lines, so the register is ignored.
//! - Bit 5 of `+3` adds 4 KiB PRG-RAM at `$5000`. It is not modelled.
//! - The data sheets say that the mirroring output is 1 in NROM mode. The
//!   `$A000` value is kept, because the wiki page reports no such effect.
//!
//! # References
//!
//! 1. **`NESdev` Wiki — NES 2.0 Mapper 268** (revision `24799`),
//!    <https://www.nesdev.org/wiki/NES_2.0_Mapper_268>.
//! 2. **`AA6023A` data sheet V1.2**, `AA6023Av1_1_2-OK.pdf`, linked from \[1].
//! 3. **`AA6023B` data sheet V1.0**, `AA6023Bv1.0-ok.pdf`, linked from \[1].
//! 4. **`NESdev` Wiki — iNES Mapper 224** (revision `5752`),
//!    <https://www.nesdev.org/wiki/INES_Mapper_224>.
//!
//! # Provenance
//!
//! Written by Claude Opus 5.6 for issue `#2131` from the references above only.
//! No emulator source was opened for these boards.

use super::{Tier2Board, Tier2State};

/// `+2` bit 7: the CHR line enables keep their value.
const CHR_ENABLE_LOCK: u8 = 0x80;
/// `+3` bits.
const NROM_MODE: u8 = 0x10;
const WEIRD_MODE: u8 = 0x40;
const LOCKOUT: u8 = 0x80;

/// Bit `from` of `value`, moved to bit `to`.
fn line(value: u8, from: u32, to: u32) -> usize {
    usize::from((value >> from) & 1) << to
}

impl Tier2State {
    pub(super) fn valid_aa6023(&self) -> bool {
        let mut regs = self.regs;
        let high_bits = regs.prg[..2].iter().all(|&bits| bits <= 3);
        let low_bits = regs.chr[4..6].iter().all(|&bits| bits <= 1);
        regs.prg[..2].fill(0);
        regs.chr[..6].fill(0);
        high_bits && low_bits && self.mmc3.valid_tier2() && regs == Self::cold().regs
    }
}

impl Tier2Board {
    pub(super) fn write_aa6023(&mut self, addr: u16, value: u8) {
        if addr >= 0x8000 {
            if addr & 0xe001 == 0x8001 {
                // The shared MMC3 state drops these bits.
                match self.state.mmc3.select & 7 {
                    index @ 0..=1 => self.state.regs.chr[4 + usize::from(index)] = value & 1,
                    index @ 6..=7 => self.state.regs.prg[usize::from(index - 6)] = value >> 6,
                    _ => {}
                }
            }
            self.state.mmc3.write_tier2(false, addr, value);
            return;
        }
        let base = match (self.config.mapper, self.config.submapper) {
            (268, 0) => 0x6000,
            (268, 2) => 0x7000,
            _ => 0x5000,
        };
        if addr & 0xf000 != base {
            return;
        }
        let regs = &mut self.state.regs.chr;
        let locked = regs[3] & (LOCKOUT | NROM_MODE) == LOCKOUT;
        match addr & 7 {
            2 if regs[2] & CHR_ENABLE_LOCK != 0 => regs[2] = (regs[2] & 0xf0) | (value & 0x0f),
            2 => regs[2] = value,
            0 | 1 | 3 if !locked => regs[usize::from(addr & 7)] = value,
            _ => {}
        }
    }

    /// The outer registers return to their power-on values.
    pub(super) fn reset_aa6023(&mut self) {
        self.state.regs.chr[..4].fill(0);
    }

    /// Whether the chip is in NROM mode, which also silences its IRQ output.
    pub(super) const fn aa6023_nrom_mode(&self) -> bool {
        matches!(self.config.mapper, 224 | 268) && self.state.regs.chr[3] & NROM_MODE != 0
    }

    /// 8 KiB bank that the MMC3 part gives for `$8000 + slot * $2000`.
    fn aa6023_mmc3_prg(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        let bank =
            |index: usize| usize::from(self.state.mmc3.banks[6 + index] | (regs.prg[index] << 6));
        let swap = self.state.mmc3.select & 0x40 != 0;
        match (slot, swap) {
            (0, false) | (2, true) => bank(0),
            (1, _) => bank(1),
            (2 | 3, false) if regs.chr[3] & WEIRD_MODE != 0 => 0,
            (0, true) | (2, false) => 0xfe,
            _ => 0xff,
        }
    }

    /// 8 KiB PRG bank at `$8000 + slot * $2000`. Bit 0 is PRG A13.
    pub(super) fn aa6023_prg_bank(&self, slot: usize) -> usize {
        let [r0, r1, _, r3, ..] = self.state.regs.chr;
        let chip = self.aa6023_mmc3_prg(slot);
        // PRG A20 to A22, and whether an NROM bank has 32 KiB.
        let (upper, wide) = if matches!((self.config.mapper, self.config.submapper), (268, 2 | 3)) {
            (
                line(r1, 3, 7) | line(r1, 2, 8) | line(r1, 1, 9),
                r1 & 0x10 == 0,
            )
        } else {
            (
                line(r1, 4, 7) | line(r1, 2, 8) | line(r1, 3, 9),
                r1 & 0x02 != 0,
            )
        };
        let offset = (usize::from(r0 & 7) << 4) | upper | line(r0, 4, 10) | line(r0, 5, 11);
        // The lines A17 to A20 that the MMC3 drives.
        let from_mmc3 = line(!r0, 6, 4) | line(!r1, 7, 5) | line(r1, 6, 6) | line(r1, 5, 7);
        let low = if r3 & NROM_MODE == 0 {
            chip & 0x0f
        } else {
            let a14 = if wide { slot & 2 } else { usize::from(r3 & 2) };
            usize::from(r3 & 0x0c) | a14 | (slot & 1)
        };
        (offset & !from_mmc3) | (chip & from_mmc3) | low
    }

    /// Whether each 8 KiB PRG window has a fixed bank, for debugger views.
    pub(super) const fn aa6023_prg_fixed(&self) -> [bool; 4] {
        if self.aa6023_nrom_mode() {
            return [false; 4];
        }
        let swap = self.state.mmc3.select & 0x40 != 0;
        [swap, false, !swap, true]
    }

    /// 1 KiB CHR bank at pattern-table slot 0-7. Bit 0 is CHR A10.
    pub(super) fn aa6023_chr_bank(&self, slot: usize) -> usize {
        let [r0, _, r2, r3, ..] = self.state.regs.chr;
        let mut chip = usize::from(self.state.mmc3.chr_bank(slot));
        let inner = slot ^ usize::from((self.state.mmc3.select & 0x80) >> 5);
        if r3 & WEIRD_MODE != 0 && inner < 4 {
            chip = if inner & 1 == 0 {
                chip | usize::from(self.state.regs.chr[4 + inner / 2])
            } else {
                0
            };
        }
        let low = if r3 & NROM_MODE == 0 {
            chip & 0x7f
        } else {
            let disabled = ((r2 >> 4) & 7) << 1;
            (usize::from(r2 & 0x0f & !disabled) << 3) | slot
        };
        let a17 = if r0 & 0x80 == 0 {
            chip & 0x80
        } else {
            line(r0, 3, 7)
        };
        low | a17 | (usize::from((r0 >> 4) & 3) << 8)
    }
}
