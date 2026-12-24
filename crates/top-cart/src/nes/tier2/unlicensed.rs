// SPDX-License-Identifier: MPL-2.0
//! Small unlicensed boards without an IRQ: iNES mappers `38`, `41`, `81`, `107`,
//! `133`, `143`, `144`, `145`, `149`, `190`, `193`, `228` and `246`.
//!
//! # Overview
//!
//! ```text
//! Mapper  Board                    PRG-ROM            CHR-ROM
//! 38      Bit Corp. PCI556         128 KiB, 32 KiB    32 KiB, 8 KiB
//! 41      Caltron 6-in-1           256 KiB, 32 KiB    128 KiB, 8 KiB
//! 81      NTDEC N715021            64 KiB, 16 KiB     32 KiB, 8 KiB
//! 107     Magicseries              4 MiB, 32 KiB      2 MiB, 8 KiB
//! 133     Sachen SA-72008          64 KiB, 32 KiB     32 KiB, 8 KiB
//! 143     Sachen, protected NROM   32 KiB, fixed      8 KiB, fixed
//! 144     Death Race 50282         128 KiB, 32 KiB    128 KiB, 8 KiB
//! 145     Sachen SA-72007          32 KiB, fixed      16 KiB, 8 KiB
//! 149     Sachen SA-0036           32 KiB, fixed      16 KiB, 8 KiB
//! 190     Zemina                   256 KiB, 16 KiB    512 KiB, 2 KiB
//! 193     NTDEC TC-112             128 KiB, 8 KiB     256 KiB, 4 and 2 KiB
//! 228     Active Enterprises       3 x 512 KiB        512 KiB, 8 KiB
//! 246     G0151-1                  512 KiB, 8 KiB     512 KiB, 2 KiB
//! ```
//!
//! Mapper `190` has 8 KiB PRG-RAM at `$6000-$7FFF`, and mapper `246` has 2 KiB at
//! `$6800-$6FFF`.
//!
//! # Register map
//!
//! All facts are `single-source`: the wiki page of the mapper.
//!
//! ```text
//! 38   $7000-$7FFF         .... CCPP   C = CHR bank, P = PRG bank
//! 41   $6000-$67FF  addr   ..MC CPPP   M = 1: horizontal mirroring, else vertical
//!                                      C = outer 32 KiB CHR bank, P = PRG bank
//!      $8000-$FFFF         .... ..cc   c = inner 8 KiB CHR bank, only if P >= 4
//! 81   $8000-$FFFF  addr   .... PPCC   P = PRG bank at $8000, C = CHR bank
//! 107  $8000-$FFFF         BBBB BBBb   Bb = CHR bank, B = PRG bank
//! 133  $4100, mask $E100   .... .PCC   P = PRG bank, C = CHR bank
//! 143  $4100, mask $E100   read        D5-D0 = inverted A5-A0
//! 144  $8000-$FFFF         CCCC ..PP   C = CHR bank, P = PRG bank
//! 145  $4100, mask $E100   C... ....   C = CHR bank
//! 149  $8000-$FFFF         C... ....   C = CHR bank
//! 190  $8000-$9FFF         .... .PPP   PRG bank P at $8000
//!      $C000-$DFFF         .... .PPP   PRG bank P + 8 at $8000
//!      $A000-$BFFF         CCCC CCCC   2 KiB CHR bank at PPU (A1-A0) * $800
//! 193  $6000, mask $E007   CCCC CC..   4 KiB CHR bank at PPU $0000
//!      $6001, mask $E007   CCCC CCC.   2 KiB CHR bank at PPU $1000
//!      $6002, mask $E007   CCCC CCC.   2 KiB CHR bank at PPU $1800
//!      $6003, mask $E007   .... PPPP   8 KiB PRG bank at $8000
//!      $6004, mask $E007   .... ...M   0 = vertical, 1 = horizontal mirroring
//! 228  $8000-$FFFF         .... ..cc   c = CHR bank bits 1-0
//!                   addr   1.MH HPPP PPS. CCCC
//!                          M = 1: horizontal mirroring, H = PRG chip,
//!                          P = 16 KiB PRG bank, C = CHR bank bits 5-2,
//!                          S = 0: CPU A14 replaces bit 0 of P
//! 246  $6000-$6003         ..PP PPPP   8 KiB PRG bank at $8000 + (A1-A0) * $2000
//!      $6004-$6007         CCCC CCCC   2 KiB CHR bank at PPU (A1-A0) * $800
//!      mask $FFE7
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Bus conflicts:** `41` (inner register), `144` and `149` have them
//!    \[2]\[6]\[8]. On `144` a resistor makes ROM bit 0 win, so the latch gets
//!    `ROM AND (value OR 1)` \[6].
//! 2. **Mapper `107`:** the page does not know whether the board has bus
//!    conflicts \[3]. TopEmu applies none (`TopEmu policy`).
//! 3. **Mapper `133`:** this is the 72-pin board. The 60-pin board, a Namco 108
//!    clone with an analog feedback path, is not modelled. Its games also
//!    contain the bank code for this board \[4].
//! 4. **Mapper `143`:** `D7` and `D6` are not driven \[5].
//! 5. **Mapper `193`:** `$A000-$FFFF` shows the last three 8 KiB banks. Some
//!    boards have fixed mirroring \[9], so the header value holds until the
//!    first write.
//! 6. **Reset:** a reset clears both registers of `41` \[2]. The games of `228`
//!    expect the value 0 in `$8000` after a reset \[12], so its latch clears too.
//!    The other pages do not describe a reset, so the latches keep their value.
//!    All latches are 0 at power-on (`TopEmu policy`), except quirk 10.
//! 7. **Bank wrap:** a bank above the populated ROM wraps (`TopEmu policy`).
//! 8. **Fixed windows:** `$C000` shows the last bank on `81` \[10] and the first
//!    bank on `190` \[11].
//! 9. **Mapper `228`:** PRG chip 2 is not populated and reads as open bus. An
//!    image holds chips 0, 1 and 3 in that order \[12]. The page says that the
//!    RAM claimed at `$4020-$5FFF` is not on the cartridges, so it is absent here.
//! 10. **Mapper `246`:** register `$6003` is `$FF` at power-on. PRG A17 is high for
//!     reads from `$FFE4-$FFE7`, `$FFEC-$FFEF`, `$FFF4-$FFF7` and `$FFFC-$FFFF`,
//!     whatever the register holds \[13].
//!
//! Register storage: `prg[0]` holds the PRG bank and `chr[0]` the CHR bank.
//! `outer` holds the outer CHR bank of `41` and the PRG chip of `228`, whose bit
//! `S` is in `mode`. `chr[..4]` holds the CHR banks of `190`, `193` and `246` in
//! units of the window. `prg` and `outer` hold the four PRG banks of `246`.
//!
//! # Known unknowns
//!
//! - Mapper `38`: the page expects that writes to `$F000-$FFFF` also reach the
//!   latch, because of the timing of `/ROMSEL` \[1]. This is not modelled.
//! - Mapper `143`: one of the games may depend on the contents of console RAM at
//!   power-on \[5].
//! - Mapper `190`: the page does not give the mirroring. The header value is used.
//!
//! # References
//!
//! 1. `NESdev` Wiki, iNES Mapper 038, <https://www.nesdev.org/wiki/INES_Mapper_038> (revision `23289`).
//! 2. `NESdev` Wiki, iNES Mapper 041, <https://www.nesdev.org/wiki/INES_Mapper_041> (revision `24572`).
//! 3. `NESdev` Wiki, iNES Mapper 107, <https://www.nesdev.org/wiki/INES_Mapper_107> (revision `24577`).
//! 4. `NESdev` Wiki, iNES Mapper 133, <https://www.nesdev.org/wiki/INES_Mapper_133> (revision `4977`).
//! 5. `NESdev` Wiki, iNES Mapper 143, <https://www.nesdev.org/wiki/INES_Mapper_143> (revision `5034`).
//! 6. `NESdev` Wiki, iNES Mapper 144, <https://www.nesdev.org/wiki/INES_Mapper_144> (revision `19702`).
//! 7. `NESdev` Wiki, iNES Mapper 145, <https://www.nesdev.org/wiki/INES_Mapper_145> (revision `5039`).
//! 8. `NESdev` Wiki, iNES Mapper 149, <https://www.nesdev.org/wiki/INES_Mapper_149> (revision `24529`).
//! 9. `NESdev` Wiki, iNES Mapper 193, <https://www.nesdev.org/wiki/INES_Mapper_193> (revision `21022`).
//! 10. `NESdev` Wiki, iNES Mapper 081, <https://www.nesdev.org/wiki/INES_Mapper_081> (revision `4583`).
//! 11. `NESdev` Wiki, iNES Mapper 190, <https://www.nesdev.org/wiki/INES_Mapper_190> (revision `22728`).
//! 12. `NESdev` Wiki, iNES Mapper 228, <https://www.nesdev.org/wiki/INES_Mapper_228> (revision `5784`).
//! 13. `NESdev` Wiki, iNES Mapper 246, <https://www.nesdev.org/wiki/INES_Mapper_246> (revision `22048`).
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened. References 3, 4, 5, 6, 7 and 12 mention how some
//! emulators treat these mapper numbers. The formula of quirk 1 is the summary
//! that page 6 gives for the resistor.

