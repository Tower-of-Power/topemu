// SPDX-License-Identifier: MPL-2.0
//! Console test cartridge with weak EPROM cells (NES 2.0 mapper 328)
//!
//! ## Used in
//!
//! `UNL-RT-01`: one Russian test cartridge, version 1.01, for checking
//! Famicom clones \[1]\[2].
//!
//! ## Overview
//!
//! 16 KiB PRG-ROM, 2 KiB CHR-ROM and hard-wired mirroring, with no register,
//! RAM or IRQ. Two areas of the EPROM hold cells that do not read back the same
//! value each time. The program uses them as copy protection \[1].
//!
//! ## Register map
//!
//! ```text
//! CPU address    R/W   D7..D0    Effect
//! $CE80-$CEFF     R    1111RR1R  R = unstable bits
//! $FE80-$FEFF     R    1111RR1R  the same
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. **ROM layout.** The 16 KiB chip repeats at $8000 and $C000, and the
//!    2 KiB chip repeats four times in the pattern tables \[2].
//! 2. **Weak areas (`single-source` \[1]).** The program adds up each area
//!    and repeats until the 16-bit sum changes. A constant ROM never passes.
//! 3. **Mirrors.** The page suspects the mask $BFFF. The cells are inside the
//!    chip, which does not see CPU A14, so $8E80-$8EFF and $BE80-$BEFF show the
//!    same areas (`TopEmu policy`, `U-3925`).
//! 4. **Unstable bits (`TopEmu policy`, `U-3925`).** A saved counter of the
//!    reads from these areas goes through an integer hash, and three bits of
//!    the result drive D3, D2 and D0. The sequence repeats in replays and after
//!    a state restore. A debugger peek does not advance it. A console reset
//!    starts it again.
//! 5. **State.** The counter is `rom_timer`. All other registers stay cold.
//!
//! ## Known unknowns
//!
//! `U-3925`: how often each bit reads as one, whether it depends on the address,
//! and the exact limits of the two areas.
//!
//! ## References
//!
//! \[1] `NESdev` Wiki, NES 2.0 Mapper 328, <https://www.nesdev.org/wiki/NES_2.0_Mapper_328>.
//!
//! \[2] `NewRisingSun`, [NES 2.0 database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml),
//! the entry with mapper 328. Header evidence only.

use super::Registers;

/// Data lines that every weak cell drives high.
const STEADY: u8 = 0xf2;
/// Data lines that change between reads.
const UNSTABLE: u8 = 0x0d;

/// Whether the CPU address selects one of the two weak areas.
pub(super) const fn weak_cells(addr: u16) -> bool {
    matches!(addr & 0xbf80, 0x8e80 | 0xbe80)
}

impl Registers {
    pub(super) fn valid_rt01(self) -> bool {
        Self {
            rom_timer: 0,
            ..self
        }
        .only_latches(0, [0, 0])
    }

    pub(super) const fn step_rt01(&mut self) {
        self.rom_timer = self.rom_timer.wrapping_add(1);
    }

    pub(super) const fn rt01_weak_byte(&self) -> u8 {
        let mut mix = self.rom_timer.wrapping_add(1).wrapping_mul(0x9e37_79b1);
        mix ^= mix >> 15;
        mix = mix.wrapping_mul(0x85eb_ca77);
        STEADY | (mix.to_be_bytes()[0] & UNSTABLE)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Mirroring;
    use super::*;

    #[test]
    fn weak_areas_repeat_without_a14_and_end_at_their_limits() {
        for addr in [
            0x8e80, 0x8eff, 0xbe80, 0xbeff, 0xce80, 0xceff, 0xfe80, 0xfeff,
        ] {
            assert!(weak_cells(addr));
        }
        for addr in [
            0x4e80, 0x7e80, 0xce7f, 0xcf00, 0xde80, 0xee80, 0xfe7f, 0xff00,
        ] {
            assert!(!weak_cells(addr));
        }
    }

    #[test]
    fn unstable_bits_take_every_value_and_leave_the_others_high() {
        let mut regs = Registers::cold(Mirroring::Vertical);
        let mut seen = [false; 256];
        for _ in 0..256 {
            seen[usize::from(regs.rt01_weak_byte())] = true;
            regs.step_rt01();
        }
        for (value, seen) in (0..=u8::MAX).zip(seen) {
            assert_eq!(seen, value & STEADY == STEADY, "{value:02x}");
        }
        assert!(regs.valid_rt01());
        regs.prg[0] = 1;
        assert!(!regs.valid_rt01());
    }
}
