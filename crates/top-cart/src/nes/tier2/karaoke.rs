// SPDX-License-Identifier: MPL-2.0
//! Bandai Karaoke Studio, Mitsubishi M60001-0115P (mapper 188.0)
//!
//! ## Used in
//!
//! Famicom Karaoke Studio, alone or with either Top Hit 20 cassette
//! (catalogue \[3]).
//!
//! ## Overview
//!
//! The cartridge selects one of two PRG chips and routes CIRAM A10.
//! CPU writes clock a single latch. There is no independent timer, IRQ or
//! work RAM. The PPU has 8 KiB of unbanked pattern RAM (consensus \[1]–\[4]).
//!
//! ## Register / port map
//!
//! ```text
//! CPU         R/W  D7..D0    Effect
//! $6000-$7FFF  R   .....MBA  microphone level, active-low B and A
//! $8000-$FFFF  W   .LHIRRRR  unused output, horizontal, internal, bank
//! $8000-$BFFF  R   DDDDDDDD  selected 16 KiB, floating if slot empty
//! $C000-$FFFF  R   DDDDDDDD  internal bank 7, including vectors
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. Each populated chip is 128 KiB. Combined images put the expansion
//!    second. D4 selects the internal chip when high. D3 drives A17 on
//!    the ASIC but neither chip needs it, so banks repeat within each
//!    chip. An absent cassette leaves the whole lower window undriven
//!    (consensus \[1]–\[4]).
//! 2. ROM also drives the bus during writes (consensus \[1]\[2]\[4]).
//!    Apply the common tier-2 AND with the previously mapped byte.
//!    Writes through an empty slot encounter no conflict. D5 high routes
//!    PPU A11 to CIRAM A10, low routes A10. Preserve the unused D6 latch
//!    (pin 24), but D7 has no input pin (pinout \[2]).
//! 3. Only D2-D0 are driven by the tethered microphone (consensus \[1]\[5]).
//!    Model the idle accessory with both buttons released and a low
//!    microphone input. It is separate from controller 2 at $4016.
//! 4. Start on internal bank 0 (single-source \[4]) with horizontal
//!    mirroring per the three headers \[3]. Retain the latch on CPU
//!    reset (inferred from the pinout \[2]).
//!
//! ## Known unknowns
//!
//! U-3905 tracks the physical power-on and reset levels of the latch.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, [iNES Mapper 188](https://www.nesdev.org/w/index.php?title=INES_Mapper_188&oldid=22386).
//!
//! \[2] `NESdev` Wiki, [Bandai M60001-0115P pinout](https://www.nesdev.org/w/index.php?title=Bandai_M60001-0115P_pinout&oldid=980).
//!
//! \[3] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! blob `6984216187b7e7aa7d903f9a177645dcbf402b1f`, `nes20db.xml:3130-3153`.
//!
//! \[4] Sour, `Mesen2@b9fa69ddc6d0a331fb103fdb5eef6904305703c2`,
//! `Core/NES/Mappers/Bandai/BandaiKaraoke.h:15-27,33-54`.
//!
//! \[5] Sour, same revision, `Core/NES/Input/BandaiMicrophone.h:37-47`.

use super::{CpuReadResult, KIB, Registers, Tier2Board, hv};

const INTERNAL: u8 = 0x10;
const HORIZONTAL: u8 = 0x20;
pub(super) const IDLE: CpuReadResult = CpuReadResult::Partial { value: 3, mask: 7 };

impl Registers {
    pub(super) fn latch_karaoke(&mut self, data: u8) {
        self.prg[0] = data & 0x7f;
        self.mirroring = hv(data & HORIZONTAL != 0) as u8;
    }

    pub(super) fn valid_karaoke(self) -> bool {
        self.only_latches(0x7f, [0, 0]) && self.mirroring == hv(self.prg[0] & HORIZONTAL != 0) as u8
    }
}

impl Tier2Board {
    pub(super) fn karaoke_bank(&self, upper: bool) -> Option<usize> {
        if upper {
            return Some(7);
        }
        let latch = self.state.regs.prg[0];
        let bank = usize::from(latch & 7);
        if latch & INTERNAL != 0 {
            Some(bank)
        } else {
            (self.prg.len() > 128 * KIB).then_some(8 + bank)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nes::board::Mirroring;

    #[test]
    fn karaoke_latch_preserves_d6_ignores_d7_and_rejects_impossible_states() {
        let mut regs = Registers::cold(Mirroring::Horizontal);
        for data in 0..=u8::MAX {
            regs.latch_karaoke(data);
            assert_eq!(regs.prg, [data & 0x7f, 0, 0]);
            assert!(regs.valid_karaoke());
            regs.mirroring ^= 1;
            assert!(!regs.valid_karaoke());
        }
        regs.latch_karaoke(0x30);
        regs.prg[0] |= 0x80;
        assert!(!regs.valid_karaoke());
        regs.latch_karaoke(0);
        regs.chr[0] = 1;
        assert!(!regs.valid_karaoke());
    }
}