use super::{CpuReadResult, KIB, Mirroring, Registers, Tier2Board, hv};
use crate::nes::board::NesBoardTrait;

/// Register `$6003` of mapper `246` at power-on.
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub(super) const LAST_BANK_246: u8 = 0x3f;

impl Registers {
    /// Whether the latches of the board are in range and all other registers
    /// are cold.
    pub(super) fn valid_unlicensed(self, mapper: u16) -> bool {
        let two_way = self.mirroring == Mirroring::Horizontal as u8
            || self.mirroring == Mirroring::Vertical as u8;
        match mapper {
            38 => self.only_latches(3, [3, 0]),
            41 => two_way && self.outer <= 3 && Self { outer: 0, ..self }.only_latches(7, [3, 0]),
            107 => self.only_latches(127, [255, 0]) && self.prg[0] == self.chr[0] >> 1,
            133 => self.only_latches(1, [3, 0]),
            144 => self.only_latches(3, [15, 0]),
            145 | 149 => self.only_latches(0, [1, 0]),
            193 => {
                let mut rest = self;
                rest.chr[2] = 0;
                two_way && self.chr[2] <= 127 && rest.only_latches(15, [63, 127])
            }
            81 => self.only_latches(3, [3, 0]),
            228 => {
                let mut rest = self;
                rest.outer = 0;
                rest.mode = 0;
                two_way && self.outer <= 3 && self.mode <= 1 && rest.only_latches(31, [63, 0])
            }
            190 | 246 => {
                let mut rest = self;
                rest.chr[..4].fill(0);
                if mapper == 246 {
                    rest.prg = [0; 3];
                    rest.outer = 0;
                }
                rest.only_latches(15, [0, 0])
                    && self.outer <= 63
                    && self.prg.iter().all(|&bank| bank <= 63)
            }
            _ => self.only_latches(0, [0, 0]),
        }
    }
}

