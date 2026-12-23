// SPDX-License-Identifier: MPL-2.0
//! Small unlicensed boards without an IRQ: iNES mappers `38`, `41`, `107`,
//! `133`, `143`, `144`, `145`, `149` and `193`.
//!
//! # Overview
//!
//! ```text
//! Mapper  Board                    PRG-ROM            CHR-ROM
//! 38      Bit Corp. PCI556         128 KiB, 32 KiB    32 KiB, 8 KiB
//! 41      Caltron 6-in-1           256 KiB, 32 KiB    128 KiB, 8 KiB
//! 107     Magicseries              4 MiB, 32 KiB      2 MiB, 8 KiB
//! 133     Sachen SA-72008          64 KiB, 32 KiB     32 KiB, 8 KiB
//! 143     Sachen, protected NROM   32 KiB, fixed      8 KiB, fixed
//! 144     Death Race 50282         128 KiB, 32 KiB    128 KiB, 8 KiB
//! 145     Sachen SA-72007          32 KiB, fixed      16 KiB, 8 KiB
//! 149     Sachen SA-0036           32 KiB, fixed      16 KiB, 8 KiB
//! 193     NTDEC TC-112             128 KiB, 8 KiB     256 KiB, 4 and 2 KiB
//! ```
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
//! 107  $8000-$FFFF         BBBB BBBb   Bb = CHR bank, B = PRG bank
//! 133  $4100, mask $E100   .... .PCC   P = PRG bank, C = CHR bank
//! 143  $4100, mask $E100   read        D5-D0 = inverted A5-A0
//! 144  $8000-$FFFF         CCCC ..PP   C = CHR bank, P = PRG bank
//! 145  $4100, mask $E100   C... ....   C = CHR bank
//! 149  $8000-$FFFF         C... ....   C = CHR bank
//! 193  $6000, mask $E007   CCCC CC..   4 KiB CHR bank at PPU $0000
//!      $6001, mask $E007   CCCC CCC.   2 KiB CHR bank at PPU $1000
//!      $6002, mask $E007   CCCC CCC.   2 KiB CHR bank at PPU $1800
//!      $6003, mask $E007   .... PPPP   8 KiB PRG bank at $8000
//!      $6004, mask $E007   .... ...M   0 = vertical, 1 = horizontal mirroring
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
//! 6. **Reset:** a reset clears both registers of `41` \[2]. The other pages do
//!    not describe a reset, so the latches keep their value. All latches are 0 at
//!    power-on (`TopEmu policy`).
//! 7. **Bank wrap:** a bank above the populated ROM wraps (`TopEmu policy`).
//!
//! Register storage: `prg[0]` holds the PRG bank and `chr[0]` the CHR bank.
//! `outer` holds the outer CHR bank of `41`. `chr[..3]` holds the CHR banks of
//! `193` in units of the window.
//!
//! # Known unknowns
//!
//! - Mapper `38`: the page expects that writes to `$F000-$FFFF` also reach the
//!   latch, because of the timing of `/ROMSEL` \[1]. This is not modelled.
//! - Mapper `143`: one of the games may depend on the contents of console RAM at
//!   power-on \[5].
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
//!
//! # Provenance
//!
//! Written for issue `#2131` by Claude Opus 5.6 from the references above only.
//! No emulator source was opened. References 3, 4, 5, 6 and 7 mention how some
//! emulators treat these mapper numbers. The formula of quirk 1 is the summary
//! that page 6 gives for the resistor.

use super::{CpuReadResult, Mirroring, Registers, Tier2Board, hv};
use crate::nes::board::NesBoardTrait;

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

    /// 1 KiB CHR-ROM bank of a pattern-table slot on mappers `41` and `193`.
    pub(super) fn unlicensed_chr_bank(&self, slot: usize) -> usize {
        let regs = &self.state.regs;
        if self.config.mapper == 41 {
            return (usize::from(regs.outer) * 4 + usize::from(regs.chr[0])) * 8 + slot;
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
            _ => [false; 4],
        }
    }

    /// A console reset clears both registers of mapper `41`.
    pub(super) fn reset_unlicensed(&mut self) {
        if self.config.mapper == 41 {
            let regs = &mut self.state.regs;
            regs.prg[0] = 0;
            regs.chr[0] = 0;
            regs.outer = 0;
            self.set_mirroring(Mirroring::Vertical);
        }
    }
}