impl Tier2Board {
    pub(super) fn write_unlicensed(&mut self, addr: u16, value: u8) {
        let rom = self
            .prg_rom_offset(addr)
            .and_then(|offset| self.prg_rom_byte(offset));
        let regs = &mut self.state.regs;
        match (self.config.mapper, addr) {
            (38, 0x7000..=0x7fff) => {
                regs.prg[0] = value & 3;
                regs.chr[0] = (value >> 2) & 3;
            }
            (41, 0x6000..=0x67ff) => {
                let [lines, _] = addr.to_le_bytes();
                regs.prg[0] = lines & 7;
                regs.outer = (lines >> 3) & 3;
                self.set_mirroring(hv(lines & 0x20 != 0));
            }
            (41, 0x8000..) if regs.prg[0] >= 4 => regs.chr[0] = value & 3,
            (81, 0x8000..) => {
                let [lines, _] = addr.to_le_bytes();
                regs.prg[0] = (lines >> 2) & 3;
                regs.chr[0] = lines & 3;
            }
            (190, 0x8000..=0x9fff) => regs.prg[0] = value & 7,
            (190, 0xc000..=0xdfff) => regs.prg[0] = (value & 7) | 8,
            (190, 0xa000..=0xbfff) => regs.chr[usize::from(addr & 3)] = value,
            (228, 0x8000..) => {
                let [low, high] = addr.to_le_bytes();
                regs.prg[0] = ((high & 7) << 2) | (low >> 6);
                regs.mode = (low >> 5) & 1;
                regs.outer = (high >> 3) & 3;
                regs.chr[0] = ((low & 15) << 2) | (value & 3);
                self.set_mirroring(hv(high & 0x20 != 0));
            }
            (246, 0x6000..=0x601f) => match usize::from(addr & 7) {
                3 => regs.outer = value & 0x3f,
                slot @ 0..=2 => regs.prg[slot] = value & 0x3f,
                slot => regs.chr[slot - 4] = value,
            },
            (107, 0x8000..) => {
                regs.prg[0] = value >> 1;
                regs.chr[0] = value;
            }
            (133, _) if addr & 0xe100 == 0x4100 => {
                regs.prg[0] = (value >> 2) & 1;
                regs.chr[0] = value & 3;
            }
            (144, 0x8000..) => {
                // The caller has applied the bus conflict. ROM bit 0 wins it.
                let value = value | (rom.unwrap_or(0) & 1);
                regs.prg[0] = value & 3;
                regs.chr[0] = value >> 4;
            }
            (145, _) if addr & 0xe100 == 0x4100 => regs.chr[0] = value >> 7,
            (149, 0x8000..) => regs.chr[0] = value >> 7,
            (193, 0x6000..=0x7fff) => match addr & 7 {
                0 => regs.chr[0] = value >> 2,
                1 => regs.chr[1] = value >> 1,
                2 => regs.chr[2] = value >> 1,
                3 => regs.prg[0] = value & 15,
                4 => self.set_mirroring(hv(value & 1 != 0)),
                _ => {}
            },
            _ => {}
        }
    }

    /// The protection port of mapper `143`.
    pub(super) const fn unlicensed_read(&self, addr: u16) -> Option<CpuReadResult> {
        if self.config.mapper != 143 || addr & 0xe100 != 0x4100 {
            return None;
        }
        Some(CpuReadResult::Partial {
            value: !addr.to_le_bytes()[0] & 0x3f,
            mask: 0x3f,
        })
    }

    /// PRG-ROM byte behind a `$8000-$FFFF` address of mapper `228` or `246`.
    pub(super) fn unlicensed_prg_offset(&self, addr: u16) -> Option<usize> {
        let regs = &self.state.regs;
        let offset = if self.config.mapper == 228 {
            // Images leave out the chip that the board does not have.
            let chip = match regs.outer {
                2 => return None,
                3 => 2,
                chip => usize::from(chip),
            };
            let bank = if regs.mode == 0 {
                (regs.prg[0] & 0x1e) | u8::from(addr >= 0xc000)
            } else {
                regs.prg[0]
            };
            (chip * 32 + usize::from(bank)) * 16 * KIB + usize::from(addr & 0x3fff)
        } else {
            let mut bank = match usize::from((addr >> 13) & 3) {
                3 => regs.outer,
                slot => regs.prg[slot],
            };
            if addr & 0xffe4 == 0xffe4 {
                bank |= 0x10;
            }
            usize::from(bank) * 8 * KIB + usize::from(addr & 0x1fff)
        };
        Some(offset % self.prg.len())
    }

    /// 1 KiB CHR-ROM bank of a pattern-table slot on mappers `41`, `190`, `193`
    /// and `246`.
    pub(super) fn unlicensed_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        if self.config.mapper == 41 {
            return (usize::from(regs.outer) * 4 + usize::from(regs.chr[0])) * 8 + slot;
        }
        if self.config.mapper != 193 {
            return usize::from(regs.chr[slot / 2]) * 2 + slot % 2;
        }
        if slot < 4 {
            usize::from(regs.chr[0]) * 4 + slot
        } else {
            usize::from(regs.chr[slot / 2 - 1]) * 2 + slot % 2
        }
    }

    /// CPU windows whose bank the board does not switch.
    pub(super) const fn unlicensed_prg_fixed(&self) -> [bool; 4] {
        match self.config.mapper {
            143 | 145 | 149 => [true; 4],
            193 => [false, true, true, true],
            81 | 190 => [false, false, true, true],
            _ => [false; 4],
        }
    }

    /// A console reset clears the registers of mappers `41` and `228`.
    pub(super) fn reset_unlicensed(&mut self) {
        if matches!(self.config.mapper, 41 | 228) {
            let regs = &mut self.state.regs;
            regs.prg[0] = 0;
            regs.chr[0] = 0;
            regs.outer = 0;
            regs.mode = 0;
            self.set_mirroring(Mirroring::Vertical);
        }
    }
}
